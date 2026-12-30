use std::fs;
use std::path::Path;

use crate::git::testing::*;
use crate::git::{GitError, names_second_author};
use crate::os::testing::{make_link, set_mode};

#[test]
fn a_clone_is_a_repository_of_its_own() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let clone = clone_of(&mirror, &path);

    assert!(path.join(".git").is_dir() && !path.join(".git").is_symlink());
    assert_eq!(git(&path, &["rev-parse", "--git-common-dir"]), ".git");
    assert_eq!(git(&path, &["remote"]), "");
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), base.as_str());
    let branch = format!("refs/heads/{BRANCH}");
    assert_eq!(git(&path, &["symbolic-ref", "HEAD"]), branch);
    // It holds what the far side has, and nothing of the owner's.
    let mut expected = files_in(&world.upstream());
    assert_eq!(files_in(&path), expected);
    expected.insert(
        "untracked.txt".into(),
        ("file", b"a note of the owner\n".to_vec()),
    );
    expected.insert(".env".into(), ("file", b"A_KEY=private\n".to_vec()));
    assert_eq!(files_in(&world.owner()), expected);
    // No object of it is a file of the mirror too, so a change there stays there.
    assert!(!path.join(".git/objects/info/alternates").exists());

    write(&path, "src/app.ts", "kept\n");
    let refused = clone.create(&base).unwrap_err();
    assert!(refused.to_string().contains("already exists"), "{refused}");
    assert_eq!(fs::read(path.join("src/app.ts")).unwrap(), b"kept\n");
}

#[test]
fn a_clone_that_fails_leaves_no_folder() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    let path = world.clone_path();
    let clone = clone_of(&mirror, &path);
    clone.create(&"1".repeat(40).parse().unwrap()).unwrap_err();
    assert!(!path.exists());
    world.fake_git("case \" $* \" in *' checkout '*) exit 3;; esac");
    let failed = clone.create(&base).unwrap_err();
    assert!(
        matches!(failed, GitError::Failed { code: 3, .. }),
        "{failed}"
    );
    assert!(!path.exists());
    world.fake_git("");
    clone.create(&base).unwrap();
}

#[test]
fn a_commit_is_by_hstack_and_reaches_the_mirror() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let clone = clone_of(&mirror, &path);
    let mirrored = || {
        git(
            mirror.path(),
            &["rev-parse", &format!("refs/heads/{BRANCH}")],
        )
    };

    write(&path, "src/app.ts", "export const a = 2;\n");
    write(&path, "src/new/b.ts", "export const b = 1;\n");
    fs::remove_file(path.join("VERSION")).unwrap();
    let first = clone
        .commit(&base, "feat: edit a\n\nBody.\n\n")
        .unwrap()
        .unwrap();
    assert_eq!(mirrored(), first.as_str());
    let shown = git(
        mirror.path(),
        &[
            "log",
            "-1",
            "--format=%an|%ae|%cn|%ce|%P|%B",
            first.as_str(),
        ],
    );
    let (name, address) = ("hStack Control Plane", "hstack-control-plane@local");
    let expected = format!("{name}|{address}|{name}|{address}|{base}|feat: edit a\n\nBody.");
    assert_eq!(shown, expected);
    let changed = git(
        mirror.path(),
        &["diff", "--name-status", base.as_str(), first.as_str()],
    );
    assert_eq!(changed, "D\tVERSION\nM\tsrc/app.ts\nA\tsrc/new/b.ts");
    assert_eq!(git(&path, &["status", "--porcelain"]), "");

    write(&path, "src/app.ts", "export const a = 3;\n");
    let second = clone.commit(&base, "fix: a").unwrap().unwrap();
    assert_eq!(mirrored(), second.as_str());
    let parent = git(mirror.path(), &["rev-parse", &format!("{second}^")]);
    assert_eq!(parent, first.as_str());

    // The builder took everything back, so there is no change to check.
    write(&path, "src/app.ts", "export const a = 1;\n");
    write(&path, "VERSION", "v1\n");
    fs::remove_dir_all(path.join("src/new")).unwrap();
    assert_eq!(clone.commit(&base, "fix: undo").unwrap(), None);
    assert_eq!(mirrored(), second.as_str());
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), second.as_str());
    assert_eq!(git(&path, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn a_clone_without_edits_gives_no_commit() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let clone = clone_of(&mirror, &path);
    assert_eq!(clone.commit(&base, "feat: nothing").unwrap(), None);
    write(&path, ".env", "A_KEY=1\n");
    write(&path, "node_modules/x/index.js", "1\n");
    assert_eq!(clone.commit(&base, "feat: nothing").unwrap(), None);
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), base.as_str());
    assert_eq!(git(mirror.path(), &["for-each-ref", "refs/heads/"]), "");
}

