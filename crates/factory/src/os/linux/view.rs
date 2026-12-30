//! What a caged program sees of the computer, as arguments of `bwrap`.
//!
//! A program sees nothing but what this lists, and it sees that at the same path as outside. Links
//! on the way to a path are shown as they are, so a program behind several links starts.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use crate::os::Unsupported;
use crate::os::cage::{
    Access, Cage, CageError, CheckCage, Login, WorkerCage, check_path, refuse_home_inside,
};

/// Where the door of a worker is in the cage. Short, because a socket path has at most 107 bytes.
pub(super) const DOOR: &str = "/run/hstack/door";
/// Where hStack itself is in the cage, to be its process 1.
pub(super) const OWN_PROGRAM: &str = "/run/hstack/hstack";

/// Both cages begin with these. `walls.sh` of the trial took one away at a time, and an attack got
/// through each time.
const FLAGS: &[&str] = &[
    // Its own users, processes, network, memory areas and names. No further user namespace, because
    // that is the way to mount something.
    "--unshare-user",
    "--disable-userns",
    "--unshare-pid",
    "--unshare-net",
    "--unshare-ipc",
    "--unshare-uts",
    "--unshare-cgroup",
    "--die-with-parent",
    "--as-pid-1",
    "--cap-drop",
    "ALL",
    "--proc",
    "/proc",
    "--dev",
    "/dev",
    "--tmpfs",
    "/tmp",
];

/// What a worker sees of the system, each with its reason. The trial took them away one at a time
/// with `claude` 2.1.358 and `agy` 1.6.5. A path that this computer does not have is left out.
const WORKER_SYSTEM: &[&str] = &[
    // The loader that starts a program, on arm64 and on x64.
    "/usr/lib/ld-linux-aarch64.so.1",
    "/usr/lib64/ld-linux-x86-64.so.2",
    // Where the loader finds each library.
    "/etc/ld.so.cache",
    // Certificates, and the two folders that the links among them lead to.
    "/etc/ssl/certs",
    "/usr/share/ca-certificates",
    "/usr/local/share/ca-certificates",
    // Where OpenSSL looks for them.
    "/usr/lib/ssl",
    "/etc/ssl/openssl.cnf",
    // The name of the user, and where to look names up. `agy` opens both files.
    "/etc/passwd",
    "/etc/group",
    "/etc/nsswitch.conf",
    "/etc/hosts",
    // The local time.
    "/etc/localtime",
    "/usr/share/zoneinfo",
];

/// Where the libraries are on a system that has no folder for each processor type.
const OTHER_LIBRARIES: &[&str] = &["/usr/lib64", "/usr/lib"];

/// What a check sees of the system. It may start any program there.
const CHECK_SYSTEM: &[&str] = &[
    "/usr", // Programs and libraries.
    "/etc", // Settings. `cc` is a link through `/etc/alternatives`.
    "/opt", // Where other tools get installed.
];

/// Folders that are links into `/usr`. Programs name their loader and their shell through them.
const TOP_LINKS: &[&str] = &["/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"];

/// What the view asks about this computer.
pub(super) trait Computer {
    fn exists(&self, path: &Path) -> bool;
    /// Where a link leads, as it is written there. `None` if the path is no link.
    fn link(&self, path: &Path) -> Option<PathBuf>;
}

pub(super) struct ThisComputer;

impl Computer for ThisComputer {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn link(&self, path: &Path) -> Option<PathBuf> {
        path.read_link().ok()
    }
}

/// All that a caged program sees.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct View {
    /// Arguments of `bwrap`, without what differs from start to start.
    pub(super) args: Vec<OsString>,
    /// The folder that a program starts in if its command names none.
    pub(super) work: PathBuf,
}

