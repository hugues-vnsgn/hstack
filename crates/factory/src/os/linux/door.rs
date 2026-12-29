//! Both ends of the one way out of a worker's cage.
//!
//! The cage has a network of its own that leads nowhere. There [`serve_inside`] listens on
//! `127.0.0.1` and takes each connection to a Unix socket that is mounted into the cage. Outside,
//! [`Door`] answers on that socket. It takes only `CONNECT <host>:443`, looks up the name itself,
//! and connects to exactly the address that it checked.
//!
//! The worker is the enemy here. Each connection gets one thread and a fixed amount of memory, and
//! each wait has an end. The threads of the door wait only in [`Closing::wait`], which ends when the
//! door closes. The one exception is the system's look-up of a name. It cannot be stopped, so it
//! has a thread of its own, which nobody waits for.

#[cfg(test)]
#[path = "door/tests.rs"]
mod tests;

use std::fs::{File, OpenOptions};
use std::io::{self, PipeReader, PipeWriter, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::buffer::spare_capacity;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, ioctl_fionbio, read, write};
use rustix::net::{AddressFamily, Shutdown, SocketFlags, SocketType, shutdown, socket_with};

use crate::os::fs::{create_private_folder, remove_folder};
use crate::types::Timestamp;

const HTTPS: u16 = 443;

/// How much of hStack one worker can take.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Connections at the same time. The next ones wait. Each takes 2 or 3 open files, and Linux gives
    /// a program 1024.
    connections: usize,
    /// For a request to arrive.
    request: Duration,
    /// For a name to be found and a computer to answer.
    opening: Duration,
    /// Without a byte in either direction.
    idle: Duration,
    /// The bytes of `door.log`.
    log: usize,
}

const LIMITS: Limits = Limits {
    connections: 256,
    request: Duration::from_secs(10),
    opening: Duration::from_secs(30),
    idle: Duration::from_secs(30 * 60),
    log: 4 << 20,
};

/// How long one address may take to answer before the next one gets its turn.
const ANSWER: Duration = Duration::from_secs(5);
/// How many addresses of each family one request may try. A name server that a worker chose could list
/// thousands, and each would get a packet.
const TRIES: usize = 3;
// The IPv6 addresses often come first. If a network swallows all that goes there, the IPv4 ones must
// still get their turn.
const _: () = assert!(2 * TRIES as u64 * ANSWER.as_secs() <= LIMITS.opening.as_secs());
/// The bytes of a request.
const LONGEST_REQUEST: usize = 16 << 10;
/// The bytes that one direction of a connection holds.
const CHUNK: usize = 64 << 10;
/// How long to wait for something that gives no sign.
const PAUSE: Duration = Duration::from_millis(20);
/// Enough for the look-up of a name, which is the deepest that a thread goes.
const STACK: usize = 512 << 10;

/// The folder of the socket, in the folder of the attempt. Nobody but the user of hStack can open it,
/// so no other user of this computer reaches the socket at any moment.
pub(super) const FOLDER: &str = "door";
const SOCKET: &str = "door.sock";

/// The outer end. Dropping it closes the door and ends every connection.
pub(super) struct Door {
    socket: PathBuf,
    /// Held until the door closes. See [`Closing`].
    open: Option<PipeWriter>,
    thread: Option<JoinHandle<()>>,
}

impl Door {
    /// Makes the socket in a folder of its own in `folder` and answers on it. `door.log` in `folder`
    /// gets a line for each request.
    pub(super) fn open(folder: &Path) -> io::Result<Self> {
        Self::open_to(folder, World::real(), LIMITS)
    }

    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    fn open_to(folder: &Path, world: World, limits: Limits) -> io::Result<Self> {
        let log = Log::open(&folder.join("door.log"), limits.log)?;
        let folder = folder.join(FOLDER);
        // A killed hStack can leave one.
        remove_folder(&folder);
        create_private_folder(&folder).map_err(|error| error.source)?;
        let socket = folder.join(SOCKET);
        let listener = listen(&folder, &socket)?;
        let (closing, open) = io::pipe()?;
        let outside = Outside {
            world: Arc::new(world),
            limits,
            log,
            closing: Closing(closing),
        };
        let thread = thread().spawn(move || {
            serve(
                listener.as_fd(),
                || Ok(listener.accept()?.0.into()),
                limits.connections,
                &outside.closing,
                |client, place| outside.answer(&client, &place),
            );
        })?;
        Ok(Self {
            socket,
            open: Some(open),
            thread: Some(thread),
        })
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.open = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Some(folder) = self.socket.parent() {
            remove_folder(folder);
        }
    }
}

