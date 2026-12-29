//! What a view shows, as text, on computers that exist only here.

use std::path::PathBuf;

use super::view::{Computer, view};
use super::*;
use crate::os::cage::{Access, CheckCage, Login, WorkerCage};

/// A computer with these folders and files, and these links.
struct Made {
    there: Vec<PathBuf>,
    links: Vec<(PathBuf, PathBuf)>,
}

impl Made {
    fn new(there: &[&str], links: &[(&str, &str)]) -> Self {
        Self {
            there: there.iter().map(PathBuf::from).collect(),
            links: links
                .iter()
                .map(|(at, to)| (at.into(), to.into()))
                .collect(),
        }
    }

    fn ubuntu(there: &[&str], links: &[(&str, &str)]) -> Self {
        let library = format!("/usr/lib/{}-linux-gnu", std::env::consts::ARCH);
        let system = [library.as_str(), "/usr", "/etc", "/etc/ssl/certs"];
        let top = [("/bin", "usr/bin"), ("/lib", "usr/lib")];
        Self::new(&[&system[..], there].concat(), &[&top[..], links].concat())
    }
}

impl Computer for Made {
    fn exists(&self, path: &Path) -> bool {
        self.there.iter().any(|known| known == path) || self.link(path).is_some()
    }

    fn link(&self, path: &Path) -> Option<PathBuf> {
        let mut links = self.links.iter();
        links.find(|(at, _)| at == path).map(|(_, to)| to.clone())
    }
}

fn worker() -> WorkerCage {
    WorkerCage {
        workspace: "/home/u/.hstack/work/r".into(),
        workspace_access: Access::ReadWrite,
        tmp: "/home/u/.hstack/runs/r/a/tmp".into(),
        home: "/home/u/.hstack/runs/r/a/home".into(),
        login: Login::OwnHome,
        programs: vec!["/opt/claude".into()],
        read_files: Vec::new(),
        read_dirs: Vec::new(),
    }
}

fn check() -> CheckCage {
    CheckCage {
        checkout: "/home/u/.hstack/tmp/c/checkout".into(),
        tmp: "/home/u/.hstack/tmp/c/tmp".into(),
        hidden_home: "/home/u".into(),
        read_dirs: Vec::new(),
        home_links: Vec::new(),
        allow: Vec::new(),
    }
}

/// The view with one option on each line, without the ones that every cage begins with.
fn text(cage: Cage, door: Option<&str>, computer: &Made) -> String {
    let view = view(&cage, door.map(Path::new), computer).unwrap();
    let mut text = String::new();
    for word in &view.args {
        let word = word.to_str().unwrap();
        text += if word.starts_with("--") { "\n" } else { " " };
        text += word;
    }
    let library = std::env::consts::ARCH;
    let (first, rest) = text.split_once("--tmpfs /tmp\n").unwrap();
    assert_eq!(
        first,
        "\n--unshare-user\n--disable-userns\n--unshare-pid\n--unshare-net\n--unshare-ipc\
         \n--unshare-uts\n--unshare-cgroup\n--die-with-parent\n--as-pid-1\n--cap-drop ALL\
         \n--proc /proc\n--dev /dev\n"
    );
    rest.replace(library, "ARCH")
}

fn refusal(cage: Cage, computer: &Made) -> String {
    view(&cage, None, computer).unwrap_err().to_string()
}

