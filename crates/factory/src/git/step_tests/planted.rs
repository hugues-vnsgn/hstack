//! What a worker or a formatter leaves in a checkout to be run by Git later, outside the cage. For
//! each of these, plain Git runs it first, to show that the trap works.

use std::fs;
use std::path::Path;

use crate::git::testing::*;
use crate::git::{Git, Mirror};
use crate::os::testing::{make_link, write_program};
use crate::types::CommitId;

/// Something that makes Git run a program.
struct Trap {
    name: &'static str,
    /// Sets it in a checkout. The text is the path of the program.
    set: fn(&Path, &str),
    /// Commands of plain Git that run it.
    sprung_by: &'static [&'static [&'static str]],
    /// Whether hStack may even read the `.git` with it, as [`crate::git::WorkerClone::commit`]
    /// does. The cage keeps a builder from it, but not a formatter from its own checkout.
    is_harmless_in_git: bool,
}

const ADD: &[&[&str]] = &[&["add", "-A"]];

const TRAPS: &[Trap] = &[
    Trap {
        name: "hook",
        set: |checkout, program| {
            let script = fs::read_to_string(program).unwrap();
            plant_hooks(&checkout.join(".git"), &script);
        },
        sprung_by: ADD,
        is_harmless_in_git: true,
    },
    Trap {
        name: "folder with hooks",
        set: |checkout, program| {
            let script = fs::read_to_string(program).unwrap();
            plant_hooks(&checkout.join(".git/other"), &script);
            append(
                checkout,
                ".git/config",
                "[core]\n\thooksPath = .git/other/hooks\n",
            );
        },
        sprung_by: ADD,
        is_harmless_in_git: true,
    },
    Trap {
        name: "file system monitor",
        set: |checkout, program| {
            append(
                checkout,
                ".git/config",
                &format!("[core]\n\tfsmonitor = {program}\n"),
            );
        },
        sprung_by: &[&["status"]],
        is_harmless_in_git: true,
    },
    Trap {
        name: "alias",
        set: |checkout, program| {
            let names = [
                "planted",
                "add",
                "checkout",
                "commit",
                "diff",
                "ls-files",
                "read-tree",
                "reset",
                "status",
                "update-index",
                "write-tree",
            ];
            let aliases = names
                .map(|name| format!("\t{name} = !{program}\n"))
                .concat();
            append(checkout, ".git/config", &format!("[alias]\n{aliases}"));
        },
        sprung_by: &[&["planted"]],
        is_harmless_in_git: true,
    },
    Trap {
        name: "signature",
        set: |checkout, program| {
            let config = format!("[commit]\n\tgpgsign = true\n[gpg]\n\tprogram = {program}\n");
            append(checkout, ".git/config", &config);
        },
        sprung_by: &[&["commit", "--allow-empty", "-m", "x"]],
        is_harmless_in_git: true,
    },
    Trap {
        name: "filter",
        set: |checkout, program| {
            let config = format!("[filter \"x\"]\n\tclean = {program}\n\tsmudge = {program}\n");
            append(checkout, ".git/config", &config);
            write(checkout, ".gitattributes", "* filter=x\n");
        },
        sprung_by: ADD,
        is_harmless_in_git: false,
    },
    Trap {
        name: "filter for a checkout",
        set: |checkout, program| {
            let config = format!("[filter \"x\"]\n\tsmudge = {program}\n");
            append(checkout, ".git/config", &config);
            write(checkout, ".git/info/attributes", "* filter=x\n");
        },
        sprung_by: &[&["checkout", "--", "src/app.ts"]],
        is_harmless_in_git: false,
    },
    Trap {
        name: "filter process",
        set: |checkout, program| {
            append(
                checkout,
                ".git/config",
                &format!("[filter \"x\"]\n\tprocess = {program}\n"),
            );
            write(checkout, ".gitattributes", "* filter=x\n");
        },
        sprung_by: ADD,
        is_harmless_in_git: false,
    },
    Trap {
        name: "filter in an included file",
        set: |checkout, program| {
            write(
                checkout,
                "more.config",
                format!("[filter \"x\"]\n\tclean = {program}\n"),
            );
            append(
                checkout,
                ".git/config",
                "[include]\n\tpath = ../more.config\n",
            );
            write(checkout, ".gitattributes", "* filter=x\n");
        },
        sprung_by: ADD,
        is_harmless_in_git: false,
    },
    Trap {
        name: "diff program",
        set: |checkout, program| {
            append(
                checkout,
                ".git/config",
                &format!("[diff]\n\texternal = {program}\n"),
            );
        },
        sprung_by: &[&["diff"]],
        is_harmless_in_git: true,
    },
    Trap {
        name: "diff driver",
        set: |checkout, program| {
            append(
                checkout,
                ".git/config",
                &format!("[diff \"x\"]\n\tcommand = {program}\n"),
            );
            write(checkout, ".gitattributes", "* diff=x\n");
        },
        sprung_by: &[&["diff"]],
        is_harmless_in_git: true,
    },
    Trap {
        name: "text of a diff driver",
        set: |checkout, program| {
            append(
                checkout,
                ".git/config",
                &format!("[diff \"x\"]\n\ttextconv = {program}\n"),
            );
            write(checkout, ".gitattributes", "* diff=x\n");
        },
        sprung_by: &[&["diff"]],
        is_harmless_in_git: false,
    },
    Trap {
        name: "file that leads to another repository",
        set: |checkout, program| {
            lead_elsewhere(checkout, program);
            write(checkout, ".git", "gitdir: elsewhere\n");
        },
        sprung_by: &[&["status"]],
        is_harmless_in_git: false,
    },
    Trap {
        name: "link that leads to another repository",
        set: |checkout, program| {
            lead_elsewhere(checkout, program);
            make_link(Path::new("elsewhere"), &checkout.join(".git"));
        },
        sprung_by: &[&["status"]],
        is_harmless_in_git: false,
    },
];

fn lead_elsewhere(checkout: &Path, program: &str) {
    fs::rename(checkout.join(".git"), checkout.join("elsewhere")).unwrap();
    append(
        checkout,
        "elsewhere/config",
        &format!("[core]\n\tfsmonitor = {program}\n"),
    );
}

/// A program that notes in a file that it ran.
fn program(world: &World) -> (String, std::path::PathBuf) {
    let (path, ran) = (world.root.join("planted-program"), world.root.join("ran"));
    write_program(
        &path,
        &shell(&format!("echo \"$0 $*\" >> '{}'\ncat\n", text(&ran))),
    );
    (text(&path).to_owned(), ran)
}

/// A checkout with the trap in it and an edit. Git asks a filter only about a file that looks
/// changed at first sight, so the edit keeps the length.
fn set_trap(trap: &Trap, checkout: &Path, program: &str) {
    (trap.set)(checkout, program);
    write(checkout, "src/app.ts", "export const a = 2;\n");
}

#[test]
fn nothing_that_a_worker_planted_runs() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    let path = world.clone_path();
    let clone = clone_of(&mirror, &path);
    let scratch = world.scratch();
    let (program, ran) = program(&world);
    for trap in TRAPS {
        let name = trap.name;
        clone.reset(&base).unwrap();
        set_trap(trap, &path, &program);
        for command in trap.sprung_by {
            plain_git(&path, command);
        }
        assert!(ran.exists(), "{name}: the trap does not work");
        fs::remove_file(&ran).unwrap();

        clone.reset(&base).unwrap();
        set_trap(trap, &path, &program);
        let saved = clone.save_edits(&base, "half", &scratch).unwrap().unwrap();
        assert!(!ran.exists(), "{name}: ran while the edits were saved");
        clone.restore_edits(&base, &saved, &scratch).unwrap();
        assert!(!ran.exists(), "{name}: ran while the edits came back");
        assert_eq!(
            fs::read(path.join("src/app.ts")).unwrap(),
            b"export const a = 2;\n"
        );

        clone.reset(&base).unwrap();
        set_trap(trap, &path, &program);
        if trap.is_harmless_in_git {
            mirror.set_branch(BRANCH, None).unwrap();
            clone.commit(&base, "feat: a").unwrap().unwrap();
            assert!(!ran.exists(), "{name}: ran during the commit");
        }
    }
    // A checkout whose `.git` leads elsewhere is not even asked.
    clone.reset(&base).unwrap();
    lead_elsewhere(&path, &program);
    write(&path, ".git", "gitdir: elsewhere\n");
    let refused = clone.commit(&base, "feat: a").unwrap_err();
    assert!(
        refused.to_string().contains("must be a real directory"),
        "{refused}"
    );
    assert!(!ran.exists());
}