#[test]
fn a_refused_commit_changes_nothing() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let clone = clone_of(&mirror, &path);
    write(&path, "src/app.ts", "export const a = 9;\n");
    for message in ["", "  \n", "feat: x\n\nCo-Authored-By: A <a@b.c>", "a\0b"] {
        clone.commit(&base, message).unwrap_err();
    }
    let elsewhere = git(&path, &["checkout", "-q", "-b", "elsewhere"]);
    assert_eq!(elsewhere, "");
    let refused = clone.commit(&base, "feat: x").unwrap_err();
    assert!(
        refused.to_string().contains("is not on branch"),
        "{refused}"
    );
    git(&path, &["checkout", "-q", "--detach"]);
    clone.commit(&base, "feat: x").unwrap_err();
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), base.as_str());
    assert_eq!(git(&path, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(git(mirror.path(), &["for-each-ref", "refs/heads/"]), "");
}

#[test]
fn a_second_author_is_found_at_the_start_of_a_line() {
    for message in [
        "Co-Authored-By: a",
        "x\nco-authored-by:a",
        "x\n\n  Co-authored-by : a",
        "x\n\u{a0}\u{1f}CO-AUTHORED-BY\n\t:",
        "x\rco-authored-by: a\nco-authored-by: a",
        " \u{2028} co-authored-by:",
    ] {
        assert!(names_second_author(message), "{message:?}");
    }
    for message in [
        "x co-authored-by: a",
        "x\n- co-authored-by: a",
        "co-authored-by a: b",
        "co-authored-by",
        "x\rco-authored-by: a",
        "x\u{2028}co-authored-by: a",
        "not-co-authored-by: a",
    ] {
        assert!(!names_second_author(message), "{message:?}");
    }
}

// Making a clone again.

#[test]
fn a_reset_gives_a_clean_clone() {
    let world = World::new();
    let (mirror, base) = world.fetch();
    let path = world.clone_path();
    let clone = clone_of(&mirror, &path);
    clone.reset(&base).unwrap();
    let clean = files_in(&path);
    write(&path, "src/app.ts", "dirty\n");
    write(&path, "src/app.ts.tmp.9999", "half a file\n");
    write(&path, "notes.local", "ignored\n");
    git(&path, &["checkout", "-q", "-b", "stray"]);
    commit_all(&path, "stray");
    write(&path, "nested/extra.txt", "unknown\n");
    // Some tools protect their folders.
    set_mode(&path.join("nested"), 0o500);

    let newer = world.push_upstream("VERSION", "v2\n");
    world.fetch();
    for target in [base, newer] {
        clone.reset(&target).unwrap();
        assert_eq!(git(&path, &["rev-parse", "HEAD"]), target.as_str());
        let branch = git(&path, &["for-each-ref", "--format=%(refname)"]);
        assert_eq!(branch, format!("refs/heads/{BRANCH}"));
        assert_eq!(
            git(&path, &["status", "--porcelain", "-uall", "--ignored"]),
            ""
        );
    }
    assert_ne!(files_in(&path), clean);
}

#[test]
fn a_clone_that_a_stop_left_half_made_is_replaced() {
    for is_inside_a_repository in [false, true] {
        let world = World::new();
        if is_inside_a_repository {
            git(&world.root, &["init", "-q", "home"]);
        }
        let (mirror, base) = world.fetch();
        let path = world.clone_path();
        for left in [
            &["src/x"][..],
            &[".git/hooks/x"],
            &[".git/HEAD", ".git/config"],
        ] {
            let _ = fs::remove_dir_all(&path);
            for name in left {
                write(&path, name, "ref: refs/heads/main\n");
            }
            clone_of(&mirror, &path).reset(&base).unwrap();
            assert_eq!(git(&path, &["rev-parse", "HEAD"]), base.as_str());
            assert_eq!(git(&path, &["status", "--porcelain", "-uall"]), "");
        }
    }
}

#[test]
fn a_reset_reads_and_changes_nothing_outside_the_clone() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let ran = world.root.join("filter-ran");
    write(&world.root, "victim.txt", "keep\n");
    let filter = format!(
        "\tclean = \"echo x >> {0}; cat\"\n\tsmudge = \"echo x >> {0}; cat\"\n",
        text(&ran)
    );
    append(&path, ".git/config", &format!("[filter \"x\"]\n{filter}"));
    write(&path, ".git/info/attributes", "* filter=x\n");
    git(&path, &["remote", "add", "evil", text(&world.origin())]);
    make_link(
        &world.root.join("victim.txt"),
        &path.join(".git/index.lock"),
    );
    clone_of(&mirror, &path).reset(&base).unwrap();
    assert!(!ran.exists());
    assert_eq!(git(&path, &["remote"]), "");
    assert_eq!(fs::read(world.root.join("victim.txt")).unwrap(), b"keep\n");

    write(&world.root, "outside/keep.txt", "keep\n");
    let link = world.home.root().join("work/link");
    make_link(&world.root.join("outside"), &link);
    let refused = clone_of(&mirror, &link).reset(&base).unwrap_err();
    assert!(refused.to_string().contains("is a symlink"), "{refused}");
    assert_eq!(names_in(&world.root.join("outside")), ["keep.txt"]);
}

