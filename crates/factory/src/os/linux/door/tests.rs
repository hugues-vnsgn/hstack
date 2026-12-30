use std::fs::{self, Permissions};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use rustix::process::{Resource, getrlimit, setrlimit};
use tempfile::TempDir;

use super::*;
#[cfg(target_os = "linux")]
use crate::os::testing::soon;

const QUICK: Duration = Duration::from_millis(300);
/// Longer than anything here may take.
const PATIENCE: Duration = Duration::from_secs(20);
/// Addresses of another computer. They are for examples only, so nobody has them.
const FAR: &str = "203.0.113.7";
const FAR_6: &str = "2001:db8::7";

/// A door whose way to every other computer leads to a small server in this test.
struct Rig {
    folder: TempDir,
    door: Option<Door>,
    /// Each address that the door connected to.
    reached: Arc<Mutex<Vec<IpAddr>>>,
}

impl Rig {
    fn new(server: fn(TcpStream)) -> Self {
        Self::with(server, LIMITS, look_up)
    }

    fn with(
        server: fn(TcpStream),
        limits: Limits,
        look_up: impl Fn(&str) -> io::Result<Vec<IpAddr>> + Send + Sync + 'static,
    ) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let reached = Arc::<Mutex<Vec<IpAddr>>>::default();
        let (there, log) = (serve_far(server), Arc::clone(&reached));
        let world = World {
            look_up: Box::new(move |host| match host {
                "far.test" => Ok(addresses(&[FAR])),
                _ => look_up(host),
            }),
            route: Box::new(move |address| {
                log.lock().unwrap().push(address);
                match address.to_string().as_str() {
                    // Nothing listens on port 1.
                    "203.0.113.99" | "2001:db8::99" => SocketAddr::new(there.ip(), 1),
                    _ => there,
                }
            }),
        };
        let door = Some(Door::open_to(folder.path(), world, limits).unwrap());
        Self {
            folder,
            door,
            reached,
        }
    }

    fn connect(&self) -> UnixStream {
        let client = UnixStream::connect(self.door.as_ref().unwrap().socket()).unwrap();
        client.set_read_timeout(Some(PATIENCE)).unwrap();
        client.set_write_timeout(Some(PATIENCE)).unwrap();
        client
    }

    /// The number that the door answers to one request.
    fn ask(&self, request: impl AsRef<[u8]>) -> u16 {
        let mut client = self.connect();
        let _ = client.write_all(request.as_ref());
        status(&mut client)
    }

    fn ask_for(&self, target: &str) -> u16 {
        self.ask(connect_to(target))
    }

    /// The lines of `door.log` without their time.
    fn log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.folder.path().join("door.log")).unwrap();
        text.lines()
            .map(|line| {
                let (time, rest) = line.split_once(' ').unwrap();
                time.parse::<Timestamp>().unwrap();
                rest.to_owned()
            })
            .collect()
    }

    fn reached(&self) -> Vec<String> {
        let reached = self.reached.lock().unwrap();
        reached.iter().map(ToString::to_string).collect()
    }
}

fn addresses(texts: &[&str]) -> Vec<IpAddr> {
    texts.iter().map(|text| text.parse().unwrap()).collect()
}

fn connect_to(target: &str) -> String {
    format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")
}

/// Reads the answer of the door and nothing behind it.
fn status(client: &mut impl Read) -> u16 {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        client.read_exact(&mut byte).unwrap();
        head.extend(byte);
    }
    let head = String::from_utf8(head).unwrap();
    head.split(' ').nth(1).unwrap().parse().unwrap()
}

/// A server on this computer that gives each connection a thread.
fn serve_far(server: fn(TcpStream)) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for client in listener.incoming() {
            let client = client.unwrap();
            thread::spawn(move || server(client));
        }
    });
    address
}

/// Reads all, and only then sends it back.
fn echo_at_the_end(mut client: TcpStream) {
    let mut said = Vec::new();
    client.read_to_end(&mut said).unwrap();
    client.write_all(&said).unwrap();
}

/// Sends bytes until nobody takes them.
fn talk_without_end(mut client: TcpStream) {
    while client.write_all(&[7; 5000]).is_ok() {}
}

/// Bytes that show it if a part is lost, doubled or moved.
fn numbers(count: u32) -> Vec<u8> {
    (0..count).flat_map(u32::to_le_bytes).collect()
}

