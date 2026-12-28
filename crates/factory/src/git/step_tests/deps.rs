use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::git::deps::{READY, node_modules_of};
use crate::git::testing::*;
use crate::git::{DepsCache, Git, GitError, Mirror, copy_cache_dirs};
use crate::os::testing::{Recorded, ask_python, make_link, write_program};
use crate::types::{Argv, CommitId, EnvTemplates, SetupConfig};

const LIMIT: Duration = Duration::from_secs(60);

/// Puts an `npm` in the toolchain that fills a `node_modules` and notes each call.
fn fake_npm(world: &World) {
    let script = format!(
        "set -eu\nlog='{}'\nif [ -e \"$log.fail\" ]; then echo 'npm boom' >&2; exit 3; fi\n\
         folder=.\nif [ \"${{2-}}\" = --prefix ]; then folder=$3; fi\n\
         echo \"$folder\" >> \"$log\"\nenv > \"$log.env\"\n\
         if [ -e \"$log.winner\" ]; then\n  winner=$(cat \"$log.winner\"); rm \"$log.winner\"\n  \
         mkdir -p \"$winner/node_modules\" \"$winner/stack/node_modules\"\n  \
         echo '{{}}' > \"$winner/.ready\"\nfi\n\
         modules=$folder/node_modules\nmkdir -p $modules/tool $modules/.bin\n\
         cp VERSION $modules/tool/version\nln -s ../tool/version $modules/.bin/tool\n",
        text(&world.root.join("npm"))
    );
    write_program(&world.toolchain().join("npm"), &shell(&script));
}

/// The folders for which `npm` ran, in their order.
fn installs(world: &World) -> Vec<String> {
    let log = fs::read_to_string(world.root.join("npm")).unwrap_or_default();
    log.lines().map(str::to_owned).collect()
}

fn try_install(
    world: &World,
    mirror: &Mirror,
    base: &CommitId,
    setup: &SetupConfig,
) -> Result<Option<DepsCache>, GitError> {
    mirror.deps_cache(base, setup, LIMIT, &world.scratch())
}

fn install(world: &World, mirror: &Mirror, base: &CommitId) -> DepsCache {
    try_install(world, mirror, base, &world.repo.setup)
        .unwrap()
        .unwrap()
}

/// What a failed install must leave: no entry, ready or not, and no work folder.
fn assert_no_entry(world: &World) {
    assert_eq!(names_in(&world.repo.setup.deps_cache_dir), ["_npm-cache"]);
    assert!(
        !world
            .home
            .runs()
            .join("run-1/temporary-folders.json")
            .exists()
    );
}

#[test]
fn an_install_runs_once_for_the_same_lockfiles() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    let cache = install(&world, &mirror, &base);
    let root = &world.repo.setup.deps_cache_dir;
    assert_eq!(cache.folder().parent(), Some(root.as_path()));
    assert_eq!(installs(&world), [".", "stack"]);
    let expected: Vec<(PathBuf, (&str, Vec<u8>))> = [
        (
            ".ready",
            "file",
            format!(
                "{{\"key\": \"{}\", \"base_sha\": \"{base}\"}}\n",
                cache.folder().file_name().unwrap().to_str().unwrap()
            ),
        ),
        (
            "node_modules/.bin/tool",
            "link",
            "../tool/version".to_owned(),
        ),
        ("node_modules/tool/version", "file", "v1\n".to_owned()),
        (
            "stack/node_modules/.bin/tool",
            "link",
            "../tool/version".to_owned(),
        ),
        ("stack/node_modules/tool/version", "file", "v1\n".to_owned()),
    ]
    .map(|(path, kind, content)| (path.into(), (kind, content.into())))
    .into();
    assert_eq!(
        files_in(cache.folder()).into_iter().collect::<Vec<_>>(),
        expected
    );
    let key = cache.folder().file_name().unwrap().to_str().unwrap();
    let mut names = [".promote.lock", key, "_npm-cache"];
    names.sort_unstable();
    assert_eq!(names_in(root), names);

    assert_eq!(install(&world, &mirror, &base), cache);
    world.push_upstream("VERSION", "v2\n");
    let (_, code_only) = world.fetch();
    assert_eq!(install(&world, &mirror, &code_only), cache);
    assert_eq!(installs(&world).len(), 2);
    world.push_upstream("stack/package-lock.json", "{\"lockfileVersion\": 4}\n");
    let (_, bumped) = world.fetch();
    assert_ne!(install(&world, &mirror, &bumped), cache);
    assert_eq!(installs(&world).len(), 4);
}