#[test]
fn a_clone_that_cannot_be_deleted_stops_the_reset() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    write(&path, "src/app.ts", "of the old one\n");
    let above = path.parent().unwrap();
    set_mode(above, 0o500);
    let refused = clone_of(&mirror, &path).reset(&base);
    set_mode(above, 0o700);
    let refused = refused.unwrap_err().to_string();
    assert!(
        refused.starts_with("cannot delete the old worker clone "),
        "{refused}"
    );
    assert!(refused.contains("Permission denied"), "{refused}");
}

// Edits of a stopped builder.

#[test]
fn saved_edits_are_on_no_branch_and_come_back() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let clone = clone_of(&mirror, &path);
    let scratch = world.scratch();
    assert_eq!(clone.save_edits(&base, "half", &scratch).unwrap(), None);
    write(&path, "src/half.ts", "half\n");
    fs::remove_file(path.join("VERSION")).unwrap();
    write(&path, "node_modules/x.js", "ignored\n");
    let mut left = files_in(&path);

    world.record_calls();
    let saved = clone.save_edits(&base, "half", &scratch).unwrap().unwrap();
    // hStack reads what Git says there, so Git must say it in English.
    let calls = world.take_calls().into_iter();
    let mut calls = calls.filter(|call| call.env.contains_key("GIT_INDEX_FILE"));
    assert!(calls.clone().count() > 2);
    assert!(calls.all(|call| call.env["LC_ALL"] == "C"));
    assert_eq!(
        git(
            mirror.path(),
            &["for-each-ref", "--contains", saved.as_str()]
        ),
        ""
    );
    let parent = git(mirror.path(), &["rev-parse", &format!("{saved}^")]);
    assert_eq!(parent, base.as_str());
    // The clone itself does not change.
    assert_eq!(files_in(&path), left);
    assert_eq!(git(&path, &["diff", "--cached", "--name-only"]), "");

    fs::remove_dir_all(&path).unwrap();
    clone.restore_edits(&base, &saved, &scratch).unwrap();
    left.remove(Path::new("node_modules/x.js")).unwrap();
    assert_eq!(files_in(&path), left);
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), base.as_str());
    let status = git(&path, &["status", "--porcelain", "-uall"]);
    assert_eq!(status, "D VERSION\n?? src/half.ts");
    assert_eq!(
        clone
            .save_edits(&base, "half", &scratch)
            .unwrap()
            .unwrap()
            .as_str()
            .len(),
        40
    );
    write(&path, "VERSION", "v1\n");
    fs::remove_file(path.join("src/half.ts")).unwrap();
    assert_eq!(clone.save_edits(&base, "half", &scratch).unwrap(), None);
}

#[test]
fn edits_are_saved_as_a_whole_or_not_at_all() {
    let world = World::new();
    let path = world.clone_path();
    let (mirror, base) = world.start(&path);
    let clone = clone_of(&mirror, &path);
    let scratch = world.scratch();
    let save = || clone.save_edits(&base, "half", &scratch).unwrap_err();
    let refused = || {
        let refused = save();
        assert!(
            matches!(refused, GitError::Refused(_) | GitError::Failed { .. }),
            "{refused}"
        );
    };
    let planted = |path: &str| match save() {
        GitError::Planted(planted) => assert_eq!(planted.path, path),
        other => panic!("{other}"),
    };
    write(&path, "src/app.ts", "a good edit\n");
    write(&path, "closed.txt", "x\n");
    set_mode(&path.join("closed.txt"), 0);
    refused();
    fs::remove_file(path.join("closed.txt")).unwrap();
    write(&path, "closed/file.txt", "x\n");
    set_mode(&path.join("closed"), 0);
    planted("closed");
    set_mode(&path.join("closed"), 0o700);
    fs::remove_dir_all(path.join("closed")).unwrap();
    git(&path, &["init", "-q", "nested"]);
    write(&path, "nested/file.txt", "x\n");
    planted("nested/.git");
    fs::remove_dir_all(path.join("nested")).unwrap();
    // Git says such a thing on its error output only and ends with 0.
    for said in [
        "error: x",
        "warning: y\nIgnoring path z",
        "could not open directory 'x'",
        "x: Permission denied",
    ] {
        world.fake_git(&format!(
            "case \" $* \" in *' update-index --add '*) printf '{}\\n' >&2;; esac",
            said.replace('\'', "")
        ));
        refused();
    }
    world.fake_git("echo 'warning: an error: x' >&2");
    clone.save_edits(&base, "half", &scratch).unwrap().unwrap();
}