/// The inner end. Takes each connection of `listener` to the door's `socket`, on threads that run
/// until the program ends.
pub(super) fn serve_inside(listener: TcpListener, socket: &Path) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    let socket = socket.to_owned();
    let (closing, open) = io::pipe()?;
    thread().spawn(move || {
        let _never_closed = open;
        let closing = Closing(closing);
        let accept = || {
            let client = listener.accept()?.0;
            client.set_nodelay(true)?;
            Ok(client.into())
        };
        serve(
            listener.as_fd(),
            accept,
            LIMITS.connections,
            &closing,
            |client, _place| {
                if let Ok(door) = UnixStream::connect(&socket)
                    && door.set_nonblocking(true).is_ok()
                {
                    relay(
                        [
                            Flow::new(&client, &door, &[]),
                            Flow::new(&door, &client, &[]),
                        ],
                        &closing,
                        LIMITS.idle,
                    );
                }
            },
        );
    })?;
    Ok(())
}

fn thread() -> thread::Builder {
    thread::Builder::new()
        .name("hstack-door".to_owned())
        .stack_size(STACK)
}

fn listen(folder: &Path, socket: &Path) -> io::Result<UnixListener> {
    let listener = match UnixListener::bind(socket) {
        // The path is longer than 107 bytes. Linux has a short name for each open folder.
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
            let folder = File::open(folder)?;
            let short = format!("/proc/self/fd/{}/{SOCKET}", folder.as_raw_fd());
            UnixListener::bind(short)
        }
        bound => bound,
    }?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Tells every thread of an end that it closes. Nothing is ever written to this pipe. Its other end
/// is dropped, and every [`Closing::wait`] sees that.
struct Closing(PipeReader);

/// Why a wait ended without what it waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GaveUp {
    Closing,
    Late,
}

impl Closing {
    /// Waits until something can be done with one of `ends`.
    fn wait<'a>(
        &'a self,
        ends: impl IntoIterator<Item = PollFd<'a>>,
        deadline: Instant,
    ) -> Result<(), GaveUp> {
        let mut all = vec![PollFd::new(&self.0, PollFlags::IN)];
        all.extend(ends);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match poll(&mut all, Timespec::try_from(left).ok().as_ref()) {
                Err(Errno::INTR) => {}
                Err(_) => return Err(GaveUp::Closing),
                Ok(_) if !all[0].revents().is_empty() => return Err(GaveUp::Closing),
                Ok(0) => return Err(GaveUp::Late),
                Ok(_) => return Ok(()),
            }
        }
    }

    fn pause(&self, time: Duration) -> Result<(), GaveUp> {
        match self.wait([], Instant::now() + time) {
            Err(GaveUp::Closing) => Err(GaveUp::Closing),
            _ => Ok(()),
        }
    }
}

/// A part of the threads and open files that an end may use, as long as one copy of it lives.
type Place = Arc<()>;

/// Gives each connection a thread, until the end closes. Then it waits for all of them.
fn serve(
    listener: BorrowedFd<'_>,
    accept: impl Fn() -> io::Result<OwnedFd>,
    most: usize,
    closing: &Closing,
    answer: impl Fn(OwnedFd, Place) + Sync,
) {
    let places = Place::default();
    let answer = &answer;
    thread::scope(|scope| {
        loop {
            if Arc::strong_count(&places) > most {
                match closing.pause(PAUSE) {
                    Ok(()) => continue,
                    Err(_) => return,
                }
            }
            let next = PollFd::from_borrowed_fd(listener, PollFlags::IN);
            match closing.wait([next], Instant::now() + LIMITS.idle) {
                Ok(()) => {}
                Err(GaveUp::Late) => continue,
                Err(GaveUp::Closing) => return,
            }
            let place = Arc::clone(&places);
            let is_served = accept().is_ok_and(|client| {
                ioctl_fionbio(&client, true).is_ok()
                    && thread()
                        .spawn_scoped(scope, move || answer(client, place))
                        .is_ok()
            });
            // The system has no more files or threads for now.
            if !is_served && closing.pause(PAUSE).is_err() {
                return;
            }
        }
    });
}