fn end_of(client: &mut impl Read) -> Vec<u8> {
    let mut rest = Vec::new();
    client.read_to_end(&mut rest).unwrap();
    rest
}

fn own_address() -> IpAddr {
    let probe = UdpSocket::bind("0.0.0.0:0").unwrap();
    // This sends nothing. Without a network the address is that of loopback.
    let _ = probe.connect((FAR, 9));
    match probe.local_addr().unwrap().ip() {
        own if own.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        own => own,
    }
}

/// The inner end for a door.
fn inside(rig: &Rig) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    serve_inside(listener, rig.door.as_ref().unwrap().socket()).unwrap();
    address
}

#[test]
fn a_worker_reaches_another_computer_through_both_ends() {
    let rig = Rig::new(echo_at_the_end);
    let mut client = TcpStream::connect(inside(&rig)).unwrap();
    client
        .write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    assert_eq!(status(&mut client), 200);
    let sent = numbers(500_000);
    client.write_all(&sent).unwrap();
    // One half is closed, and the whole answer still comes.
    client.shutdown(std::net::Shutdown::Write).unwrap();
    assert!(
        end_of(&mut client) == sent,
        "the answer is not what was sent"
    );
    assert_eq!(rig.reached(), [FAR]);
    assert_eq!(rig.log(), ["far.test open"]);
}

#[test]
fn the_door_takes_only_a_request_for_port_443() {
    let rig = Rig::new(echo_at_the_end);
    let long = "a".repeat(254);
    let cases: [(&[u8], &str); 14] = [
        (
            b"CONNECT far.test:80 HTTP/1.1\r\n\r\n",
            "far.test refused: port 80",
        ),
        (
            b"CONNECT far.test:4430 HTTP/1.1\r\n\r\n",
            "far.test refused: port 4430",
        ),
        (
            b"GET http://far.test:443/secret HTTP/1.1\r\n\r\n",
            "- refused: not a CONNECT request",
        ),
        (
            b"connect far.test:443 HTTP/1.1\r\n\r\n",
            "- refused: not a CONNECT request",
        ),
        (
            b"CONNECT far.test:443\r\n\r\n",
            "- refused: not a CONNECT request",
        ),
        (
            b"CONNECT far.test:443 HTTP/1.1 more\r\n\r\n",
            "- refused: not a CONNECT request",
        ),
        (
            b"\xff\xfe\x00 far.test:443 HTTP/1.1\r\n\r\n",
            "- refused: not a CONNECT request",
        ),
        (b"\r\n\r\n", "- refused: not a CONNECT request"),
        (
            b"CONNECT far.test HTTP/1.1\r\n\r\n",
            "- refused: not a host and a port",
        ),
        (
            b"CONNECT :443 HTTP/1.1\r\n\r\n",
            "- refused: not a host and a port",
        ),
        (
            b"CONNECT far.test:65979 HTTP/1.1\r\n\r\n",
            "- refused: not a host and a port",
        ),
        (
            b"CONNECT far\x1b[2J\nx:443 HTTP/1.1\r\n\r\n",
            "- refused: not a host and a port",
        ),
        (
            "CONNECT f\u{e4}r.test:443 HTTP/1.1\r\n\r\n".as_bytes(),
            "- refused: not a host and a port",
        ),
        (
            &connect_to(&format!("{long}:443")).into_bytes(),
            "- refused: not a host and a port",
        ),
    ];
    for (request, line) in &cases {
        assert_eq!(rig.ask(request), 403, "{line}");
    }
    let lines: Vec<&str> = cases.iter().map(|(_, line)| *line).collect();
    assert_eq!(rig.log(), lines);
    assert!(rig.reached().is_empty());

    assert_eq!(rig.ask_for("far.test:443"), 200);
    assert_eq!(rig.ask_for(&format!("[{FAR_6}]:443")), 200);
    assert_eq!(rig.reached(), [FAR, FAR_6]);
    assert_eq!(
        rig.log()[cases.len()..],
        ["far.test open", "2001:db8::7 open"]
    );
}