#[test]
fn an_install_gets_an_empty_home_and_nothing_of_hstack() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    let mut setup = world.repo.setup.clone();
    setup.env = EnvTemplates(vec![
        ("TOOL".to_owned(), "a={home}/.tool b={tmp}".to_owned()),
        ("CI".to_owned(), "0".to_owned()),
        ("HOME".to_owned(), "/elsewhere".to_owned()),
    ]);
    try_install(&world, &mirror, &base, &setup)
        .unwrap()
        .unwrap();
    let noted = fs::read_to_string(world.root.join("npm.env")).unwrap();
    let env: BTreeMap<&str, &str> = noted
        .lines()
        .filter_map(|line| line.split_once('='))
        .collect();
    let home = Path::new(env["HOME"]);
    let work = home.parent().unwrap();
    assert!(!work.exists());
    assert_eq!(work.parent(), Some(setup.deps_cache_dir.as_path()));
    let npm_cache = setup.deps_cache_dir.join("_npm-cache");
    let tool = format!("a={0}/home/.tool b={0}/tmp", text(work));
    let tmp = work.join("tmp");
    let system = crate::os::process::search_path(
        &[&world.toolchain()],
        crate::os::process::SystemTools::Base,
    );
    let mut expected = BTreeMap::from([
        ("CI", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("HOME", env["HOME"]),
        ("LANG", "en_US.UTF-8"),
        ("LC_ALL", "en_US.UTF-8"),
        ("NO_COLOR", "1"),
        ("TMPDIR", text(&tmp)),
        ("TOOL", tool.as_str()),
        ("npm_config_audit", "false"),
        ("npm_config_cache", text(&npm_cache)),
        ("npm_config_fund", "false"),
        ("npm_config_update_notifier", "false"),
    ]);
    let system = system.unwrap().into_string().unwrap();
    expected.insert("PATH", &system);
    // The shell adds these itself.
    for name in ["PWD", "SHLVL", "_"] {
        expected.extend(env.get(name).map(|value| (name, *value)));
    }
    assert_eq!(env, expected);
}

#[test]
fn an_entry_that_is_not_ready_is_made_again() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    let cache = install(&world, &mirror, &base);
    fs::remove_file(cache.folder().join(READY)).unwrap();
    write(cache.folder(), "node_modules/half/index.js", "half\n");
    assert_eq!(install(&world, &mirror, &base), cache);
    assert!(!cache.folder().join("node_modules/half").exists());
    assert_eq!(installs(&world).len(), 4);
    // Nor does a link count, wherever it leads.
    let elsewhere = world.root.join("elsewhere");
    fs::rename(cache.folder(), &elsewhere).unwrap();
    make_link(&elsewhere, cache.folder());
    assert_eq!(install(&world, &mirror, &base), cache);
    assert!(!cache.folder().is_symlink() && elsewhere.join(READY).exists());
}