/// What lies behind the door. A test puts a small world there, because it cannot listen on port 443
/// of another computer.
struct World {
    look_up: Box<LookUp>,
    /// Where to connect for an address that passed all rules.
    route: Box<Route>,
}

type LookUp = dyn Fn(&str) -> io::Result<Vec<IpAddr>> + Send + Sync;
type Route = dyn Fn(IpAddr) -> SocketAddr + Send + Sync;

impl World {
    fn real() -> Self {
        Self {
            look_up: Box::new(look_up),
            route: Box::new(|address| SocketAddr::new(address, HTTPS)),
        }
    }
}

fn look_up(host: &str) -> io::Result<Vec<IpAddr>> {
    let found = (host, HTTPS).to_socket_addrs()?;
    Ok(found.map(|address| address.ip()).collect())
}

struct Outside {
    world: Arc<World>,
    limits: Limits,
    log: Log,
    closing: Closing,
}

/// A name or an address, made only of characters that are safe in a line of the log.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Host(String);

impl Host {
    fn parse(text: &str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix('[') {
            let address: Ipv6Addr = rest.strip_suffix(']')?.parse().ok()?;
            return Some(Self(address.to_string()));
        }
        let is_safe = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
        let is_name = (1..=253).contains(&text.len()) && text.bytes().all(is_safe);
        is_name.then(|| Self(text.to_owned()))
    }
}

/// `CONNECT <host>:<port>`
struct Request {
    host: Host,
    port: u16,
    /// What came right behind the request. It belongs to the other computer.
    rest: Vec<u8>,
}

/// Why the door stays shut. The text is for the log, and nothing in it is from the worker.
#[derive(Debug)]
enum Refusal {
    /// A rule forbids it.
    Forbidden(String),
    /// The other computer cannot be reached.
    NoAnswer(&'static str),
}

const CLOSED: &str = "the door closed";

impl Refusal {
    fn because(reason: &str) -> Self {
        Self::Forbidden(reason.to_owned())
    }

    fn reason(&self) -> &str {
        match self {
            Self::Forbidden(reason) => reason,
            Self::NoAnswer(reason) => reason,
        }
    }

    fn reply(&self) -> &'static [u8] {
        match self {
            Self::Forbidden(_) => {
                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
            Self::NoAnswer(_) => {
                b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            }
        }
    }
}

const OPENED: &[u8] = b"HTTP/1.1 200 Connection established\r\n\r\n";

impl Outside {
    /// Serves one connection from its request to its end.
    fn answer(&self, client: &OwnedFd, place: &Place) {
        let (rest, reached) = match self.read_request(client) {
            None => return,
            Some(Err(refusal)) => (Vec::new(), self.log.note(None, || Err(refusal))),
            Some(Ok(Request { host, port, rest })) => {
                let reached = self
                    .log
                    .note(Some(&host), || self.reach(&host, port, place));
                (rest, reached)
            }
        };
        match reached {
            Ok(server) => relay(
                [
                    Flow::new(client, &server, &rest),
                    Flow::new(&server, client, OPENED),
                ],
                &self.closing,
                self.limits.idle,
            ),
            Err(refusal) => {
                let _ = write(client, refusal.reply());
            }
        }
    }

    /// `None` if nobody asked for anything.
    fn read_request(&self, client: &OwnedFd) -> Option<Result<Request, Refusal>> {
        let deadline = Instant::now() + self.limits.request;
        let mut head = Vec::with_capacity(LONGEST_REQUEST);
        loop {
            let seen = head.len().saturating_sub(3);
            match read(client, spare_capacity(&mut head)) {
                Ok(0) if head.is_empty() => return None,
                Ok(0) => return Some(Err(Refusal::because("the request ended too early"))),
                Ok(_) => {
                    let end = head[seen..].windows(4).position(|four| four == b"\r\n\r\n");
                    if let Some(at) = end {
                        let rest = head.split_off(seen + at + 4);
                        return Some(parse(&head, rest));
                    }
                    if head.len() == head.capacity() {
                        return Some(Err(Refusal::because("the request is too long")));
                    }
                }
                Err(Errno::AGAIN | Errno::INTR) => {
                    match self
                        .closing
                        .wait([PollFd::new(client, PollFlags::IN)], deadline)
                    {
                        Ok(()) => {}
                        Err(GaveUp::Closing) => return None,
                        Err(GaveUp::Late) => {
                            return Some(Err(Refusal::because("the request took too long")));
                        }
                    }
                }
                Err(_) => return None,
            }
        }
    }