#[test]
fn the_door_never_opens_to_this_computer() {
    // The names of these go through the look-up of the system, as those of a worker do.
    let rig = Rig::new(echo_at_the_end);
    let own = own_address();
    let cases = [
        ("127.0.0.1", "loopback"),
        ("127.1", "loopback"),
        ("2130706433", "loopback"),
        ("127.8.8.8", "loopback"),
        ("localhost", "loopback"),
        ("[::1]", "loopback"),
        ("[64:ff9b::7f00:1]", "loopback"),
        // NAT64 of a local network, in each place where RFC 6052 lets the IPv4 address stand.
        ("[64:ff9b:1::]", "no address"),
        ("[64:ff9b:1::127.0.0.1]", "loopback"),
        ("[64:ff9b:1:fffe::a9fe:a9fe]", "link-local"),
        ("[64:ff9b:1:a9fe:a9:fe00::]", "link-local"),
        ("[64:ff9b:1:a9:fe:a9fe::]", "link-local"),
        ("[64:ff9b:1:0:a9:fea9:fe00:0]", "link-local"),
        // SIIT, 6to4, both addresses of Teredo, and ISATAP.
        ("[::ffff:0:127.0.0.1]", "loopback"),
        ("[2002:7f00:1::]", "loopback"),
        ("[2002:a9fe:a9fe::1]", "link-local"),
        ("[2001:0:a9fe:a9fe::3cff:8ef8]", "link-local"),
        ("[2001:0:cb00:7107::80ff:fffe]", "loopback"),
        ("[2001:db8::5efe:127.0.0.1]", "loopback"),
        ("[2001:db8::200:5efe:169.254.169.254]", "link-local"),
        ("[2002:cb00:7107::5efe:127.0.0.1]", "loopback"),
        ("0.0.0.0", "no address"),
        ("[::]", "no address"),
        ("169.254.169.254", "link-local"),
        ("[fe80::1]", "link-local"),
        ("[febf::1]", "link-local"),
        ("224.0.0.1", "multicast"),
        ("[ff02::1]", "multicast"),
        ("[::ffff:127.0.0.1]", "inside an IPv6 one"),
        ("[::ffff:203.0.113.7]", "inside an IPv6 one"),
        ("[::203.0.113.7]", "inside an IPv6 one"),
        (
            &own.to_string(),
            if own.is_loopback() {
                "loopback"
            } else {
                "this computer"
            },
        ),
    ];
    for (host, reason) in cases {
        assert_eq!(rig.ask_for(&format!("{host}:443")), 403, "{host}");
        let log = rig.log();
        let line = log.last().unwrap();
        assert!(
            line.contains(" refused: ") && line.contains(reason),
            "{line}"
        );
    }
    assert!(rig.reached().is_empty());

    for host in [
        FAR,
        "[2001:db8::7]",
        "192.168.77.8",
        "[64:ff9b::cb00:7107]",
        "[fd00::8]",
        "[64:ff9b:1::cb00:7107]",
        "[64:ff9b:1:cb00:71:700::]",
        "[2002:cb00:7107::1]",
        "[2001:db8::5efe:cb00:7107]",
    ] {
        assert_eq!(rig.ask_for(&format!("{host}:443")), 200, "{host}");
    }
    let open = [
        FAR,
        FAR_6,
        "192.168.77.8",
        "64:ff9b::cb00:7107",
        "fd00::8",
        "64:ff9b:1::cb00:7107",
        "64:ff9b:1:cb00:71:700::",
        "2002:cb00:7107::1",
        "2001:db8::5efe:cb00:7107",
    ];
    assert_eq!(rig.reached(), open);
}

#[test]
fn the_door_connects_only_to_an_address_that_it_checked() {
    let asked = AtomicUsize::new(0);
    let rig = Rig::with(echo_at_the_end, LIMITS, move |host| {
        Ok(addresses(match host {
            "mixed.test" => &["127.0.0.1", "169.254.1.1", FAR],
            "silent-first.test" => &["203.0.113.99", FAR],
            "silent.test" => &["203.0.113.99"],
            "hidden.test" => &["127.0.0.1", "::1"],
            // Another answer each time, as from a server that wants to lead the door astray.
            "changing.test" if asked.fetch_add(1, Ordering::Relaxed).is_multiple_of(2) => &[FAR],
            "changing.test" => &["127.0.0.1"],
            _ => &[],
        }))
    });
    for (host, answer, reached) in [
        ("mixed.test", 200, &[FAR][..]),
        ("silent-first.test", 200, &["203.0.113.99", FAR]),
        ("silent.test", 502, &["203.0.113.99"]),
        ("hidden.test", 403, &[]),
        ("changing.test", 200, &[FAR]),
        ("changing.test", 403, &[]),
        ("changing.test", 200, &[FAR]),
        ("unknown.test", 502, &[]),
    ] {
        assert_eq!(rig.ask_for(&format!("{host}:443")), answer, "{host}");
        assert_eq!(rig.reached(), reached, "{host}");
        rig.reached.lock().unwrap().clear();
    }
    let log = rig.log();
    assert_eq!(log[2], "silent.test refused: no address answers");
    assert_eq!(log[7], "unknown.test refused: no address found");
}