/// `door` is the socket that leads a worker out.
pub(super) fn view(
    cage: &Cage,
    door: Option<&Path>,
    computer: &impl Computer,
) -> Result<View, CageError> {
    let mut sights = Sights {
        computer,
        shown: BTreeMap::new(),
        links: BTreeMap::new(),
    };
    let work = match cage {
        Cage::Worker(cage) => sights.of_worker(cage)?,
        Cage::Check(cage) => sights.of_check(cage)?,
    };
    let mut args: Vec<OsString> = FLAGS.iter().map(OsString::from).collect();
    sights.write(&mut args);
    if let Some(door) = door {
        args.extend(["--ro-bind".as_ref(), door.as_os_str(), DOOR.as_ref()].map(OsStr::to_owned));
    }
    args.extend(["--remount-ro", "/"].map(OsString::from));
    Ok(View { args, work })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    ReadOnly,
    ReadWrite,
    /// An empty folder that hides what is really there.
    Empty,
}

struct Sights<'a, C> {
    computer: &'a C,
    /// By their real path. A folder comes before what is in it, so the smaller one lies on top.
    shown: BTreeMap<PathBuf, Sight>,
    /// Each link by where it is, with where it leads.
    links: BTreeMap<PathBuf, PathBuf>,
}

impl<C: Computer> Sights<'_, C> {
    fn of_worker(&mut self, cage: &WorkerCage) -> Result<PathBuf, CageError> {
        if cage.programs.is_empty() {
            return Err(CageError::NoProgram);
        }
        self.system(WORKER_SYSTEM)?;
        let libraries = format!("/usr/lib/{}-linux-gnu", std::env::consts::ARCH);
        if self.computer.exists(Path::new(&libraries)) {
            self.system(&[&libraries])?;
        } else {
            self.system(OTHER_LIBRARIES)?;
        }
        let home = self.real(&cage.home)?;
        let read_dirs = self.all_if_there(&cage.read_dirs)?;
        for file in &cage.read_files {
            if !self.computer.exists(file) {
                let file = file.display();
                return Err(CageError::System(format!(
                    "{file} does not exist, but the worker has to read it"
                )));
            }
            self.show(file, Sight::ReadOnly)?;
        }
        self.all_if_there(&cage.programs)?;
        match &cage.login {
            Login::OwnHome => self.show(&cage.home, Sight::ReadWrite)?,
            Login::UserHome { .. } => {
                return Err(CageError::Unsupported(Unsupported {
                    what: "a worker that uses the password store of the system",
                }));
            }
        };
        let tmp = self.show(&cage.tmp, Sight::ReadWrite)?;
        let work = match cage.workspace_access {
            Access::ReadOnly => self.show(&cage.workspace, Sight::ReadOnly)?,
            Access::ReadWrite => {
                let work = self.show(&cage.workspace, Sight::ReadWrite)?;
                let git = work.join(".git");
                if let Some(target) = self.computer.link(&git) {
                    return Err(CageError::System(format!(
                        "{} is a link to {}, so a worker could change what Git runs there",
                        git.display(),
                        target.display()
                    )));
                }
                if self.computer.exists(&git) {
                    self.shown.insert(git, Sight::ReadOnly);
                }
                work
            }
        };
        refuse_home_inside(&home, [&work, &tmp].into_iter().chain(&read_dirs))?;
        Ok(work)
    }

    fn of_check(&mut self, cage: &CheckCage) -> Result<PathBuf, CageError> {
        self.system(CHECK_SYSTEM)?;
        let home = self.real(&cage.hidden_home)?;
        if self.holder(&home).is_some() {
            self.shown.insert(home.clone(), Sight::Empty);
        }
        let read_dirs = self.all_if_there(&cage.read_dirs)?;
        let tmp = self.show(&cage.tmp, Sight::ReadWrite)?;
        let work = self.show(&cage.checkout, Sight::ReadWrite)?;
        refuse_home_inside(&home, [&work, &tmp].into_iter().chain(&read_dirs))?;
        Ok(work)
    }

    /// Shows what a system has of these, and its links into `/usr`.
    fn system(&mut self, paths: &[&str]) -> Result<(), CageError> {
        for path in TOP_LINKS.iter().map(Path::new) {
            if let Some(target) = self.computer.link(path) {
                self.links.insert(path.to_owned(), target);
            } else if paths.contains(&"/usr") && self.computer.exists(path) {
                self.shown.insert(path.to_owned(), Sight::ReadOnly);
            }
        }
        for path in paths.iter().map(Path::new) {
            if self.computer.exists(path) {
                // `bwrap` puts the file itself there if this is a link.
                self.shown.insert(path.to_owned(), Sight::ReadOnly);
            }
        }
        Ok(())
    }

    /// Shows what is there of these for reading, and gives all their real paths.
    fn all_if_there<'p>(
        &mut self,
        paths: impl IntoIterator<Item = &'p PathBuf>,
    ) -> Result<Vec<PathBuf>, CageError> {
        let mut real = Vec::new();
        for path in paths {
            real.push(if self.computer.exists(path) {
                self.show(path, Sight::ReadOnly)?
            } else {
                self.real(path)?
            });
        }
        Ok(real)
    }

    /// Shows a file or a folder, with the links that lead to it, and gives its real path.
    fn show(&mut self, path: &Path, sight: Sight) -> Result<PathBuf, CageError> {
        let (real, links) = self.follow(path)?;
        self.links.extend(links);
        self.shown.insert(real.clone(), sight);
        Ok(real)
    }

    fn real(&self, path: &Path) -> Result<PathBuf, CageError> {
        Ok(self.follow(path)?.0)
    }

    /// The real path, and each link on the way there.
    fn follow(&self, path: &Path) -> Result<(PathBuf, Vec<(PathBuf, PathBuf)>), CageError> {
        check_path(path)?;
        let words = |path: &Path| -> VecDeque<OsString> {
            let parts = path.components();
            parts.map(|part| part.as_os_str().to_owned()).collect()
        };
        let (mut left, mut real, mut links) = (words(path), PathBuf::from("/"), Vec::new());
        while let Some(word) = left.pop_front() {
            match Path::new(&word).components().next() {
                Some(Component::RootDir) => real = PathBuf::from("/"),
                Some(Component::ParentDir) => _ = real.pop(),
                Some(Component::Normal(name)) => {
                    let next = real.join(name);
                    let Some(target) = self.computer.link(&next) else {
                        real = next;
                        continue;
                    };
                    if links.len() == MOST_LINKS {
                        let path = path.display();
                        return Err(CageError::System(format!("{path} leads through a loop")));
                    }
                    check_path(&target)?;
                    let mut inside = words(&target);
                    inside.append(&mut left);
                    left = inside;
                    links.push((next, target));
                }
                _ => {}
            }
        }
        Ok((real, links))
    }

    /// How the nearest folder above a path is shown.
    fn holder(&self, path: &Path) -> Option<Sight> {
        let mut above = path.ancestors().skip(1);
        above.find_map(|folder| self.shown.get(folder).copied())
    }

    fn write(&self, args: &mut Vec<OsString>) {
        let mut add = |words: &[&OsStr]| args.extend(words.iter().map(|word| (*word).to_owned()));
        let is_there = |path| matches!(self.holder(path), Some(Sight::ReadOnly | Sight::ReadWrite));
        for (path, sight) in &self.shown {
            let path = path.as_os_str();
            match sight {
                Sight::ReadOnly if self.holder(path.as_ref()) == Some(Sight::ReadOnly) => {}
                Sight::ReadOnly => add(&["--ro-bind".as_ref(), path, path]),
                Sight::ReadWrite => add(&["--bind".as_ref(), path, path]),
                Sight::Empty => add(&["--tmpfs".as_ref(), path]),
            }
        }
        for (at, target) in self.links.iter().filter(|(at, _)| !is_there(at)) {
            add(&["--symlink".as_ref(), target.as_ref(), at.as_ref()]);
        }
        for (path, _) in self
            .shown
            .iter()
            .filter(|(_, sight)| **sight == Sight::Empty)
        {
            add(&["--remount-ro".as_ref(), path.as_ref()]);
        }
    }
}

/// As many as the kernel follows.
const MOST_LINKS: usize = 40;