    fn reach(&self, host: &Host, port: u16, place: &Place) -> Result<OwnedFd, Refusal> {
        if port != HTTPS {
            return Err(Refusal::Forbidden(format!("port {port}")));
        }
        let deadline = Instant::now() + self.limits.opening;
        let mut last = Refusal::NoAnswer("no address found");
        let mut left = [TRIES; 2];
        for address in self.find(host, deadline, place)? {
            let left = &mut left[usize::from(address.is_ipv6())];
            if *left == 0 {
                continue;
            }
            *left -= 1;
            if Instant::now() >= deadline {
                break;
            }
            if let Some(reason) = forbidden(address) {
                last = Refusal::Forbidden(reason);
                continue;
            }
            match self.connect((self.world.route)(address), deadline) {
                Ok(server) => return Ok(server),
                Err(_) if self.closing.pause(Duration::ZERO).is_err() => {
                    return Err(Refusal::NoAnswer(CLOSED));
                }
                Err(_) => last = Refusal::NoAnswer("no address answers"),
            }
        }
        Err(last)
    }

    /// The addresses of a host. A thread that nobody waits for any more keeps its place until the
    /// system answers, so there are never too many of them.
    fn find(&self, host: &Host, deadline: Instant, place: &Place) -> Result<Vec<IpAddr>, Refusal> {
        let (sender, answer) = mpsc::channel();
        let (world, name, place) = (Arc::clone(&self.world), host.0.clone(), Arc::clone(place));
        thread()
            .spawn(move || {
                let _place = place;
                let _ = sender.send((world.look_up)(&name).unwrap_or_default());
            })
            .map_err(|_| Refusal::NoAnswer("no thread is free"))?;
        loop {
            match answer.recv_timeout(PAUSE) {
                Ok(found) => return Ok(found),
                Err(RecvTimeoutError::Disconnected) => return Ok(Vec::new()),
                Err(RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                    return Err(Refusal::NoAnswer("the look-up of the name took too long"));
                }
                Err(RecvTimeoutError::Timeout) => {
                    if self.closing.pause(Duration::ZERO).is_err() {
                        return Err(Refusal::NoAnswer(CLOSED));
                    }
                }
            }
        }
    }