#[test]
fn a_name_with_many_addresses_costs_only_a_few_tries_in_each_family() {
    let rig = Rig::with(echo_at_the_end, LIMITS, |host| {
        let (mut found, last) = match host {
            "many.test" => (vec!["203.0.113.99"; 40], None),
            // A computer that has no way to the other ones by IPv6 still finds the one by IPv4.
            _ => (vec!["2001:db8::99"; 40], Some(FAR)),
        };
        found.extend(last);
        Ok(addresses(&found))
    });
    assert_eq!(rig.ask_for("many.test:443"), 502);
    let tries = rig.reached().len();
    assert!((2..=5).contains(&tries), "{tries}");
    assert_eq!(rig.ask_for("ipv6-first.test:443"), 200);
    assert_eq!(rig.reached().len(), tries * 2 + 1);
    assert_eq!(rig.reached().last().unwrap(), FAR);
}

#[test]
fn a_request_may_come_in_pieces_and_with_more_behind_it() {
    let rig = Rig::new(echo_at_the_end);
    let mut client = rig.connect();
    for byte in connect_to("far.test:443").bytes() {
        client.write_all(&[byte]).unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(status(&mut client), 200);

    let mut client = rig.connect();
    client
        .write_all((connect_to("far.test:443") + "first words").as_bytes())
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(status(&mut client), 200);
    assert_eq!(end_of(&mut client), b"first words");
}

#[test]
fn a_request_without_an_end_is_refused() {
    let limits = Limits {
        request: QUICK,
        ..LIMITS
    };
    let rig = Rig::with(echo_at_the_end, limits, look_up);
    let started = Instant::now();
    // It never stops to send, but too slowly.
    let mut client = rig.connect();
    let mut slow = client.try_clone().unwrap();
    thread::spawn(move || {
        while slow.write_all(b"C").is_ok() {
            thread::sleep(QUICK / 20)
        }
    });
    assert_eq!(status(&mut client), 403);
    assert!((QUICK..PATIENCE).contains(&started.elapsed()));

    let huge = format!(
        "CONNECT far.test:443 HTTP/1.1\r\nCookie: {}",
        "a".repeat(LONGEST_REQUEST)
    );
    assert_eq!(rig.ask(huge), 403);

    let mut client = rig.connect();
    client.write_all(b"CONNECT far.test:4").unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    assert_eq!(status(&mut client), 403);

    // Somebody who only looks whether the port is open asks for nothing.
    drop(rig.connect());
    assert_eq!(rig.ask_for("far.test:443"), 200);
    let lines = [
        "- refused: the request took too long",
        "- refused: the request is too long",
        "- refused: the request ended too early",
        "far.test open",
    ];
    assert_eq!(rig.log(), lines);
}

/// All ends of all connections of a test are in this program, up to 6 files for each.
fn allow_many_files() {
    let mut files = getrlimit(Resource::Nofile);
    files.current = files.maximum.map(|most| most.min(4096)).or(Some(4096));
    setrlimit(Resource::Nofile, files).unwrap();
}

#[test]
fn two_hundred_connections_work_at_once() {
    allow_many_files();
    let rig = Rig::new(echo_at_the_end);
    let inside = inside(&rig);
    let mut clients: Vec<TcpStream> = (0..200)
        .map(|_| {
            let mut client = TcpStream::connect(inside).unwrap();
            client.set_read_timeout(Some(PATIENCE)).unwrap();
            client
                .write_all(connect_to("far.test:443").as_bytes())
                .unwrap();
            client
        })
        .collect();
    for client in &mut clients {
        assert_eq!(status(client), 200);
    }
    for (at, client) in clients.iter_mut().enumerate() {
        client.write_all(&[at as u8; 9000]).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
    }
    for (at, client) in clients.iter_mut().enumerate() {
        assert_eq!(end_of(client), [at as u8; 9000]);
    }
    assert_eq!(rig.log().len(), 200);
}

#[test]
fn more_connections_than_allowed_wait_for_their_turn() {
    let limits = Limits {
        connections: 3,
        ..LIMITS
    };
    let rig = Rig::with(echo_at_the_end, limits, look_up);
    let open: Vec<UnixStream> = (0..3)
        .map(|_| {
            let mut client = rig.connect();
            client
                .write_all(connect_to("far.test:443").as_bytes())
                .unwrap();
            assert_eq!(status(&mut client), 200);
            client
        })
        .collect();
    let mut next = rig.connect();
    next.write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    next.set_read_timeout(Some(QUICK)).unwrap();
    assert!(
        next.read_exact(&mut [0]).is_err(),
        "a fourth one was served"
    );
    drop(open);
    next.set_read_timeout(Some(PATIENCE)).unwrap();
    assert_eq!(status(&mut next), 200);
}

#[test]
fn silence_ends_a_connection() {
    let limits = Limits {
        idle: QUICK,
        ..LIMITS
    };
    let rig = Rig::with(echo_at_the_end, limits, look_up);
    let mut client = rig.connect();
    client
        .write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    assert_eq!(status(&mut client), 200);
    // Each byte counts, so a slow connection lives longer than the limit.
    let started = Instant::now();
    while started.elapsed() < QUICK * 2 {
        client.write_all(b"a").unwrap();
        thread::sleep(QUICK / 10);
    }
    assert!(
        client.write_all(b"a").is_ok(),
        "it ended while it was in use"
    );
    let silent = Instant::now();
    let _ = client.read_to_end(&mut Vec::new());
    assert!(
        (QUICK / 2..PATIENCE).contains(&silent.elapsed()),
        "{:?}",
        silent.elapsed()
    );
}

#[test]
fn a_reader_that_stops_does_not_block_another() {
    let rig = Rig::new(talk_without_end);
    let mut stuck = rig.connect();
    stuck
        .write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    assert_eq!(status(&mut stuck), 200);
    let mut other = rig.connect();
    other
        .write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    assert_eq!(status(&mut other), 200);
    let mut taken = vec![0; 20 << 20];
    other.read_exact(&mut taken).unwrap();
    assert!(taken.iter().all(|byte| *byte == 7));
}

#[cfg(target_os = "linux")]
#[test]
fn a_computer_that_does_not_answer_is_given_up() {
    // Nobody accepts here, and the queue is full, so the system ignores the next one.
    let deaf = TcpListener::bind("127.0.0.1:0").unwrap();
    rustix::net::listen(&deaf, 0).unwrap();
    let there = deaf.local_addr().unwrap();
    let _queue: Vec<_> = (0..8)
        .map(|_| TcpStream::connect_timeout(&there, QUICK / 10))
        .collect();
    let tried = Arc::new(AtomicUsize::new(0));
    let open = |opening| {
        let folder = tempfile::tempdir().unwrap();
        let tried = Arc::clone(&tried);
        let world = World {
            look_up: Box::new(|host| {
                if host == "slow.test" {
                    thread::sleep(QUICK * 3);
                }
                Ok(addresses(&[FAR; 3]))
            }),
            route: Box::new(move |_| {
                tried.fetch_add(1, Ordering::Relaxed);
                there
            }),
        };
        let limits = Limits { opening, ..LIMITS };
        let door = Door::open_to(folder.path(), world, limits).unwrap();
        (door, folder)
    };
    let (door, folder) = open(QUICK);
    for host in ["far.test", "slow.test"] {
        let started = Instant::now();
        let mut client = UnixStream::connect(door.socket()).unwrap();
        client.set_read_timeout(Some(PATIENCE)).unwrap();
        client
            .write_all(connect_to(&format!("{host}:443")).as_bytes())
            .unwrap();
        assert_eq!(status(&mut client), 502, "{host}");
        assert!((QUICK..QUICK * 2).contains(&started.elapsed()), "{host}");
        // Once the time is up, no other address gets its turn.
        assert_eq!(tried.load(Ordering::Relaxed), 1, "{host}");
    }
    let log = fs::read_to_string(folder.path().join("door.log")).unwrap();
    assert!(
        log.contains("far.test refused: no address answers\n"),
        "{log}"
    );
    assert!(
        log.contains("slow.test refused: the look-up of the name took too long\n"),
        "{log}"
    );

    let (door, _folder) = open(PATIENCE);
    let mut client = UnixStream::connect(door.socket()).unwrap();
    client
        .write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    thread::sleep(QUICK);
    let started = Instant::now();
    drop(door);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(tried.load(Ordering::Relaxed), 2);
}

#[test]
fn closing_ends_everything_at_once() {
    let waits_long = |host: &str| {
        if host == "slow.test" {
            thread::sleep(PATIENCE);
        }
        Ok(Vec::new())
    };
    let mut rig = Rig::with(talk_without_end, LIMITS, waits_long);
    let mut in_transfer = rig.connect();
    in_transfer
        .write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    assert_eq!(status(&mut in_transfer), 200);
    let mut looks_up = rig.connect();
    looks_up
        .write_all(connect_to("slow.test:443").as_bytes())
        .unwrap();
    let mut asks = rig.connect();
    asks.write_all(b"CONNECT").unwrap();
    thread::sleep(QUICK);

    let door = rig.door.take().unwrap();
    let socket = door.socket().to_owned();
    assert!(socket.exists());
    let started = Instant::now();
    drop(door);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    for client in [&mut in_transfer, &mut asks] {
        let _ = client.read_to_end(&mut Vec::new());
    }
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!socket.exists());
}