#[test]
fn nothing_that_a_formatter_planted_runs() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    let scratch = world.scratch();
    let (program, ran) = program(&world);
    for (number, trap) in TRAPS.iter().enumerate() {
        let checkout = world.root.join(format!("checkout-{number}"));
        mirror.checkout(&base, &checkout, None).unwrap();
        set_trap(trap, &checkout, &program);
        let allowed = paths(&["src/app.ts"]);
        let tidy = mirror
            .commit_formatted(&checkout, &base, &allowed, "style", &scratch)
            .unwrap();
        assert!(!ran.exists(), "{}", trap.name);
        assert_eq!(tidy.files, allowed);
        let shown = git(
            mirror.path(),
            &["show", &format!("{}:src/app.ts", tidy.commit.unwrap())],
        );
        assert_eq!(shown, "export const a = 2;");
        for command in trap.sprung_by {
            plain_git(&checkout, command);
        }
        assert!(ran.exists(), "{}: the trap does not work", trap.name);
        fs::remove_file(&ran).unwrap();
    }
}

#[test]
fn no_hook_and_no_config_beside_a_mirror_runs() {
    let world = World::new();
    let (program, ran) = program(&world);
    let script = fs::read_to_string(&program).unwrap();
    plant_hooks(&world.owner().join(".git"), &script);
    let (mirror, _) = world.fetch();
    plant_hooks(mirror.path(), &script);
    git(
        mirror.path(),
        &[
            "config",
            "core.hooksPath",
            text(&mirror.path().join("hooks")),
        ],
    );
    let newer = world.push_upstream("VERSION", "v2\n");
    let (mirror, base) = world.fetch();
    assert_eq!(base, newer);

    let path = world.clone_path();
    let clone = clone_of(&mirror, &path);
    clone.create(&base).unwrap();
    write(&path, "src/app.ts", "export const a = 2;\n");
    let head = clone.commit(&base, "feat: a").unwrap().unwrap();
    mirror
        .checkout(&head, &world.root.join("checkout"), None)
        .unwrap();
    mirror.push(&head, BRANCH, &world.remote()).unwrap();
    mirror.set_branch(BRANCH, None).unwrap();
    assert!(!ran.exists());
    plain_git(
        mirror.path(),
        &["update-ref", "refs/heads/x", head.as_str()],
    );
    assert!(ran.exists());
}

