use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::fs::{CWD, Mode, mkfifoat};
use serde_json::json;
use tempfile::{TempDir, tempdir};

use super::*;
use crate::os::testing::{Recorded, make_link, mode_of, set_mode, with_names};

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn make_pipe(path: &Path) {
    mkfifoat(CWD, path, Mode::from_raw_mode(0o640)).unwrap();
}

/// Checks that each path leads where Python said. The recorded answers name `folder` as `$ROOT`.
fn assert_resolve_as_in_python(test: &str, folder: &Path, paths: &[PathBuf]) {
    let real = folder.canonicalize().unwrap();
    let own = Path::new(env!("CARGO_MANIFEST_DIR"))
        .canonicalize()
        .unwrap();
    let above = real.parent().unwrap();
    let names = [(&*real, "$ROOT"), (above, "$ABOVE"), (&own, "$CRATE")];
    let names = names.map(|(from, to)| (from.to_str().unwrap(), to));
    let resolved: Vec<PathBuf> = paths.iter().map(|path| resolve(path)).collect();
    let recorded = Recorded::of(&format!("paths/{test}"));
    recorded.check(
        &format!("{paths:#?}"),
        &with_names(&json!(resolved), &names),
    );
}

#[test]
fn a_path_resolves_as_in_python() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    fs::create_dir_all(root.join("real/deep/er")).unwrap();
    fs::write(root.join("real/file"), "x").unwrap();
    for (link, target) in [
        ("real/up", ".."),
        ("near", "real/deep"),
        ("chain", "near/er"),
        ("nowhere", "gone/away"),
        ("to file", "real/file"),
        ("circle", "circle"),
        ("real/deep/out", "../../near/../file"),
    ] {
        make_link(Path::new(target), &root.join(link));
    }
    make_link(&root.join("real"), &root.join("far"));
    let below = [
        "",
        ".",
        "real",
        "real/",
        "real//deep/./er",
        "near",
        "near/..",
        "near/../..",
        "chain/..",
        "far/deep",
        "far/up/near/er",
        "real/up/up",
        "nowhere",
        "nowhere/x/..",
        "gone/../near/er",
        "gone/x/../../far",
        "to file",
        "to file/x",
        "to file/../deep",
        "real/deep/out",
        "REAL/deep",
        "é/漢 字/it's",
        "circle",
        "circle/x",
        "circle/../near",
    ];
    let mut paths: Vec<PathBuf> = below.iter().map(|path| root.join(path)).collect();
    let others = ["", "/", "/..", "src", "../factory/./src", "gone/.."];
    paths.extend(others.map(PathBuf::from));
    assert_resolve_as_in_python("links", root, &paths);
    // On macOS this is a link of the system.
    let shared = Path::new("/tmp").canonicalize().unwrap();
    assert_eq!(resolve(Path::new("/../tmp")), shared);
}

#[test]
fn a_chain_of_links_is_followed_to_its_end_however_long_it_is() {
    let folder = tempdir().unwrap();
    let root = resolve(folder.path());
    let private = root.join("private");
    fs::create_dir_all(private.join("deep")).unwrap();
    let mut paths = Vec::new();
    for length in [39, 41, 45, 300] {
        let chain = root.join(length.to_string());
        fs::create_dir(&chain).unwrap();
        make_link(Path::new("../private"), &chain.join("1"));
        for link in 2..=length {
            make_link(
                Path::new(&(link - 1).to_string()),
                &chain.join(link.to_string()),
            );
        }
        let start = chain.join(length.to_string());
        assert_eq!(resolve(&start), private);
        paths.extend(["", "deep", "gone", "..", "../private/deep"].map(|part| start.join(part)));
    }
    assert_resolve_as_in_python("long_chains", &root, &paths);
}