    fn connect(&self, to: SocketAddr, deadline: Instant) -> io::Result<OwnedFd> {
        let family = match to {
            SocketAddr::V4(_) => AddressFamily::INET,
            SocketAddr::V6(_) => AddressFamily::INET6,
        };
        let server = socket_with(family, SocketType::STREAM, FROM_THE_START, None)?;
        let server = TcpStream::from(server);
        server.set_nonblocking(true)?;
        match rustix::net::connect(&server, &to) {
            Err(Errno::INPROGRESS) => {
                let deadline = deadline.min(Instant::now() + ANSWER);
                self.closing
                    .wait([PollFd::new(&server, PollFlags::OUT)], deadline)
                    .map_err(|_| io::ErrorKind::TimedOut)?;
                if let Some(error) = server.take_error()? {
                    return Err(error);
                }
            }
            connected => connected?,
        }
        server.set_nodelay(true)?;
        Ok(server.into())
    }
}

/// No program that starts at the same moment may get the socket. The Mac has no such flag, and there
/// only tests come here.
#[cfg(target_os = "linux")]
const FROM_THE_START: SocketFlags = SocketFlags::CLOEXEC;
#[cfg(not(target_os = "linux"))]
const FROM_THE_START: SocketFlags = SocketFlags::empty();

fn parse(head: &[u8], rest: Vec<u8>) -> Result<Request, Refusal> {
    let line = head.split(|byte| *byte == b'\r').next().unwrap_or_default();
    let words: Vec<&str> = str::from_utf8(line)
        .unwrap_or_default()
        .split(' ')
        .collect();
    let ["CONNECT", target, "HTTP/1.1" | "HTTP/1.0"] = words[..] else {
        return Err(Refusal::because("not a CONNECT request"));
    };
    let (host, port) = target.rsplit_once(':').unwrap_or_default();
    let port = port.parse().ok().filter(|_| !port.starts_with('+'));
    match (Host::parse(host), port) {
        (Some(host), Some(port)) => Ok(Request { host, port, rest }),
        _ => Err(Refusal::because("not a host and a port")),
    }
}

/// The IPv4 addresses to which a translator or a tunnel could take the packets for an IPv6 address.
/// Each form is one that an RFC writes down. A network can also use a prefix of its own for that,
/// which nobody can tell from outside.
fn carried(address: Ipv6Addr) -> Vec<Ipv4Addr> {
    let octets = address.octets();
    let at = |places: [usize; 4]| Ipv4Addr::from(places.map(|place| octets[place]));
    let last = at([12, 13, 14, 15]);
    let mut found = match address.segments() {
        // NAT64 (RFC 6052) and SIIT (RFC 2765).
        [0x64, 0xff9b, 0, 0, 0, 0, ..] | [0, 0, 0, 0, 0xffff, 0, ..] => vec![last],
        // NAT64 of a local network (RFC 8215). RFC 6052 has four places for the address there, and
        // nothing tells which one the network uses. Zeros say that it is another one.
        [0x64, 0xff9b, 1, ..] => {
            let places = [
                [12, 13, 14, 15],
                [6, 7, 9, 10],
                [7, 9, 10, 11],
                [9, 10, 11, 12],
            ];
            let (zeros, read): (Vec<_>, Vec<_>) =
                places.map(at).iter().partition(|v4| v4.is_unspecified());
            if read.is_empty() { zeros } else { read }
        }
        // 6to4 (RFC 3056).
        [0x2002, ..] => vec![at([2, 3, 4, 5])],
        // Teredo (RFC 4380): the server, and the client with each bit reversed.
        [0x2001, 0, ..] => vec![at([4, 5, 6, 7]), !last],
        _ => Vec::new(),
    };
    // ISATAP (RFC 5214) puts it behind any prefix.
    if let [_, _, _, _, 0 | 0x200, 0x5efe, ..] = address.segments() {
        found.push(last);
    }
    found
}

/// Why the door never opens to an address.
fn forbidden(address: IpAddr) -> Option<String> {
    if let IpAddr::V6(v6) = address
        && let Some(reason) = carried(v6).into_iter().find_map(|v4| forbidden(v4.into()))
    {
        return Some(reason);
    }
    let kind = match address {
        _ if address.is_loopback() => "a loopback address",
        _ if address.is_unspecified() => "no address of a computer",
        _ if address.is_multicast() => "a multicast address",
        IpAddr::V4(v4) if v4.is_link_local() => "a link-local address",
        IpAddr::V6(v6) if v6.is_unicast_link_local() => "a link-local address",
        IpAddr::V6(v6) if v6.to_ipv4().is_some() => "an IPv4 address inside an IPv6 one",
        // The system lets a program take only an address that is its own. This also finds one that
        // no list of network cards shows. What it does not answer clearly counts as its own.
        _ => match UdpSocket::bind((address, 0)) {
            Err(error) if error.kind() == io::ErrorKind::AddrNotAvailable => return None,
            Ok(_) => "this computer",
            Err(_) => "an address that cannot be checked",
        },
    };
    Some(format!("{address} is {kind}"))
}

/// One direction of a connection. It reads only when all it has is delivered, so a slow reader slows
/// the other side down and costs no memory.
struct Flow<'a> {
    from: BorrowedFd<'a>,
    to: BorrowedFd<'a>,
    held: Vec<u8>,
    /// How much of `held` is delivered.
    sent: usize,
    has_ended: bool,
}

impl<'a> Flow<'a> {
    fn new(from: &'a impl AsFd, to: &'a impl AsFd, first: &[u8]) -> Self {
        let mut held = Vec::with_capacity(CHUNK);
        held.extend_from_slice(first);
        Self {
            from: from.as_fd(),
            to: to.as_fd(),
            held,
            sent: 0,
            has_ended: false,
        }
    }

    fn is_delivered(&self) -> bool {
        self.sent == self.held.len()
    }