#[test]
fn a_failed_install_leaves_no_entry() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    write(&world.root, "npm.fail", "");
    let failed = try_install(&world, &mirror, &base, &world.repo.setup).unwrap_err();
    assert_eq!(
        failed.to_string(),
        format!("setup command 'npm ci' exit 3 on {base}: npm boom")
    );
    assert_no_entry(&world);
    fs::remove_file(world.root.join("npm.fail")).unwrap();

    let sh =
        |script: &str| Argv::try_from(["sh", "-c", script].map(str::to_owned).to_vec()).unwrap();
    let secret = ["ghp_", "Npm0123456789abcdefABCDEF0123456789"].concat();
    let mut setup = world.repo.setup.clone();
    for (script, dirs, message) in [
        (format!("echo {secret}; exit 1"), &[][..], "[REDACTED]"),
        (
            "true".to_owned(),
            &[],
            "install_commands produced no node_modules",
        ),
        (
            "mkdir node_modules stack/node_modules".to_owned(),
            &[".missing"],
            "install_commands produced no $HOME/.missing",
        ),
        (
            "mkdir node_modules x; ln -s ../x stack/node_modules".to_owned(),
            &[],
            "is not a directory",
        ),
        (
            "mkdir node_modules stack/node_modules; ln -s . \"$HOME/.link\"".to_owned(),
            &[".link"],
            "produced no $HOME/.link",
        ),
    ] {
        setup.install_commands = vec![sh(&script)];
        setup.cache_dirs = dirs.iter().map(|name| (*name).to_owned()).collect();
        let failed = try_install(&world, &mirror, &base, &setup)
            .unwrap_err()
            .to_string();
        assert!(failed.contains(message), "{failed}");
        assert!(!failed.contains(&secret), "{failed}");
        assert_no_entry(&world);
    }
    setup.install_commands = vec![sh("echo here; sleep 60 & sleep 60")];
    let slow = mirror.deps_cache(&base, &setup, Duration::from_millis(300), &world.scratch());
    let slow = slow.unwrap_err().to_string();
    assert!(
        slow.contains(&format!(" timed out on {base}: here")),
        "{slow}"
    );
    assert_no_entry(&world);
    setup.install_commands = vec![Argv::try_from(vec!["no-such-tool".to_owned()]).unwrap()];
    let missing = try_install(&world, &mirror, &base, &setup).unwrap_err();
    assert!(matches!(missing, GitError::File(_)), "{missing}");
    assert_no_entry(&world);
}

#[test]
fn an_install_needs_its_lockfiles() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    let mut setup = world.repo.setup.clone();
    setup.lockfiles = vec!["nested/it's.json".to_owned()];
    let refused = try_install(&world, &mirror, &base, &setup).unwrap_err();
    let expected = format!("lockfile \"nested/it's.json\" is missing at {base}");
    assert_eq!(refused.to_string(), expected);
    setup.lockfiles.clear();
    let refused = try_install(&world, &mirror, &base, &setup).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("requires at least one lockfile")
    );
    setup.install_commands.clear();
    assert_eq!(try_install(&world, &mirror, &base, &setup).unwrap(), None);
    assert_eq!(installs(&world), [""; 0]);
    assert!(!setup.deps_cache_dir.exists());
}

#[test]
fn the_first_of_two_entries_stays() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    let cache = install(&world, &mirror, &base);
    fs::remove_dir_all(cache.folder()).unwrap();
    // Another run finishes the same entry while the install runs.
    write(&world.root, "npm.winner", text(cache.folder()));
    assert_eq!(install(&world, &mirror, &base), cache);
    assert_eq!(files_in(cache.folder()).len(), 1);
    assert_eq!(names_in(cache.folder().parent().unwrap()).len(), 3);
}

// The key.

/// Asks 0.3.1 with the same mirror. `$key` stands for its key function with this setup.
fn ask_0_3_1(world: &World, base: &CommitId, setup: &SetupConfig, ask: &str) -> Value {
    let script = format!(
        "import json, sys; from pathlib import Path; from factory.clone import *
from factory.scratch import run_scratch
from factory.types import SetupConfig
home, base, cache, tools, locks, commands, dirs, env = json.loads(sys.argv[1])
home, tools = Path(home), Path(tools)
pairs = lambda items: tuple(tuple(item) for item in items)
setup = SetupConfig(Path(cache), tuple(locks), pairs(commands), tuple(dirs), pairs(env))
mirror = home / 'mirrors/demo-repo.git'
key = lambda: lockfile_cache_key(mirror, base, setup.lockfiles, install_commands=setup.install_commands,
    cache_dirs=setup.cache_dirs, env=setup.env, toolchain_path=tools)
with run_scratch(home, 'run-2'):
    print(json.dumps({ask}, default=str))"
    );
    let commands: Vec<_> = setup.install_commands.iter().map(Argv::words).collect();
    let given = json!([
        world.home.root(),
        base,
        setup.deps_cache_dir,
        world.repo.toolchain_path,
        setup.lockfiles,
        commands,
        setup.cache_dirs,
        setup.env.0
    ]);
    ask_python(&script, &given)
}