#[test]
fn a_circle_of_links_ends_where_python_ends() {
    let folder = tempdir().unwrap();
    let mut paths = Vec::new();
    for length in 1..=3 {
        let root = folder.path().join(length.to_string());
        fs::create_dir(&root).unwrap();
        for link in 0..length {
            let next = ((link + 1) % length).to_string();
            make_link(Path::new(&next), &root.join(link.to_string()));
        }
        make_link(Path::new("0/x"), &root.join("in"));
        make_link(&root.join("in/../0"), &root.join("far"));
        for start in (0..length)
            .map(|link| link.to_string())
            .chain(["in".into(), "far".into()])
        {
            paths.extend(
                ["", "x", "..", "../0", "x/../../in"].map(|part| root.join(&start).join(part)),
            );
        }
    }
    assert_resolve_as_in_python("circles", folder.path(), &paths);
}

/// Each link names the one before it twice, so a walk that forgets where a link leads never ends.
#[test]
fn links_that_double_the_way_take_no_time() {
    let folder = tempdir().unwrap();
    let root = resolve(folder.path());
    fs::create_dir(root.join("0")).unwrap();
    for link in 1..=64 {
        let before = link - 1;
        make_link(
            Path::new(&format!("{before}/../{before}")),
            &root.join(link.to_string()),
        );
    }
    assert_eq!(resolve(&root.join("64")), root.join("0"));
}

#[test]
fn links_that_lead_to_each_other_by_chance_resolve_as_in_python() {
    let folder = tempdir().unwrap();
    // Each run has the same numbers.
    let mut state = 1_u64;
    let mut below = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(state >> 33).unwrap() % limit
    };
    let links = ["a", "b", "c", "d", "in/a", "in/b", "in/c", "in/d"];
    let parts = ["a", "b", "c", "d", "in", "in/a", "..", ".", "gone"];
    let mut paths = Vec::new();
    for place in 0..12 {
        let root = folder.path().join(place.to_string());
        fs::create_dir_all(root.join("in")).unwrap();
        for link in links {
            let mut target = if below(4) == 0 {
                root.clone()
            } else {
                PathBuf::new()
            };
            for _ in 0..=below(3) {
                target.push(parts[below(parts.len())]);
            }
            make_link(&target, &root.join(link));
            paths.push(root.join(link));
            paths.extend(parts.map(|part| root.join(link).join(part)));
        }
    }
    assert_resolve_as_in_python("by_chance", folder.path(), &paths);
}

#[test]
fn an_atomic_write_replaces_a_file_and_leaves_nothing_beside_it() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("result.json");
    write_atomic(&path, b"one").unwrap();
    assert_eq!(mode_of(&path), 0o600);
    write_atomic(&path, b"two").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"two");

    let link = folder.path().join("link");
    make_link(&path, &link);
    write_atomic(&link, b"three").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"two");
    assert!(!link.is_symlink());
    assert_eq!(names_in(folder.path()), ["link", "result.json"]);
}

#[test]
fn an_atomic_write_that_fails_changes_nothing() {
    let folder = tempdir().unwrap();
    let taken = folder.path().join("taken");
    fs::create_dir_all(taken.join("inside")).unwrap();
    let error = write_atomic(&taken, b"x").unwrap_err();
    assert_eq!(error.path, taken);
    assert_eq!(names_in(folder.path()), ["taken"]);
    let missing = folder.path().join("gone/file");
    let error = write_atomic(&missing, b"x").unwrap_err();
    assert_eq!(error.source.kind(), ErrorKind::NotFound);
    assert!(write_atomic(Path::new("/"), b"x").is_err());
}

#[test]
fn only_one_finished_file_gets_the_name() {
    let folder = tempdir().unwrap();
    let [first, second, name] = ["first", "second", "name"].map(|name| folder.path().join(name));
    fs::write(&first, "1").unwrap();
    fs::write(&second, "2").unwrap();
    assert!(publish(&first, &name).unwrap());
    assert!(!publish(&second, &name).unwrap());
    assert_eq!(fs::read(&name).unwrap(), b"1");
    assert!(first.exists() && second.exists());
    let missing = folder.path().join("gone");
    let error = publish(&missing, &folder.path().join("other")).unwrap_err();
    assert_eq!(error.source.kind(), ErrorKind::NotFound);
}