/// A submodule whose folder holds a repository with a filter, and the edit that springs it.
fn plant_in_submodule(world: &World, checkout: &Path, program: &str) {
    git(
        &world.root,
        &["clone", "-q", "library", text(&checkout.join("lib"))],
    );
    let config = format!("[filter \"x\"]\n\tclean = {program}\n[core]\n\tfsmonitor = {program}\n");
    append(checkout, "lib/.git/config", &config);
    write(checkout, "lib/.git/info/attributes", "* filter=x\n");
    write(checkout, "lib/lib.txt", "bil\n");
    write(checkout, "src/app.ts", "export const a = 2;\n");
}

fn start_with_submodule(world: &World) -> (Mirror, CommitId) {
    git(&world.root, &["init", "-q", "library"]);
    write(&world.root, "library/lib.txt", "lib\n");
    let pinned = commit_all(&world.root.join("library"), "library");
    let entry = format!("160000,{pinned},lib");
    git(
        &world.upstream(),
        &["update-index", "--add", "--cacheinfo", &entry],
    );
    git(&world.upstream(), &["commit", "-q", "-m", "a submodule"]);
    world.publish_upstream();
    world.fetch()
}

#[test]
fn a_repository_in_a_submodule_does_not_run() {
    let world = World::new();
    let (mirror, base) = start_with_submodule(&world);
    let (program, ran) = program(&world);
    let scratch = world.scratch();
    let path = world.clone_path();
    clone_of(&mirror, &path).create(&base).unwrap();
    plant_in_submodule(&world, &path, &program);
    clone_of(&mirror, &path)
        .save_edits(&base, "half", &scratch)
        .unwrap()
        .unwrap();
    assert!(!ran.exists());

    let checkout = world.root.join("checkout");
    mirror.checkout(&base, &checkout, None).unwrap();
    plant_in_submodule(&world, &checkout, &program);
    let allowed = paths(&["src/app.ts", "lib"]);
    let tidy = mirror
        .commit_formatted(&checkout, &base, &allowed, "style", &scratch)
        .unwrap();
    assert_eq!(tidy.files, paths(&["src/app.ts"]));
    assert!(!ran.exists());

    plain_git(&path, &["status"]);
    assert!(ran.exists());
}

#[test]
fn a_patch_and_the_attributes_of_a_commit_run_nothing() {
    let world = World::new();
    let (program, ran) = program(&world);
    // The commit names a filter, and only the owner's checkout has a program for it.
    let attributes = "* filter=x diff=x merge=x\n";
    world.push_upstream(".gitattributes", attributes);
    append(
        &world.owner(),
        ".git/config",
        &format!("[filter \"x\"]\n\tsmudge = {program}\n"),
    );
    let (mirror, base) = world.fetch();
    let checkout = world.root.join("checkout");
    mirror.checkout(&base, &checkout, None).unwrap();
    let patch = "--- a/VERSION\n+++ b/VERSION\n@@ -1 +1 @@\n-v1\n+v2\n";
    write(&world.root, "good.patch", patch);
    let hub = Git::new(&world.toolchain());
    assert!(
        hub.apply_patch(&checkout, &world.root.join("good.patch"))
            .unwrap()
    );
    assert_eq!(
        git(&checkout, &["diff", "--cached", "--name-only"]),
        "VERSION"
    );
    assert!(!ran.exists());
    plain_git(&world.owner(), &["pull", "-q"]);
    fs::remove_file(world.owner().join("VERSION")).unwrap();
    plain_git(&world.owner(), &["checkout", "--", "VERSION"]);
    assert!(ran.exists());
}