#[test]
fn the_key_is_that_of_0_3_1() {
    let mut world = World::new();
    write(
        &world.upstream(),
        "odd/\u{e9} \u{1f600}.lock",
        b"\0\xff\r\n",
    );
    write(&world.upstream(), "empty.lock", "");
    world.push_upstream("build.gradle.kts", "plugins {}\n");
    let (_, base) = world.fetch();
    let commands = |list: &[&[&str]]| -> Vec<Argv> {
        let words = |words: &&[&str]| {
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };
        list.iter()
            .map(|command| words(command).try_into().unwrap())
            .collect()
    };
    let texts = |list: &[&str]| {
        list.iter()
            .map(|text| (*text).to_owned())
            .collect::<Vec<_>>()
    };
    let plain = world.repo.setup.clone();
    let mut setups = vec![plain.clone()];
    let mut vary = |change: &dyn Fn(&mut SetupConfig)| {
        let mut setup = plain.clone();
        change(&mut setup);
        setups.push(setup);
    };
    vary(&|setup| setup.lockfiles.reverse());
    vary(&|setup| setup.lockfiles.truncate(1));
    vary(&|setup| setup.lockfiles = texts(&["odd/\u{e9} \u{1f600}.lock", "empty.lock", "VERSION"]));
    vary(&|setup| setup.lockfiles = texts(&["build.gradle.kts"]));
    vary(&|setup| setup.install_commands.reverse());
    vary(&|setup| {
        setup.install_commands = commands(&[
            &["sh", "-c", "a \"b\" \\ \u{e9}\u{1f600}\u{7f}\n\t/"],
            &[""],
        ]);
    });
    vary(&|setup| setup.cache_dirs = texts(&[".gradle", ".m\u{e9}"]));
    vary(&|setup| setup.env.0 = vec![("A".to_owned(), "{home}\u{2028}".to_owned())]);
    vary(&|setup| {
        setup.cache_dirs = texts(&[".gradle"]);
        setup.env.0 = vec![
            ("B".to_owned(), String::new()),
            ("A".to_owned(), "x".to_owned()),
        ];
    });
    // The key holds the path of the toolchain, so this one is the same on each computer.
    world.repo.toolchain_path = system_program("git").parent().unwrap().to_owned();
    let of_system = Mirror::at(&world.home, &world.repo);
    let recorded = Recorded::of("deps/keys");
    let mut keys = Vec::new();
    for setup in &setups {
        let key = of_system.deps_key(&base, setup).unwrap();
        let ask = || ask_0_3_1(&world, &base, setup, "key()");
        recorded.check(&format!("{setup:?}"), &json!(key), ask);
        keys.push(key);
    }
    // The order of the lockfiles does not count, and all else does.
    assert_eq!(keys[0], keys[1]);
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), setups.len() - 1);

    // The toolchain counts by what a link leads to.
    make_link(&world.toolchain(), &world.root.join("tools-link"));
    fs::create_dir(world.root.join("tools-27")).unwrap();
    let mut key_with = |tools: &str| {
        world.repo.toolchain_path = world.root.join(tools);
        let mirror = Mirror::at(&world.home, &world.repo);
        mirror.deps_key(&base, &plain).unwrap()
    };
    let known = key_with("toolchain");
    assert_eq!(key_with("tools-link"), known);
    assert_ne!(key_with("tools-27"), known);
}

