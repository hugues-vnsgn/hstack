//! What a stop leaves behind. Each test starts an hStack of its own that stops in the middle of a
//! step, because Git or an install command sleeps there.

use std::fs;
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;

use crate::git::testing::*;
use crate::git::{GitError, Mirror, args};
use crate::os::process::Leftover;
use crate::os::stop;
use crate::os::testing::{
    EndsGroup, Signal, another_hstack, group_runs, number_in, send, soon, write_program,
};
use crate::types::CommitId;

/// The steps, each with the command of Git in which it stops.
const STEPS: [(&str, &str); 9] = [
    ("fetch", "init"),
    ("fetch", "fetch"),
    ("create", "checkout"),
    ("commit", "commit"),
    ("save", "write-tree"),
    ("restore", "read-tree --reset"),
    ("format", "update-index"),
    ("checkout", "checkout"),
    ("deps", "checkout"),
];

const SLEEP: &str = "echo $$ > \"$0.part\"; mv \"$0.part\" \"$0.pid\"; exec sleep 60";

struct Prepared {
    world: World,
    base: CommitId,
    saved: CommitId,
}

/// A world in which each step has something to do.
fn prepare() -> Prepared {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    write(&path, "src/app.ts", "half\n");
    let clone = clone_of(&mirror, &path);
    let saved = clone
        .save_edits(&base, "half", &world.scratch())
        .unwrap()
        .unwrap();
    mirror
        .checkout(&base, &world.root.join("formatted"), None)
        .unwrap();
    write(&world.root, "formatted/src/app.ts", "tidy\n");
    Prepared { world, base, saved }
}

impl Prepared {
    /// Starts an hStack that does a step.
    fn start(&self, step: &str) -> Child {
        another_hstack(module_path!(), "does_a_step")
            .env("HSTACK_TEST_ROOT", &self.world.root)
            .env(
                "HSTACK_TEST_STEP",
                format!("{step} {} {}", self.base, self.saved),
            )
            .spawn()
            .unwrap()
    }

    fn scratch_folders(&self) -> Vec<PathBuf> {
        let record = self.world.home.runs().join("run-1/temporary-folders.json");
        let read = fs::read(record).ok();
        read.map_or(vec![], |text| serde_json::from_slice(&text).unwrap())
    }

    /// Everything that the step could have left: names in the hStack home and beside it.
    fn places(&self) -> Vec<(PathBuf, Vec<String>)> {
        let home = self.world.home.root();
        let of = |place: PathBuf| {
            let names = if place.is_dir() {
                names_in(&place)
            } else {
                vec![]
            };
            (place, names)
        };
        let deps = self.world.repo.setup.deps_cache_dir.clone();
        [
            home.join("mirrors"),
            home.join("work"),
            home.join("runs/run-1"),
            deps,
        ]
        .into_iter()
        .chain([self.world.root.join("checked")])
        .map(of)
        .collect()
    }
}

/// Does the step that another test names, until that test stops it.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn does_a_step() {
    let Ok(root) = std::env::var("HSTACK_TEST_ROOT") else {
        return;
    };
    let world = World::at(root.into());
    let step = std::env::var("HSTACK_TEST_STEP").unwrap();
    let mut step = step.split(' ');
    let name = step.next().unwrap();
    let [base, saved] = [(); 2].map(|()| step.next().unwrap().parse::<CommitId>().unwrap());
    stop::listen().unwrap();
    let mirror = Mirror::at(&world.home, &world.repo);
    let path = world.clone_path();
    let clone = clone_of(&mirror, &path);
    let scratch = world.scratch();
    let done = match name {
        "fetch" => world.try_fetch("main").map(drop),
        "create" => clone.create(&base),
        "commit" => clone.commit(&base, "feat: x").map(drop),
        "save" => clone.save_edits(&base, "half", &scratch).map(drop),
        "restore" => clone.restore_edits(&base, &saved, &scratch),
        "format" => {
            let allowed = paths(&["src/app.ts"]);
            let checkout = world.root.join("formatted");
            mirror
                .commit_formatted(&checkout, &base, &allowed, "style", &scratch)
                .map(drop)
        }
        "checkout" => mirror.checkout(&base, &world.root.join("checked"), None),
        "deps" => {
            let limit = Duration::from_secs(60);
            mirror
                .deps_cache(&base, &world.repo.setup, limit, &scratch)
                .map(drop)
        }
        other => panic!("{other} is no step"),
    };
    let stopped = done.unwrap_err();
    assert!(matches!(stopped, GitError::Stopped(_)), "{stopped}");
}