#[test]
fn a_new_file_never_takes_a_name_that_exists() {
    let folder = tempdir().unwrap();
    let [own, shared, link, target] =
        ["own", "shared", "link", "target"].map(|name| folder.path().join(name));
    create_file(&own, b"a", Readers::Owner).unwrap();
    create_file(&shared, b"b", Readers::Everyone).unwrap();
    assert_eq!((mode_of(&own), mode_of(&shared)), (0o600, 0o644));
    make_link(&target, &link);
    for taken in [&own, &link] {
        let error = create_file(taken, b"c", Readers::Owner).unwrap_err();
        assert_eq!(error.source.kind(), ErrorKind::AlreadyExists);
    }
    assert_eq!(fs::read(&own).unwrap(), b"a");
    assert!(!target.exists());
}

#[test]
fn a_private_folder_is_new_and_closed_to_others() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("own");
    create_private_folder(&path).unwrap();
    assert_eq!(mode_of(&path), 0o700);
    let again = create_private_folder(&path).unwrap_err();
    assert_eq!(again.source.kind(), ErrorKind::AlreadyExists);
    let deep = create_private_folder(&folder.path().join("a/b")).unwrap_err();
    assert_eq!(deep.source.kind(), ErrorKind::NotFound);
}

#[test]
fn a_folder_can_be_saved() {
    let folder = tempdir().unwrap();
    sync_folder(folder.path()).unwrap();
    let error = sync_folder(&folder.path().join("gone")).unwrap_err();
    assert_eq!(error.source.kind(), ErrorKind::NotFound);
}

#[test]
fn two_names_of_one_folder_are_the_same_file() {
    let folder = tempdir().unwrap();
    let [real, link, other] = ["real", "link", "other"].map(|name| folder.path().join(name));
    fs::create_dir(&real).unwrap();
    fs::create_dir(&other).unwrap();
    make_link(&real, &link);
    assert!(is_same_file(&real, &link));
    assert!(!is_same_file(&real, &other));
    assert!(!is_same_file(&real, &folder.path().join("gone")));
}

/// A home as a worker leaves it, with a login token at [`TOKEN`].
fn home_with_token(content: &str) -> TempDir {
    let folder = tempdir().unwrap();
    let token = folder.path().join("home").join(TOKEN);
    fs::create_dir_all(token.parent().unwrap()).unwrap();
    fs::write(&token, content).unwrap();
    folder
}

const TOKEN: &str = ".gemini/cli/token";
const LIMIT: usize = 8;

fn read_token(folder: &TempDir) -> Option<Vec<u8>> {
    read_beneath(&folder.path().join("home"), Path::new(TOKEN), LIMIT)
}

#[test]
fn a_token_is_read_up_to_its_limit() {
    for (content, expected) in [
        ("token", Some("token")),
        ("12345678", Some("12345678")),
        ("123456789", None),
        ("", None),
    ] {
        let read = read_token(&home_with_token(content));
        assert_eq!(read.as_deref(), expected.map(str::as_bytes), "{content:?}");
    }
}

#[test]
fn a_token_behind_a_link_at_any_step_is_not_read() {
    for step in [
        "home",
        "home/.gemini",
        "home/.gemini/cli",
        "home/.gemini/cli/token",
    ] {
        let folder = home_with_token("token");
        let (at, moved) = (folder.path().join(step), folder.path().join("moved"));
        fs::rename(&at, &moved).unwrap();
        make_link(&moved, &at);
        let token = folder.path().join("home").join(TOKEN);
        assert_eq!(
            fs::read(token).unwrap(),
            b"token",
            "the link must lead there"
        );
        assert_eq!(read_token(&folder), None, "{step}");
    }
}