    /// What this direction waits for. The system also tells that `to` is gone, without being asked, so
    /// `to` is always among it.
    fn next(&self) -> impl Iterator<Item = PollFd<'a>> {
        let (from, to) = match (self.has_ended, self.is_delivered()) {
            (true, _) => (None, None),
            (_, true) => (Some(PollFlags::IN), Some(PollFlags::empty())),
            (_, false) => (None, Some(PollFlags::OUT)),
        };
        let from = from.map(|flags| PollFd::from_borrowed_fd(self.from, flags));
        let to = to.map(|flags| PollFd::from_borrowed_fd(self.to, flags));
        from.into_iter().chain(to)
    }

    fn move_on(&mut self) {
        match self.try_move() {
            Ok(true) | Err(Errno::INTR) => {}
            Err(Errno::AGAIN) if !is_gone(self.to) => {}
            _ => {
                self.has_ended = true;
                let _ = shutdown(self.to, Shutdown::Write);
            }
        }
    }

    /// `false` once all is read and delivered.
    fn try_move(&mut self) -> rustix::io::Result<bool> {
        if self.is_delivered() {
            self.held.clear();
            self.sent = 0;
            if read(self.from, spare_capacity(&mut self.held))? == 0 {
                return Ok(false);
            }
        }
        self.sent += write(self.to, &self.held[self.sent..])?;
        Ok(true)
    }
}

/// Whether nobody will ever read again what is written to this socket. A side that only has nothing
/// more to say is not gone. With TCP the two look the same until something is written.
fn is_gone(socket: BorrowedFd<'_>) -> bool {
    let mut socket = [PollFd::from_borrowed_fd(socket, PollFlags::empty())];
    // It waits for nothing, so it gives only that the other side is gone or an error.
    poll(&mut socket, Some(&Timespec::default())).is_ok_and(|count| count > 0)
}

/// Moves bytes both ways until both directions have ended. One that has no more bytes leaves the
/// other alone.
fn relay(mut flows: [Flow<'_>; 2], closing: &Closing, idle: Duration) {
    while flows.iter().any(|flow| !flow.has_ended) {
        let next = flows.iter().flat_map(Flow::next);
        if closing.wait(next, Instant::now() + idle).is_err() {
            return;
        }
        for flow in flows.iter_mut().filter(|flow| !flow.has_ended) {
            flow.move_on();
        }
    }
}

/// `door.log`: a line for each request, with its time, its host, and `open` or why not.
struct Log(Mutex<Paper>);

struct Paper {
    file: File,
    /// The free bytes. `None` once a line did not fit or could not be written, and that stays so.
    left: Option<usize>,
}

const FULL: &str = "door.log is full, so the door stays shut";
/// More than the longest line has without its host.
const LINE: usize = 160;

impl Log {
    fn open(path: &Path, limit: usize) -> io::Result<Self> {
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let written = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
        let left = Some(limit.saturating_sub(written));
        Ok(Self(Mutex::new(Paper { file, left })))
    }

    /// Calls `reach` for a host and writes down what came of it. Without room for that line it does
    /// not call it, and without the line on the disk it gives nothing that `reach` opened.
    fn note<T>(
        &self,
        host: Option<&Host>,
        reach: impl FnOnce() -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let host = host.map_or("-", |host| &host.0);
        let room = host.len() + LINE;
        self.keep_room(room)?;
        let reached = reach();
        let now = Timestamp::now();
        let line = match &reached {
            Ok(_) => format!("{now} {host} open\n"),
            Err(refusal) => format!("{now} {host} refused: {}\n", refusal.reason()),
        };
        let mut paper = self.paper();
        if paper.file.write_all(line.as_bytes()).is_err() {
            paper.left = None;
            return Err(Refusal::because("door.log cannot be written"));
        }
        if let Some(left) = &mut paper.left {
            *left += room.saturating_sub(line.len());
        }
        reached
    }

    fn keep_room(&self, room: usize) -> Result<(), Refusal> {
        let last = format!("{} - refused: {FULL}\n", Timestamp::now());
        let mut paper = self.paper();
        let left = paper.left.take();
        if let Some(left) = left.and_then(|left| left.checked_sub(room))
            && left >= last.len()
        {
            paper.left = Some(left);
            return Ok(());
        }
        if left.is_some_and(|left| left >= last.len()) {
            let _ = paper.file.write_all(last.as_bytes());
        }
        Err(Refusal::because(FULL))
    }

    fn paper(&self) -> MutexGuard<'_, Paper> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