#[test]
fn a_worker_sees_what_it_needs_and_changes_only_its_own_folders() {
    let mut cage = worker();
    cage.read_files = vec!["/home/u/.hstack/runs/r/a/brief.md".into()];
    cage.read_dirs = vec!["/home/u/.cargo/registry/src/axum".into(), "/gone".into()];
    let there = [
        "/opt/claude",
        "/home/u/.hstack/work/r/.git",
        "/home/u/.hstack/runs/r/a/brief.md",
        "/home/u/.cargo/registry/src/axum",
    ];
    let computer = Made::ubuntu(&there, &[]);
    let own = "--ro-bind /etc/ssl/certs /etc/ssl/certs
--ro-bind /home/u/.cargo/registry/src/axum /home/u/.cargo/registry/src/axum
--ro-bind /home/u/.hstack/runs/r/a/brief.md /home/u/.hstack/runs/r/a/brief.md
--bind /home/u/.hstack/runs/r/a/home /home/u/.hstack/runs/r/a/home
--bind /home/u/.hstack/runs/r/a/tmp /home/u/.hstack/runs/r/a/tmp
--bind /home/u/.hstack/work/r /home/u/.hstack/work/r
--ro-bind /home/u/.hstack/work/r/.git /home/u/.hstack/work/r/.git
--ro-bind /opt/claude /opt/claude
--ro-bind /usr/lib/ARCH-linux-gnu /usr/lib/ARCH-linux-gnu
--symlink usr/bin /bin
--symlink usr/lib /lib
--ro-bind /home/u/.hstack/runs/r/a/door.sock /run/hstack/door
--remount-ro /";
    let door = "/home/u/.hstack/runs/r/a/door.sock";
    let shown = text(Cage::Worker(cage.clone()), Some(door), &computer);
    assert_eq!(shown, own);

    cage.workspace_access = Access::ReadOnly;
    let shown = text(Cage::Worker(cage), Some(door), &computer);
    let read_only = own
        .replace(
            "--bind /home/u/.hstack/work/r ",
            "--ro-bind /home/u/.hstack/work/r ",
        )
        .replace(
            "--ro-bind /home/u/.hstack/work/r/.git /home/u/.hstack/work/r/.git\n",
            "",
        );
    assert_eq!(shown, read_only);
}

#[test]
fn a_program_is_shown_under_the_path_that_is_started_with_every_link_on_the_way() {
    let mut cage = worker();
    cage.programs = vec!["/home/u/bin/claude".into()];
    // A linked folder, a relative link and an absolute one.
    let links = [
        ("/home/u/bin", "/data/bin"),
        ("/data/bin/claude", "../lib/node_modules/claude/run"),
        (
            "/data/lib/node_modules/claude/run",
            "/data/versions/2/claude",
        ),
    ];
    let computer = Made::ubuntu(&["/home/u/bin/claude", "/data/versions/2/claude"], &links);
    let shown = text(Cage::Worker(cage.clone()), None, &computer);
    for line in [
        "--ro-bind /data/versions/2/claude /data/versions/2/claude\n",
        "--symlink /data/bin /home/u/bin\n",
        "--symlink ../lib/node_modules/claude/run /data/bin/claude\n",
        "--symlink /data/versions/2/claude /data/lib/node_modules/claude/run\n",
    ] {
        assert!(shown.contains(line), "{line}{shown}");
    }
    // A link in a folder that is shown is there already.
    cage.read_dirs = vec!["/data/lib".into()];
    let there = ["/home/u/bin/claude", "/data/versions/2/claude", "/data/lib"];
    let shown = text(
        Cage::Worker(cage.clone()),
        None,
        &Made::ubuntu(&there, &links),
    );
    assert!(!shown.contains(" /data/lib/node_modules"), "{shown}");
    assert!(shown.contains(" /data/bin/claude\n"), "{shown}");

    let circle = [("/a", "/b"), ("/b", "/a")];
    cage.programs = vec!["/a/claude".into()];
    let refused = refusal(Cage::Worker(cage), &Made::ubuntu(&["/a/claude"], &circle));
    assert_eq!(refused, "/a/claude leads through a loop");
}