#[test]
fn an_entry_holds_what_0_3_1_puts_there() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    let ours = install(&world, &mirror, &base);
    let entry = || {
        let key = ours.folder().file_name().unwrap().to_str().unwrap();
        let files = files_in(ours.folder()).into_iter();
        let files = files.map(|(path, (kind, content))| {
            let content = String::from_utf8(content).unwrap();
            let content = content.replace(key, "$KEY").replace(base.as_str(), "$BASE");
            json!([path, kind, content])
        });
        files.collect()
    };
    let found = entry();
    let ask = || {
        fs::remove_dir_all(ours.folder()).unwrap();
        let get = "ensure_base_deps_cache(mirror, base, setup, tools)";
        let made = ask_0_3_1(&world, &base, &world.repo.setup, get);
        assert_eq!(made, json!(ours.folder()));
        entry()
    };
    Recorded::of("deps/entry").check("the entry", &found, ask);
}

// Checkouts.

#[test]
fn a_checkout_has_one_commit_and_the_dependencies() {
    let world = World::new();
    fake_npm(&world);
    let path = world.clone_path();
    world.push_upstream("CHANGELOG", "history\n");
    let (mirror, base) = world.start(&path);
    write(&path, "VERSION", "head\n");
    let head = clone_of(&mirror, &path)
        .commit(&base, "feat: a")
        .unwrap()
        .unwrap();
    let cache = install(&world, &mirror, &base);
    let lockfiles = &world.repo.setup.lockfiles;
    for (commit, version) in [(&base, "v1\n"), (&head, "head\n")] {
        let checkout = world.root.join("checks").join(commit.as_str());
        mirror
            .checkout(commit, &checkout, Some((&cache, lockfiles)))
            .unwrap();
        assert_eq!(git(&checkout, &["rev-parse", "HEAD"]), commit.as_str());
        assert_eq!(git(&checkout, &["rev-list", "--count", "HEAD"]), "1");
        assert_eq!(git(&checkout, &["remote"]), "");
        assert_eq!(git(&checkout, &["status", "--porcelain", "-uall"]), "");
        let mut files = files_in(&checkout);
        for (path, file) in files_in(cache.folder()) {
            assert!(
                path == Path::new(READY) || files.remove(&path) == Some(file),
                "{path:?}"
            );
        }
        assert_eq!(files[Path::new("VERSION")].1, version.as_bytes());
        assert_eq!(files.len(), git(&checkout, &["ls-files"]).lines().count());
        // What a check writes there stays out of the cache.
        write(&checkout, "node_modules/tool/version", "changed\n");
    }
    assert_eq!(
        fs::read(cache.folder().join("node_modules/tool/version")).unwrap(),
        b"v1\n"
    );
    let plain = world.root.join("plain");
    mirror.checkout(&base, &plain, None).unwrap();
    assert!(!plain.join("node_modules").exists());
}