#[test]
fn a_token_that_is_no_plain_file_with_one_name_is_not_read() {
    let folder = home_with_token("token");
    let token = folder.path().join("home").join(TOKEN);
    let second = folder.path().join("second");
    fs::hard_link(&token, &second).unwrap();
    assert_eq!(read_token(&folder), None);
    fs::remove_file(&second).unwrap();
    assert_eq!(read_token(&folder).as_deref(), Some(b"token".as_slice()));

    fs::remove_file(&token).unwrap();
    assert_eq!(read_token(&folder), None);
    fs::create_dir(&token).unwrap();
    assert_eq!(read_token(&folder), None);
    fs::remove_dir(&token).unwrap();
    make_pipe(&token);
    assert_eq!(read_token(&folder), None);
    // A pipe with a writer and data in it reads like a file.
    let mut both_ends = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&token)
        .unwrap();
    both_ends.write_all(b"token").unwrap();
    assert_eq!(read_token(&folder), None);
}

#[test]
fn a_path_that_leaves_its_folder_is_not_read() {
    let folder = home_with_token("token");
    let home = folder.path().join("home");
    let absolute = home.join(TOKEN);
    for path in [
        Path::new("../home/.gemini/cli/token"),
        Path::new(".gemini/../.gemini/cli/token"),
        Path::new(""),
        &absolute,
    ] {
        assert_eq!(read_beneath(&home, path, LIMIT), None, "{path:?}");
    }
}

/// A folder with one of each thing that an install leaves behind.
fn mixed_folder(root: &Path) -> PathBuf {
    let from = root.join("from");
    fs::create_dir_all(from.join("bin")).unwrap();
    fs::create_dir_all(from.join("empty")).unwrap();
    fs::create_dir_all(from.join("locked/in")).unwrap();
    fs::write(from.join("bin/tool"), "#!/bin/sh\n").unwrap();
    set_mode(&from.join("bin/tool"), 0o755);
    fs::write(from.join("plain é"), "text").unwrap();
    fs::write(from.join("locked/in/code"), "x").unwrap();
    set_mode(&from.join("locked/in/code"), 0o444);
    set_mode(&from.join("locked/in"), 0o555);
    set_mode(&from.join("locked"), 0o500);
    set_mode(&from.join("empty"), 0o711);
    make_link(Path::new("../bin/tool"), &from.join("bin/near"));
    make_link(&from.join("empty"), &from.join("far"));
    make_link(Path::new("gone"), &from.join("nowhere"));
    make_pipe(&from.join("pipe"));
    from
}

/// Name, kind, mode, target of a link, content, and the time of change of a file.
type Described = (PathBuf, String, u32, Option<PathBuf>, Option<Vec<u8>>, i64);

fn describe(folder: &Path) -> Vec<Described> {
    let mut found = Vec::new();
    for path in FolderState::of(folder).unwrap().entries.into_keys() {
        let at = folder.join(&path);
        let known = fs::symlink_metadata(&at).unwrap();
        let kind = known.file_type();
        found.push((
            path,
            format!("{kind:?}"),
            known.mode(),
            fs::read_link(&at).ok(),
            kind.is_file().then(|| fs::read(&at).unwrap()),
            if kind.is_file() {
                known.mtime_nsec()
            } else {
                0
            },
        ));
    }
    found
}

#[test]
fn a_copy_keeps_links_modes_and_contents() {
    let folder = tempdir().unwrap();
    let from = mixed_folder(folder.path());
    set_mode(&from, 0o750);
    let to = folder.path().join("new/place/to");
    copy_folder(&from, &to).unwrap();
    let copied = describe(&to);
    assert_eq!(copied.len(), 11);
    let without_time = |mut found: Vec<Described>| {
        found.iter_mut().for_each(|entry| entry.5 = 0);
        found
    };
    assert_eq!(without_time(copied), without_time(describe(&from)));
    assert_eq!(mode_of(&to), 0o750);
}