#[test]
fn a_worker_with_the_home_of_its_user_sees_only_what_is_named_there() {
    let mut cage = worker();
    cage.home = "/home/u".into();
    cage.login = Login::UserHome {
        read: vec!["/home/u/.claude.json".into(), "/home/u/.gone".into()],
        locks: vec![
            "/home/u/.claude/a.lock".into(),
            "/home/u/.claude/b.lock".into(),
        ],
    };
    let there = [
        "/opt/claude",
        "/home/u/.claude.json",
        "/home/u/.claude/a.lock",
    ];
    let shown = text(Cage::Worker(cage), None, &Made::ubuntu(&there, &[]));
    let in_home: Vec<&str> = shown
        .lines()
        .filter(|line| line.contains("/home/u"))
        .collect();
    assert_eq!(
        in_home,
        [
            "--tmpfs /home/u",
            "--bind /home/u/.claude/a.lock /home/u/.claude/a.lock",
            "--ro-bind /home/u/.claude.json /home/u/.claude.json",
            "--bind /home/u/.hstack/runs/r/a/tmp /home/u/.hstack/runs/r/a/tmp",
            "--bind /home/u/.hstack/work/r /home/u/.hstack/work/r",
            "--remount-ro /home/u",
        ]
    );
}

#[test]
fn a_check_sees_the_system_and_its_tool_folders() {
    let mut cage = check();
    cage.read_dirs = vec!["/usr/bin".into(), "/home/u/.rustup".into()];
    let there = ["/usr/bin", "/home/u/.rustup", "/lib64"];
    let shown = text(Cage::Check(cage), None, &Made::ubuntu(&there, &[]));
    assert_eq!(
        shown,
        "--ro-bind /etc /etc
--bind /home/u/.hstack/tmp/c/checkout /home/u/.hstack/tmp/c/checkout
--bind /home/u/.hstack/tmp/c/tmp /home/u/.hstack/tmp/c/tmp
--ro-bind /home/u/.rustup /home/u/.rustup
--ro-bind /lib64 /lib64
--ro-bind /usr /usr
--symlink usr/bin /bin
--symlink usr/lib /lib
--remount-ro /"
    );
}

#[test]
fn a_home_folder_in_a_folder_of_the_system_is_hidden() {
    let mut cage = check();
    cage.hidden_home = "/opt/u".into();
    cage.checkout = "/opt/u/work".into();
    let shown = text(Cage::Check(cage), None, &Made::ubuntu(&["/opt"], &[]));
    let (first, rest) = shown.split_once("--ro-bind /opt /opt\n").unwrap();
    assert!(!first.contains("/opt"), "{shown}");
    assert!(rest.starts_with("--tmpfs /opt/u\n--bind /opt/u/work /opt/u/work\n"));
    assert!(rest.ends_with("--remount-ro /opt/u\n--remount-ro /"));
}

#[test]
fn what_would_open_the_cage_is_refused() {
    let computer = Made::ubuntu(
        &["/opt/claude", "/home", "/"],
        &[
            ("/home/u/.hstack/work/r/.git", "/elsewhere"),
            ("/up", "/home"),
        ],
    );
    let refused = refusal(Cage::Worker(worker()), &computer);
    assert!(
        refused.contains("/.git is a link to /elsewhere"),
        "{refused}"
    );
    for folder in ["/", "/home", "/up", "/home/u"] {
        let change: [fn(&mut CheckCage, PathBuf); 3] = [
            |cage, folder| cage.checkout = folder,
            |cage, folder| cage.tmp = folder,
            |cage, folder| cage.read_dirs.push(folder),
        ];
        for change in change {
            let mut cage = check();
            change(&mut cage, folder.into());
            let refused = refusal(Cage::Check(cage), &computer);
            assert!(refused.contains("would expose the home directory /home/u"));
        }
    }
    let mut cage = worker();
    cage.programs.clear();
    let refused = refusal(Cage::Worker(cage.clone()), &computer);
    assert_eq!(refused, "a worker profile needs at least one binary");
    cage.programs = vec!["/opt/a\nb".into()];
    assert!(refusal(Cage::Worker(cage), &computer).contains("unsafe"));
}