#[test]
fn a_stop_signal_leaves_nothing_behind() {
    for (step, command) in STEPS {
        let prepared = prepare();
        let world = &prepared.world;
        if step == "fetch" {
            fs::remove_dir_all(world.home.root().join("mirrors")).unwrap();
        }
        if step == "create" {
            fs::remove_dir_all(world.clone_path()).unwrap();
        }
        let before = prepared.places();
        world.fake_git(&format!("case \" $* \" in *' {command} '*) {SLEEP};; esac"));
        let mut hstack = prepared.start(step);
        let sleeper = EndsGroup(number_in(&world.toolchain().join("git.pid")));
        let folders = prepared.scratch_folders();
        assert!(folders.iter().all(|folder| folder.is_dir()));
        let has_scratch = ["save", "restore", "format", "deps"].contains(&step);
        assert_eq!(!folders.is_empty(), has_scratch, "{step}");

        send(Signal::TERM, &hstack);
        assert!(
            hstack.wait().unwrap().success(),
            "{step} did not say that it was stopped"
        );
        assert!(!group_runs(sleeper.0), "{step}: Git still runs");
        assert!(
            folders.iter().all(|folder| !folder.exists()),
            "{step}: {folders:?}"
        );
        assert_eq!(prepared.places(), before, "{step}");
        // The same step works for the next hStack.
        world.fake_git("");
        let (mirror, base) = world.fetch();
        let path = world.clone_path();
        clone_of(&mirror, &path).reset(&base).unwrap();
    }
}

#[test]
fn a_step_leaves_nothing_in_the_temporary_folder() {
    let Prepared { world, base, saved } = prepare();
    let mirror = Mirror::at(&world.home, &world.repo);
    let path = world.clone_path();
    let clone = clone_of(&mirror, &path);
    let scratch = world.scratch();
    // The first one keeps the folder of the run, so that a name left in it shows.
    let kept = scratch.temp_folder("kept-").unwrap();
    let is_clean = || names_in(kept.path().parent().unwrap()).len() == 1;
    let checkout = world.root.join("formatted");
    let allowed = paths(&["src/app.ts"]);
    let save = || clone.save_edits(&base, "half", &scratch);
    let tidy = || mirror.commit_formatted(&checkout, &base, &allowed, "style", &scratch);
    for command in [
        "read-tree",
        "write-tree",
        "diff",
        "ls-files",
        "update-index",
    ] {
        world.fake_git(&format!("case \" $* \" in *' {command} '*) exit 3;; esac"));
        save().unwrap_err();
        tidy().unwrap_err();
        assert!(is_clean(), "{command}");
    }
    world.fake_git("case \" $* \" in *' read-tree --reset '*) exit 3;; esac");
    clone.restore_edits(&base, &saved, &scratch).unwrap_err();
    assert!(is_clean());
    world.fake_git("");
    clone.restore_edits(&base, &saved, &scratch).unwrap();
    assert!(is_clean());
    save().unwrap().unwrap();
    assert!(is_clean());
    tidy().unwrap().commit.unwrap();
    assert!(is_clean());
}

#[test]
fn git_has_a_time_limit() {
    let world = World::new();
    world.fake_git(SLEEP);
    let git = crate::git::Git::new(&world.toolchain());
    let call = git.call().limit(Duration::from_secs(1));
    let late = call.run(args!["version"]).err().unwrap();
    assert_eq!(late.to_string(), "git version timed out after 1s");
    let sleeper = EndsGroup(number_in(&world.toolchain().join("git.pid")));
    assert!(!group_runs(sleeper.0));
}

#[test]
fn a_killed_install_leaves_no_ready_entry_and_the_next_one_cleans_up() {
    let prepared = prepare();
    let world = &prepared.world;
    let fill = "mkdir -p node_modules stack/node_modules; echo x > node_modules/x";
    let npm = world.toolchain().join("npm");
    write_program(&npm, &shell(&format!("{fill}\n{SLEEP}\n")));
    let mut hstack = prepared.start("deps");
    let sleeper = EndsGroup(number_in(&world.toolchain().join("npm.pid")));
    let command = world.home.runs().join("run-1/command.child");
    assert!(soon(|| command.exists()));
    hstack.kill().unwrap();
    hstack.wait().unwrap();
    let root = &world.repo.setup.deps_cache_dir;
    let left = names_in(root);
    assert!(
        left.iter().any(|name| name.starts_with(".work-")),
        "{left:?}"
    );
    assert!(!files_in(root).keys().any(|path| path.ends_with(".ready")));

    write_program(&npm, &shell(&format!("{fill}\n")));
    let scratch = world.scratch();
    assert!(matches!(scratch.clear_earlier(), Leftover::Stopped));
    assert!(!group_runs(sleeper.0));
    assert_eq!(names_in(root), ["_npm-cache"]);
    let mirror = Mirror::at(&world.home, &world.repo);
    let limit = Duration::from_secs(60);
    let cache = mirror.deps_cache(&prepared.base, &world.repo.setup, limit, &scratch);
    let cache = cache.unwrap().unwrap();
    assert_eq!(
        names_in(cache.folder()),
        [".ready", "node_modules", "stack"]
    );
}