#[cfg(target_os = "macos")]
#[test]
fn a_copy_equals_that_of_cp_and_shares_the_data_on_the_disk() {
    let folder = tempdir().unwrap();
    let from = mixed_folder(folder.path());
    fs::write(from.join("large"), vec![7; 1 << 20]).unwrap();
    fs::File::open(from.join("large"))
        .unwrap()
        .sync_all()
        .unwrap();
    let [ours, theirs, plain] = ["ours", "theirs", "plain"].map(|name| folder.path().join(name));
    copy_folder(&from, &ours).unwrap();
    let done = std::process::Command::new("/bin/cp")
        .args(["-cRP", "--"])
        .args([&from, &theirs])
        .status()
        .unwrap();
    assert!(done.success());
    assert_eq!(describe(&ours), describe(&theirs));
    let data = place_on_disk(&from.join("large"));
    assert_eq!(place_on_disk(&ours.join("large")), data);
    assert_eq!(place_on_disk(&theirs.join("large")), data);
    fs::write(&plain, fs::read(from.join("large")).unwrap()).unwrap();
    fs::File::open(&plain).unwrap().sync_all().unwrap();
    assert_ne!(place_on_disk(&plain), data);
}

/// Where the disk holds the first byte of a file.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "no crate has this call")]
fn place_on_disk(path: &Path) -> i64 {
    use std::os::fd::AsRawFd;
    let file = fs::File::open(path).unwrap();
    let mut place = libc::log2phys {
        l2p_flags: 0,
        l2p_contigbytes: 4096,
        l2p_devoffset: 0,
    };
    // SAFETY: the file is open and `place` is the structure that this command reads and writes.
    let code = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_LOG2PHYS_EXT, &raw mut place) };
    assert_eq!(code, 0, "{}", io::Error::last_os_error());
    place.l2p_devoffset
}

#[test]
fn a_copy_that_fails_leaves_nothing_behind() {
    let folder = tempdir().unwrap();
    let from = mixed_folder(folder.path());
    let to = folder.path().join("to");
    set_mode(&from.join("plain é"), 0o000);
    let error = copy_folder(&from, &to).unwrap_err();
    assert_eq!(error.source.kind(), ErrorKind::PermissionDenied);
    assert!(!to.exists());
    set_mode(&from.join("plain é"), 0o600);
    copy_folder(&from, &to).unwrap();
}

#[test]
fn a_copy_needs_a_real_folder_and_a_free_name() {
    let folder = tempdir().unwrap();
    let from = mixed_folder(folder.path());
    let [link, dangling, free] = ["link", "dangling", "free"].map(|name| folder.path().join(name));
    make_link(&from, &link);
    make_link(Path::new("gone"), &dangling);
    for source in [&link, &from.join("bin/tool"), &folder.path().join("gone")] {
        assert!(copy_folder(source, &free).is_err(), "{source:?}");
        assert!(!free.exists());
    }
    for taken in [&dangling, &from.join("empty")] {
        let error = copy_folder(&from, taken).unwrap_err();
        assert_eq!(error.source.kind(), ErrorKind::AlreadyExists);
    }
    assert!(dangling.is_symlink());
    assert!(names_in(&from.join("empty")).is_empty());
}

#[test]
fn a_write_protected_folder_can_be_removed() {
    let folder = tempdir().unwrap();
    let from = mixed_folder(folder.path());
    set_mode(&from, 0o500);
    assert!(fs::remove_dir_all(&from).is_err(), "it must be protected");
    assert!(remove_folder(&from));
    assert!(names_in(folder.path()).is_empty());
    assert!(remove_folder(&from), "what is gone already is gone");
}

#[test]
fn removing_follows_no_link() {
    let folder = tempdir().unwrap();
    let from = mixed_folder(folder.path());
    let [link, holder] = ["link", "holder"].map(|name| folder.path().join(name));
    make_link(&from, &link);
    assert!(remove_folder(&link));
    assert!(link.is_symlink());
    fs::create_dir(&holder).unwrap();
    make_link(&from, &holder.join("link"));
    let before = describe(&from);
    assert!(remove_folder(&holder));
    assert_eq!(describe(&from), before);
}