#[test]
fn a_full_log_shuts_the_door() {
    let limits = Limits { log: 400, ..LIMITS };
    let mut rig = Rig::with(echo_at_the_end, limits, look_up);
    let answers: Vec<u16> = (0..20).map(|_| rig.ask_for("far.test:443")).collect();
    let open = answers.iter().take_while(|answer| **answer == 200).count();
    assert!((1..20).contains(&open), "{answers:?}");
    assert!(
        answers[open..].iter().all(|answer| *answer == 403),
        "{answers:?}"
    );
    let log = rig.log();
    assert_eq!(log.len(), open + 1);
    assert_eq!(log[open], format!("- refused: {FULL}"));
    let path = rig.folder.path().join("door.log");
    assert!(fs::metadata(&path).unwrap().len() <= 400);

    // The limit is that of the file, also for a door that opens again.
    rig.door = None;
    let again = Door::open_to(rig.folder.path(), World::real(), limits).unwrap();
    rig.door = Some(again);
    assert_eq!(rig.ask_for("far.test:443"), 403);
    assert!(fs::metadata(&path).unwrap().len() <= 400);
}

/// Many ask at once, so the last ones come while the log fills.
#[test]
fn a_door_with_a_full_log_looks_nothing_up_and_connects_nowhere() {
    let limits = Limits {
        log: 3000,
        ..LIMITS
    };
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let rig = Rig::with(echo_at_the_end, limits, move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(addresses(&[FAR]))
    });
    thread::scope(|scope| {
        for _ in 0..100 {
            scope.spawn(|| rig.ask_for("near.test:443"));
        }
    });
    let log = rig.log();
    let open = log.iter().filter(|line| *line == "near.test open").count();
    assert!((10..100).contains(&open), "{open}");
    assert_eq!(log.len(), open + 1);
    assert!(log.contains(&format!("- refused: {FULL}")));
    assert_eq!(asked.load(Ordering::Relaxed), open);
    assert_eq!(rig.reached().len(), open);
}