#[test]
fn a_checkout_that_fails_leaves_no_folder() {
    let world = World::new();
    fake_npm(&world);
    let (mirror, base) = world.fetch();
    let cache = install(&world, &mirror, &base);
    let lockfiles = &world.repo.setup.lockfiles;
    let folder = world.root.join("check");
    let refused = |commit: &CommitId, cache: &DepsCache, message: &str| {
        let refused = mirror.checkout(commit, &folder, Some((cache, lockfiles)));
        let refused = refused.unwrap_err().to_string();
        assert!(refused.contains(message), "{refused}");
        assert!(!folder.exists());
    };
    let of = |name: &str| DepsCache {
        folder: world.root.join(name),
    };
    fs::create_dir_all(world.root.join("unready/node_modules")).unwrap();
    fs::create_dir_all(world.root.join("unready/stack/node_modules")).unwrap();
    refused(&base, &of("unready"), "has no .ready marker");
    write(&world.root, "lacking/.ready", "{}\n");
    fs::create_dir_all(world.root.join("lacking/node_modules")).unwrap();
    refused(&base, &of("lacking"), "has no stack/node_modules");
    refused(
        &"1".repeat(40).parse().unwrap(),
        &cache,
        "failed with exit 128",
    );

    // The commit has something of its own where the copy must go.
    write(&world.upstream(), "stack/node_modules/own.js", "own\n");
    git(
        &world.upstream(),
        &["add", "-f", "stack/node_modules/own.js"],
    );
    world.push_upstream("VERSION", "v2\n");
    refused(
        &world.fetch().1,
        &cache,
        "stack/node_modules already exists in the checkout",
    );
    git(&world.upstream(), &["rm", "-q", "-r", "stack/node_modules"]);
    make_link(&world.root, &world.upstream().join("stack/node_modules"));
    git(&world.upstream(), &["add", "-f", "stack/node_modules"]);
    world.push_upstream("VERSION", "v3\n");
    refused(&world.fetch().1, &cache, "is not a directory");
    assert!(!world.root.join("tool").exists());

    let relative = mirror
        .checkout(&base, Path::new("check"), None)
        .unwrap_err();
    assert!(relative.to_string().contains("absolute"), "{relative}");
    write(&folder, "mine", "x\n");
    let taken = mirror.checkout(&base, &folder, None).unwrap_err();
    assert!(taken.to_string().contains("already exists"), "{taken}");
    assert_eq!(names_in(&folder), ["mine"]);
}

#[test]
fn each_node_lockfile_brings_the_folder_beside_it_once() {
    let folders = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let found = node_modules_of(&names).into_iter();
        found.map(|path| text(&path).to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(
        folders(&[
            "stack/package-lock.json",
            "yarn.lock",
            "stack/npm-shrinkwrap.json",
            "a/b/bun.lockb"
        ]),
        ["stack/node_modules", "node_modules", "a/b/node_modules"]
    );
    for name in ["pnpm-lock.yaml", "bun.lock"] {
        assert_eq!(folders(&[name]), ["node_modules"]);
    }
    assert_eq!(
        folders(&["build.gradle.kts", "Cargo.lock", "x-yarn.lock"]),
        [""; 0]
    );
}

#[test]
fn folders_of_a_home_come_from_the_cache() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    let mut setup = world.repo.setup.clone();
    setup.lockfiles = vec!["VERSION".to_owned()];
    let script = "mkdir -p \"$TOOL/caches\"; cp VERSION \"$TOOL/caches/version\"";
    setup.install_commands = vec![
        ["sh", "-c", script]
            .map(str::to_owned)
            .to_vec()
            .try_into()
            .unwrap(),
    ];
    setup.cache_dirs = vec![".tool".to_owned()];
    setup.env.0 = vec![("TOOL".to_owned(), "{home}/.tool".to_owned())];
    let cache = try_install(&world, &mirror, &base, &setup).unwrap();
    assert_eq!(files_in(cache.as_ref().unwrap().folder()).len(), 2);

    let home = world.root.join("tmp/home");
    copy_cache_dirs(cache.as_ref(), &setup.cache_dirs, &home).unwrap();
    assert_eq!(
        fs::read(home.join(".tool/caches/version")).unwrap(),
        b"v1\n"
    );
    let refused = copy_cache_dirs(cache.as_ref(), &setup.cache_dirs, &home).unwrap_err();
    assert!(refused.to_string().contains("already exists"), "{refused}");
    setup.cache_dirs.push(".other".to_owned());
    let refused = copy_cache_dirs(cache.as_ref(), &setup.cache_dirs, &world.root.join("b"));
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .ends_with(".other is not a directory")
    );

    copy_cache_dirs(None, &[], &home).unwrap();
    fs::remove_file(cache.as_ref().unwrap().folder().join(READY)).unwrap();
    for cache in [None, cache.as_ref()] {
        let refused = copy_cache_dirs(cache, &setup.cache_dirs, &world.root.join("c")).unwrap_err();
        assert!(refused.to_string().contains(".ready marker"), "{refused}");
    }
    assert!(!world.root.join("c").exists());
    assert_eq!(Git::new(&world.toolchain()), *mirror.git());
}