#[test]
fn removing_goes_on_while_a_program_still_writes() {
    let folder = tempdir().unwrap();
    let busy = folder.path().join("busy");
    fs::create_dir_all(&busy).unwrap();
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let started = Instant::now();
            let mut number = 0;
            while started.elapsed() < Duration::from_millis(300) {
                number += 1;
                let _ = fs::create_dir_all(&busy);
                let _ = fs::write(busy.join(number.to_string()), "x");
            }
            stop.store(true, Ordering::SeqCst);
        });
        while !stop.load(Ordering::SeqCst) {
            assert!(remove_folder(&busy));
        }
    });
    assert!(remove_folder(&busy));
    assert!(!busy.exists());
}

#[test]
fn a_folder_that_cannot_go_is_reported_after_the_limit() {
    let folder = tempdir().unwrap();
    let held = folder.path().join("closed/held");
    fs::create_dir_all(&held).unwrap();
    set_mode(&folder.path().join("closed"), 0o500);
    let limit = Duration::from_millis(200);
    let started = Instant::now();
    assert!(!remove_within(&held, limit));
    assert!(started.elapsed() >= limit);
    set_mode(&folder.path().join("closed"), 0o700);
    assert!(remove_within(&held, limit));
}

#[test]
fn a_changed_folder_names_what_changed_at_its_top() {
    let folder = tempdir().unwrap();
    let root = mixed_folder(folder.path());
    let before = FolderState::of(&root).unwrap();
    assert!(
        before
            .changed_in(&FolderState::of(&root).unwrap())
            .is_empty()
    );

    // Same size and same time of change, so only the time that nobody can set tells.
    let tool = root.join("bin/tool");
    let time = fs::metadata(&tool).unwrap().modified().unwrap();
    fs::write(&tool, "#!/bin/ls\n").unwrap();
    fs::File::open(&tool).unwrap().set_modified(time).unwrap();
    fs::remove_file(root.join("nowhere")).unwrap();
    fs::remove_file(root.join("far")).unwrap();
    make_link(Path::new("other"), &root.join("far"));
    fs::create_dir_all(root.join("new/deep")).unwrap();
    set_mode(&root.join("empty"), 0o700);
    let after = FolderState::of(&root).unwrap();
    let changed = ["bin", "empty", "far", "new", "nowhere"];
    assert_eq!(before.changed_in(&after), changed);
    assert_eq!(after.changed_in(&before), changed);
}

/// Only Linux needs a pause after a look. The quickest of many looks is free of what else runs here.
#[cfg(target_os = "macos")]
#[test]
fn a_look_at_a_folder_makes_no_pause_on_macos() {
    let folder = tempdir().unwrap();
    let look = |_| {
        let started = Instant::now();
        FolderState::of(folder.path()).unwrap();
        started.elapsed()
    };
    let quickest = (0..50).map(look).min().unwrap();
    assert!(quickest < Duration::from_millis(5), "{quickest:?}");
}

#[test]
fn a_folder_that_cannot_be_read_has_no_state() {
    let folder = tempdir().unwrap();
    let root = mixed_folder(folder.path());
    set_mode(&root.join("empty"), 0o000);
    let error = FolderState::of(&root).unwrap_err();
    assert_eq!(error.path, root.join("empty"));
    set_mode(&root.join("empty"), 0o700);
    assert!(FolderState::of(&root).is_ok());
}

#[test]
fn a_temporary_folder_is_the_first_one_that_takes_a_file() {
    let folder = tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    for name in ["closed", "good", "later"] {
        fs::create_dir(at(name)).unwrap();
    }
    fs::write(at("a file"), "").unwrap();
    set_mode(&at("closed"), 0o500);
    let all = ["gone", "a file", "closed", "good", "later"].map(at);
    assert_eq!(
        first_that_takes_a_file(all.clone().into_iter()),
        Some(at("good"))
    );
    let bad = all.into_iter().take(3);
    assert_eq!(first_that_takes_a_file(bad), None);
    assert_eq!(names_in(&at("good")), Vec::<String>::new());
}