/// A worker can fill the disk. Then the limit of the log is far away, and still nothing opens.
#[cfg(target_os = "linux")]
#[test]
fn a_log_that_takes_no_line_shuts_the_door_too() {
    let file = File::options().append(true).open("/dev/full").unwrap();
    let log = Log(Mutex::new(Paper {
        file,
        left: Some(LIMITS.log),
    }));
    let calls = AtomicUsize::new(0);
    let reach = || Ok(calls.fetch_add(1, Ordering::Relaxed));
    for _ in 0..3 {
        assert!(log.note(None, reach).is_err());
    }
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[test]
fn a_killed_door_leaves_nothing_in_the_way() {
    let folder = tempfile::tempdir().unwrap();
    // As a killed hStack does it, this says no word to its door.
    let killed = std::mem::ManuallyDrop::new(Door::open(folder.path()).unwrap());
    let door = Door::open(folder.path()).unwrap();
    assert_eq!(door.socket(), killed.socket());
    UnixStream::connect(door.socket()).unwrap();
}

#[test]
fn nobody_else_reaches_the_socket_or_reads_the_log() {
    let folder = tempfile::tempdir().unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    fs::set_permissions(folder.path(), Permissions::from_mode(0o755)).unwrap();
    let door = Door::open(folder.path()).unwrap();
    let own = door.socket().parent().unwrap().to_owned();
    assert_eq!(own.parent(), Some(folder.path()));
    assert_eq!(mode(&own), 0o700);
    assert_eq!(mode(&folder.path().join("door.log")), 0o600);
    drop(door);
    assert!(!own.exists());
}

#[test]
fn the_log_is_never_opened_through_a_link() {
    let folder = tempfile::tempdir().unwrap();
    let (elsewhere, log) = (folder.path().join("a"), folder.path().join("door.log"));
    std::os::unix::fs::symlink(&elsewhere, &log).unwrap();
    assert!(Door::open(folder.path()).is_err());
    assert!(!elsewhere.exists());
    fs::write(&elsewhere, "text").unwrap();
    assert!(Door::open(folder.path()).is_err());
    assert_eq!(fs::read(&elsewhere).unwrap(), b"text");
}

/// The worker keeps its end open after the answer. Before, each of these took a place for half an
/// hour.
#[cfg(target_os = "linux")]
#[test]
fn a_connection_whose_other_side_is_gone_ends_and_leaves_its_place() {
    allow_many_files();
    let rig = Rig::new(echo_at_the_end);
    let inside = inside(&rig);
    let refused = || {
        let mut client = TcpStream::connect(inside).unwrap();
        client.set_read_timeout(Some(PATIENCE)).unwrap();
        let request = connect_to("far.test:80");
        client.write_all(request.as_bytes()).unwrap();
        assert_eq!(status(&mut client), 403);
        client
    };
    let kept: Vec<TcpStream> = (0..LIMITS.connections).map(|_| refused()).collect();
    let next = refused();
    drop((kept, next));

    // Here the worker goes, and the other computer says nothing more.
    let limits = Limits {
        connections: 1,
        ..LIMITS
    };
    let silent = |_server: TcpStream| thread::sleep(PATIENCE * 2);
    let rig = Rig::with(silent, limits, look_up);
    for _ in 0..2 {
        assert_eq!(rig.ask_for("far.test:443"), 200);
    }
}

/// What the server below was told after it had said its last word.
static HEARD: Mutex<Vec<u8>> = Mutex::new(Vec::new());

#[test]
fn a_side_that_only_stops_to_talk_still_hears_the_rest() {
    let rig = Rig::new(|mut server| {
        server.write_all(b"bye").unwrap();
        server.shutdown(std::net::Shutdown::Write).unwrap();
        let mut heard = Vec::new();
        server.read_to_end(&mut heard).unwrap();
        *HEARD.lock().unwrap() = heard;
    });
    let mut client = TcpStream::connect(inside(&rig)).unwrap();
    client
        .write_all(connect_to("far.test:443").as_bytes())
        .unwrap();
    assert_eq!(status(&mut client), 200);
    assert_eq!(end_of(&mut client), b"bye");
    let sent = numbers(200_000);
    for part in sent.chunks(100_000) {
        client.write_all(part).unwrap();
        thread::sleep(Duration::from_millis(10));
    }
    drop(client);
    let started = Instant::now();
    while HEARD.lock().unwrap().is_empty() && started.elapsed() < PATIENCE {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(*HEARD.lock().unwrap() == sent, "a part did not arrive");
}

#[cfg(target_os = "linux")]
#[test]
fn the_door_opens_in_a_folder_with_a_long_name() {
    let folder = tempfile::tempdir().unwrap();
    let long = folder.path().join("a".repeat(120));
    fs::create_dir(&long).unwrap();
    let door = Door::open(&long).unwrap();
    let below = door.socket().strip_prefix(&long).unwrap();
    let short = folder.path().join("s");
    std::os::unix::fs::symlink(&long, &short).unwrap();
    UnixStream::connect(short.join(below)).unwrap();
}

/// How many threads of a door and how many open files this program has.
#[cfg(target_os = "linux")]
fn in_use() -> (usize, usize) {
    let threads = fs::read_dir("/proc/self/task").unwrap().filter(|task| {
        let name = task.as_ref().unwrap().path().join("comm");
        fs::read_to_string(name).is_ok_and(|name| name.trim() == "hstack-door")
    });
    let threads = threads.count();
    (threads, fs::read_dir("/proc/self/fd").unwrap().count())
}

/// How many open files a program would inherit that starts now.
#[cfg(target_os = "linux")]
fn inheritable() -> usize {
    let is_inheritable = |file: &io::Result<fs::DirEntry>| {
        let about = fs::read_to_string(file.as_ref().unwrap().path()).unwrap_or_default();
        let flags = about.lines().find_map(|line| line.strip_prefix("flags:"));
        let flags = flags.map(|flags| u32::from_str_radix(flags.trim(), 8).unwrap());
        flags.is_some_and(|flags| flags & 0o2_000_000 == 0)
    };
    let files = fs::read_dir("/proc/self/fdinfo").unwrap();
    files.filter(is_inheritable).count()
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "only `closing_leaves_no_thread_and_no_open_file` starts it, in a program of its own"]
fn count_threads_and_files() {
    let ends_with_its_client = |mut client: TcpStream| {
        let _ = client.set_write_timeout(Some(QUICK));
        talk_without_end(client.try_clone().unwrap());
        let _ = client.read(&mut [0]);
    };
    let mut rig = Rig::new(ends_with_its_client);
    let door = rig.door.take();
    drop(door);
    // A thread that has done its work leaves the system a moment later.
    assert!(soon(|| in_use().0 == 0), "{:?}", in_use());
    let (before, inherited) = (in_use(), inheritable());

    let folder = rig.folder.path();
    let far = serve_far(ends_with_its_client);
    let world = World {
        look_up: Box::new(|_| Ok(addresses(&[FAR]))),
        route: Box::new(move |_| far),
    };
    rig.door = Some(Door::open_to(folder, world, LIMITS).unwrap());
    let clients: Vec<UnixStream> = (0..100)
        .map(|_| {
            let mut client = rig.connect();
            client
                .write_all(connect_to("far.test:443").as_bytes())
                .unwrap();
            assert_eq!(status(&mut client), 200);
            client
        })
        .collect();
    // The thread that looked a name up leaves a moment after its answer.
    assert!(soon(|| in_use().0 == 101), "{:?}", in_use());
    let during = in_use();
    assert!(during.1 >= before.1 + 300, "{during:?}");
    assert_eq!(inheritable(), inherited);
    let started = Instant::now();
    rig.door = None;
    drop(clients);
    // A thread that has done its work leaves the system a moment later. The server of this test has
    // one more listener than before.
    while in_use().0 > 0 || in_use().1 > before.1 + 1 {
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{before:?} {:?}",
            in_use()
        );
        thread::sleep(Duration::from_millis(1));
    }
    let (after, time) = (in_use(), started.elapsed());
    println!("before {before:?}, during {during:?}, after {after:?} in {time:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn closing_leaves_no_thread_and_no_open_file() {
    let done = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "os::linux::door::tests::count_threads_and_files"])
        .args(["--ignored", "--nocapture"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout) + String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success() && said.contains("1 passed"), "{said}");
}

/// Prints how long 200 MB take, directly and through both ends. Use a release build.
#[test]
#[ignore = "a measurement"]
fn a_large_download() {
    const SIZE: usize = 200_000_000;
    let send = |mut client: TcpStream| {
        let part = vec![7; 1 << 16];
        let mut left = SIZE;
        while left > 0 {
            left -= client.write(&part[..left.min(part.len())]).unwrap();
        }
    };
    let take = |mut client: TcpStream| {
        let started = Instant::now();
        let mut part = vec![0; 1 << 16];
        let mut taken = 0;
        while let count @ 1.. = client.read(&mut part).unwrap() {
            taken += count;
        }
        assert_eq!(taken, SIZE);
        started.elapsed()
    };
    let far = serve_far(send);
    let rig = Rig::new(send);
    let inside = inside(&rig);
    for _ in 0..7 {
        let direct = take(TcpStream::connect(far).unwrap());
        let mut client = TcpStream::connect(inside).unwrap();
        client
            .write_all(connect_to("far.test:443").as_bytes())
            .unwrap();
        assert_eq!(status(&mut client), 200);
        println!("direct {direct:?}, through the door {:?}", take(client));
    }
}
