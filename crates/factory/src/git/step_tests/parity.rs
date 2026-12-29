//! Each step makes the same calls of Git with the same variables as in 0.3.1, and gives the same
//! answer and the same commits.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::git::testing::*;
use crate::git::{
    DepsCache, DiffEntry, ForgeRemote, Formatted, GitError, Mirror, WorkerClone, copy_cache_dirs,
};
use crate::os::testing::{Recorded, make_link, set_mode, write_program};
use crate::scratch::Scratch;
use crate::text::redact::redact_secrets;
use crate::types::{CommitId, EnvTemplates, RepoPath};

/// A result as the recorded answers show it.
trait Shown {
    fn shown(&self) -> Value;
}

macro_rules! shown {
    ($($kind:ty: |$value:ident| $shown:expr;)+) => {
        $(impl Shown for $kind {
            fn shown(&self) -> Value {
                let $value = self;
                $shown
            }
        })+
    };
}

shown! {
    (): |_value| Value::Null;
    bool: |value| json!(value);
    String: |value| json!(value);
    CommitId: |value| json!(value);
    Option<CommitId>: |value| json!(value);
    (Mirror, CommitId): |value| json!([value.0.path(), value.1]);
    Option<DepsCache>: |value| json!(value.as_ref().map(DepsCache::folder));
    Vec<RepoPath>: |value| value.iter().map(|path| json!(path.to_text())).collect();
    Vec<DiffEntry>: |value| {
        let name = |path: &RepoPath| path.to_text().into_owned();
        let entry = |entry: &DiffEntry| {
            json!([entry.status, name(&entry.path), entry.new_path.as_ref().map(name)])
        };
        value.iter().map(entry).collect()
    };
    Formatted: |value| json!([value.commit, value.files.shown(), value.left_out.shown()]);
}

/// What Git gets from the caller of hStack, so it differs between computers. That it gets no more
/// is a test of its own.
const INHERITED: [&str; 5] = ["LANG", "LC_ALL", "LOGNAME", "TMPDIR", "USER"];

/// Puts a name in the place of all that differs between two runs of the same step.
struct Names {
    root: String,
    temporary: String,
    current: String,
    ids: Vec<String>,
}

impl Names {
    fn new(world: &World) -> Self {
        Self {
            root: text(&world.root).to_owned(),
            temporary: text(&std::env::temp_dir()).trim_end_matches('/').to_owned(),
            current: text(&std::env::current_dir().unwrap()).to_owned(),
            ids: vec![],
        }
    }

    fn plain(&mut self, given: &str) -> String {
        // Two dots join the ids of a range.
        let parts = given.split("..").map(|part| self.plain_part(part));
        parts.collect::<Vec<_>>().join("..")
    }

    fn plain_part(&mut self, given: &str) -> String {
        let given = given.replace(&self.root, "$ROOT");
        let given = given.replace(&self.temporary, "$TMP");
        let given = given.replace(&self.current, "$CURRENT");
        let is_part = |ch: char| ch.is_ascii_alphanumeric() || "-_.".contains(ch);
        let mut plain = String::new();
        let mut rest = given.as_str();
        while !rest.is_empty() {
            let word = rest.find(|ch| !is_part(ch)).unwrap_or(rest.len());
            if word == 0 {
                let ch = rest.chars().next().unwrap();
                plain.push(ch);
                rest = &rest[ch.len_utf8()..];
                continue;
            }
            plain.push_str(&self.plain_word(&rest[..word]));
            rest = &rest[word..];
        }
        plain
    }

    fn plain_word(&mut self, word: &str) -> String {
        if word.len() == 40 && word.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            let known = self.ids.iter().position(|id| id == word);
            let number = known.unwrap_or_else(|| {
                self.ids.push(word.to_owned());
                self.ids.len() - 1
            });
            return format!("$ID{number}");
        }
        let random = ["hst-", "hstack-index-", ".work-", ".init-demo-repo.git-"];
        let prefix = random.iter().find(|prefix| word.starts_with(**prefix));
        prefix.map_or(word.to_owned(), |prefix| format!("{prefix}$RANDOM"))
    }

    fn plain_value(&mut self, value: &Value) -> Value {
        match value {
            Value::String(text) => self.plain(text).into(),
            Value::Array(items) => items.iter().map(|item| self.plain_value(item)).collect(),
            Value::Object(fields) => fields
                .iter()
                .map(|(name, value)| (name.clone(), self.plain_value(value)))
                .collect(),
            other => other.clone(),
        }
    }
}

/// A world for the steps of a test, and what 0.3.1 did in an equal one.
struct Replay {
    world: World,
    names: Names,
    scratch: Scratch,
    recorded: Recorded,
}

impl Replay {
    fn new(test: &str) -> Self {
        let world = World::new();
        world.record_calls();
        Self {
            scratch: world.scratch(),
            names: Names::new(&world),
            recorded: Recorded::of(&format!("git/{test}")),
            world,
        }
    }

    /// Does a step, and compares all that can be seen of it.
    #[track_caller]
    fn step<T: Shown>(
        &mut self,
        step: impl FnOnce(&World, &Scratch) -> Result<T, GitError>,
    ) -> Result<T, GitError> {
        let result = step(&self.world, &self.scratch);
        let answer = match &result {
            Ok(value) => json!({"ok": value.shown()}),
            Err(error) => json!({"error": error.to_string()}),
        };
        let calls = calls(&self.world, &mut self.names);
        let answer = without_words_of_git(self.names.plain_value(&answer));
        let found = json!({"calls": calls, "answer": answer});
        self.recorded.check("the step", &found);
        result
    }

    /// Checks a commit but for its time.
    #[track_caller]
    fn same_commit(&mut self, commit: &CommitId) {
        let mirror = self.world.home.mirror(&self.world.repo.repo_id);
        let tree = git(&mirror, &["ls-tree", "-r", "-t", commit.as_str()]);
        let commit = self.names.plain(&content(&self.world, commit.as_str()));
        let found = json!({"commit": commit, "tree": tree});
        self.recorded.check("the commit", &found);
    }

    #[track_caller]
    fn same_files(&self, folder: &Path) {
        let files = files_in(folder).into_iter();
        let files = files.map(|(path, (kind, content))| {
            let content = String::from_utf8_lossy(&content).into_owned();
            (path.to_str().unwrap().to_owned(), json!([kind, content]))
        });
        let found = Value::Object(files.collect());
        self.recorded.check("the files", &found);
    }
}

fn calls(world: &World, names: &mut Names) -> Vec<Value> {
    let calls = world.take_calls();
    let shown = calls.into_iter().map(|mut call| {
        call.env
            .retain(|name, _| !INHERITED.contains(&name.as_str()));
        names.plain_value(&json!({"args": call.args, "folder": call.folder, "env": call.env}))
    });
    shown.collect()
}

/// A commit as Git stores it, without the times.
fn content(world: &World, commit: &str) -> String {
    let mirror = world.home.mirror(&world.repo.repo_id);
    let raw = git(&mirror, &["cat-file", "commit", commit]);
    let without_time = |line: &str| match line.split_once("> ") {
        Some((who, _)) if line.starts_with("author ") || line.starts_with("committer ") => {
            who.to_owned()
        }
        _ => line.to_owned(),
    };
    raw.lines().map(without_time).collect::<Vec<_>>().join("\n")
}

/// Every kind of edit that a builder can make, on top of [`kinds_before`].
fn edit_all_kinds(root: &Path) {
    write(root, "src/app.ts", "export const a = 2;\n");
    fs::remove_file(root.join("VERSION")).unwrap();
    fs::rename(root.join("src/old.ts"), root.join("src/moved.ts")).unwrap();
    write(root, "src/deep/new.ts", "export const b = 1;\n");
    write(root, "src/empty.ts", "");
    write(root, "src/no-end.txt", "no line end");
    write(root, "src/windows.txt", "one\r\ntwo  \r\n\r\n");
    write(
        root,
        "src/data.bin",
        (0..=255).cycle().take(5000).collect::<Vec<u8>>(),
    );
    write(root, "src/run.sh", "echo run\n");
    set_mode(&root.join("src/run.sh"), 0o755);
    set_mode(&root.join("stack/package.json"), 0o755);
    make_link(Path::new("app.ts"), &root.join("src/link"));
    make_link(Path::new("../gone/at all"), &root.join("src/broken-link"));
    for name in [
        "src/a b.txt",
        "src/qu\"ote.txt",
        "src/back\\slash.txt",
        "src/tab\there.txt",
        "src/line\nbreak.txt",
        "src/return\rhere.txt",
        "src/café.txt",
        "src/*.txt",
        "-n",
        ":(top)magic",
    ] {
        write(root, name, name);
    }
    // A file takes the place of a folder, and a link that of another.
    for folder in ["drop", "links"] {
        fs::remove_dir_all(root.join(folder)).unwrap();
    }
    write(root, "drop", "a file where a folder was\n");
    make_link(Path::new("src"), &root.join("links"));
    // Git ignores these, but it knows the first one.
    write(root, "node_modules/known.js", "changed\n");
    write(root, "node_modules/other.js", "unknown\n");
    write(root, "notes.local", "unknown\n");
}

fn kinds_before(world: &World) {
    let upstream = world.upstream();
    write(&upstream, "drop/me.txt", "drop\n");
    write(&upstream, "links/me.txt", "link\n");
    write(&upstream, "node_modules/known.js", "known\n");
    git(&upstream, &["add", "-f", "node_modules/known.js"]);
    // A submodule that no checkout fills.
    let library = "160000,1111111111111111111111111111111111111111,lib";
    git(
        &upstream,
        &["update-index", "--add", "--cacheinfo", library],
    );
    // `git add -A` would take the submodule away again, because its folder is not there.
    git(&upstream, &["add", "drop", "links"]);
    git(&upstream, &["commit", "-q", "-m", "more kinds"]);
    world.publish_upstream();
}

#[test]
fn a_run_calls_git_as_0_3_1_does() {
    let mut replay = Replay::new("run");
    let remote = replay.world.remote();

    let act = |world: &World, _: &Scratch| world.try_fetch("main");
    let first = replay.step(act).unwrap();
    replay.world.push_upstream("VERSION", "v2\n");
    let (mirror, base) = replay.step(act).unwrap();
    assert_ne!(first.1, base);

    replay.step(|_, _| mirror.origin_url()).unwrap();

    let path = replay.world.clone_path();
    let clone = clone_of(&mirror, &path);
    replay.step(|_, _| clone.create(&base)).unwrap();
    replay.step(|_, _| clone.create(&base)).unwrap_err();

    let act = |_: &World, _: &Scratch| clone.commit(&base, "feat: edit\n\nBody.");
    assert_eq!(replay.step(act).unwrap(), None);
    write(&replay.world.clone_path(), "notes.local", "ignored\n");
    assert_eq!(replay.step(act).unwrap(), None);
    write(&replay.world.clone_path(), "src/app.ts", "changed\n");
    let head = replay.step(act).unwrap().unwrap();
    replay.same_commit(&head);
    write(
        &replay.world.clone_path(),
        "src/app.ts",
        "export const a = 1;\n",
    );
    assert_eq!(replay.step(act).unwrap(), None);
    write(&replay.world.clone_path(), "src/app.ts", "a\r\nb\rc\n");
    let head = replay.step(act).unwrap().unwrap();
    replay.same_commit(&head);

    assert_eq!(replay.step(|_, _| mirror.branch(BRANCH)).unwrap(), head);
    replay
        .step(|_, _| mirror.commit_messages(&base, &head))
        .unwrap();
    let diff = replay.step(|_, _| mirror.diff(&base, &head)).unwrap();
    assert!(diff.contains("+a\n+b\nc\n"), "{diff}");
    replay
        .step(|_, _| mirror.changed_files(&base, &head))
        .unwrap();
    assert!(replay.step(|_, _| mirror.has_commit(&head)).unwrap());
    let nothing: CommitId = "0".repeat(40).parse().unwrap();
    assert!(!replay.step(|_, _| mirror.has_commit(&nothing)).unwrap());

    let act = |_: &World, _: &Scratch| mirror.remote_branch(BRANCH, &remote);
    assert_eq!(replay.step(act).unwrap(), None);
    replay
        .step(|_, _| mirror.push(&head, BRANCH, &remote))
        .unwrap();
    assert_eq!(replay.step(act).unwrap(), Some(head.clone()));
    replay
        .step(|_, _| mirror.push(&base, BRANCH, &remote))
        .unwrap_err();

    let act = |_: &World, scratch: &Scratch| clone.save_edits(&head, "half", scratch);
    assert_eq!(replay.step(act).unwrap(), None);
    write(&replay.world.clone_path(), "src/half.ts", "half\n");
    let saved = replay.step(act).unwrap().unwrap();
    replay.same_commit(&saved);
    replay
        .step(|_, scratch| clone.restore_edits(&head, &saved, scratch))
        .unwrap();
    replay.step(|_, _| clone.reset(&base)).unwrap();

    replay
        .step(|_, _| mirror.set_branch(BRANCH, Some(&base)))
        .unwrap();
    replay.step(|_, _| mirror.set_branch(BRANCH, None)).unwrap();
    replay.step(|_, _| mirror.set_branch(BRANCH, None)).unwrap();
    replay.step(|_, _| mirror.branch(BRANCH)).unwrap_err();
}

#[test]
fn a_checkout_and_its_dependencies_call_git_as_0_3_1_does() {
    let mut replay = Replay::new("checkout");
    let (mirror, base) = replay.step(|world, _| world.try_fetch("main")).unwrap();
    let world = &replay.world;
    let npm = "for dir in . stack; do mkdir -p $dir/node_modules \"$HOME/.tool\"; \
                   echo x > $dir/node_modules/x; done\n";
    write_program(&world.toolchain().join("npm"), &shell(npm));

    let mut repo = replay.world.repo.clone();
    let deps = |repo: &crate::types::RepoConfig, scratch: &Scratch| {
        mirror.deps_cache(
            &base,
            &repo.setup,
            repo.budgets.max_worker_timeout(),
            scratch,
        )
    };
    // The key hashes the path of the toolchain, so the names of the entries differ here. That the
    // key is the same for the same files is a test of its own.
    let entry = |cache: Option<DepsCache>| cache.is_some();
    assert!(
        replay
            .step(|_, scratch| deps(&repo, scratch).map(entry))
            .unwrap()
    );
    assert!(
        replay
            .step(|_, scratch| deps(&repo, scratch).map(entry))
            .unwrap()
    );

    let cache = deps(&repo, &replay.scratch).unwrap().unwrap();
    replay.world.take_calls();
    replay
        .step(|world, _| mirror.checkout(&base, &world.root.join("plain"), None))
        .unwrap();
    let with_deps = Some((&cache, repo.setup.lockfiles.as_slice()));
    let act =
        |world: &World, _: &Scratch| mirror.checkout(&base, &world.root.join("full"), with_deps);
    replay.step(act).unwrap();
    replay.step(act).unwrap_err();
    replay.same_files(&replay.world.root.join("full"));

    let good = "--- a/VERSION\n+++ b/VERSION\n@@ -1 +1 @@\n-v1\n+v2\n";
    write(&replay.world.root, "good.patch", good);
    for (name, fits) in [("good", true), ("good", false), ("missing", false)] {
        let act = |world: &World, _: &Scratch| {
            let patch = world.root.join(format!("{name}.patch"));
            mirror.git().apply_patch(&world.root.join("plain"), &patch)
        };
        assert_eq!(replay.step(act).unwrap(), fits, "{name}");
    }

    repo.setup.cache_dirs = vec![".tool".to_owned()];
    repo.setup.env = EnvTemplates(vec![("TOOL".to_owned(), "{home}/.tool".to_owned())]);
    assert!(
        replay
            .step(|_, scratch| deps(&repo, scratch).map(entry))
            .unwrap()
    );
    let cache = deps(&repo, &replay.scratch).unwrap();
    replay.world.take_calls();
    let act = |world: &World, _: &Scratch| {
        copy_cache_dirs(
            cache.as_ref(),
            &repo.setup.cache_dirs,
            &world.root.join("a-home"),
        )
    };
    replay.step(act).unwrap();
    replay.step(act).unwrap_err();
}

#[test]
fn every_kind_of_file_gives_the_commits_of_0_3_1() {
    let mut replay = Replay::new("kinds");
    kinds_before(&replay.world);
    let (mirror, base) = replay.step(|world, _| world.try_fetch("main")).unwrap();
    let path = replay.world.clone_path();
    let clone = clone_of(&mirror, &path);
    replay.step(|_, _| clone.create(&base)).unwrap();
    edit_all_kinds(&replay.world.clone_path());
    let edited = files_in(&path);

    let act = |_: &World, scratch: &Scratch| clone.save_edits(&base, "half", scratch);
    let saved = replay.step(act).unwrap().unwrap();
    replay.same_commit(&saved);
    let changed = replay
        .step(|_, _| mirror.changed_files(&base, &saved))
        .unwrap();
    assert_eq!(changed.len(), 28, "{changed:?}");
    replay.step(|_, _| mirror.diff(&base, &saved)).unwrap();

    replay
        .step(|_, scratch| clone.restore_edits(&base, &saved, scratch))
        .unwrap();
    let restored = files_in(&path);
    replay.same_files(&path);
    let mut expected = edited;
    for ignored in ["node_modules/other.js", "notes.local"] {
        expected.remove(Path::new(ignored)).unwrap();
    }
    assert_eq!(restored, expected);

    let act = |_: &World, _: &Scratch| clone.commit(&base, "feat: all");
    let head = replay.step(act).unwrap().unwrap();
    replay.same_commit(&head);
    assert_eq!(
        git(mirror.path(), &["rev-parse", &format!("{head}^{{tree}}")]),
        git(mirror.path(), &["rev-parse", &format!("{saved}^{{tree}}")]),
    );
}

/// Not every disk takes such a name, macOS refuses it. So this puts it into a commit without a file.
#[test]
fn a_name_that_is_no_text_reads_as_in_0_3_1() {
    let mut replay = Replay::new("no_text");
    let (mirror, before) = replay.step(|world, _| world.try_fetch("main")).unwrap();
    let world = &replay.world;
    let add = "alias.odd=!printf '100644 blob %s\\tsrc/\\377\\303\\251.txt\\n' \
                   $(git hash-object -w VERSION) | git update-index --index-info";
    git(&world.upstream(), &["-c", add, "odd"]);
    git(&world.upstream(), &["commit", "-q", "-m", "an odd name"]);
    world.publish_upstream();
    let (_, base) = replay.step(|world, _| world.try_fetch("main")).unwrap();
    let act = |_: &World, _: &Scratch| mirror.changed_files(&before, &base);
    let changed = replay.step(act).unwrap();
    assert_eq!(changed[0].path.as_bytes(), b"src/\xff\xc3\xa9.txt");
    replay.step(|_, _| mirror.diff(&before, &base)).unwrap();

    let path = replay.world.clone_path();
    let clone = clone_of(&mirror, &path);
    // macOS refuses the name, and other systems take it.
    if clone.create(&base).is_err() {
        assert!(!path.exists());
        return;
    }
    fs::remove_dir_all(path.join("src")).unwrap();
    let saved = clone.save_edits(&base, "x", &replay.scratch).unwrap();
    let gone = mirror.changed_files(&base, &saved.unwrap()).unwrap();
    assert!(gone.iter().any(|entry| entry.path == changed[0].path));
}

#[test]
fn a_formatter_gives_the_commit_of_0_3_1() {
    let mut replay = Replay::new("formatter");
    let world = &replay.world;
    write(&world.upstream(), "src/line\nbreak.txt", "odd\n");
    world.push_upstream("src/left.ts", "left\n");
    let (mirror, base) = replay.step(|world, _| world.try_fetch("main")).unwrap();
    let act =
        |world: &World, _: &Scratch| mirror.checkout(&base, &world.root.join("checkout"), None);
    replay.step(act).unwrap();
    let allowed = paths(&[
        "src/app.ts",
        "src/old.ts",
        "src/line\nbreak.txt",
        "src/new.ts",
        "VERSION",
    ]);
    let act = |world: &World, scratch: &Scratch| {
        let folder = world.root.join("checkout");
        mirror.commit_formatted(&folder, &base, &allowed, "style: format", scratch)
    };
    let nothing = replay.step(act).unwrap();
    assert_eq!(
        (nothing.commit, nothing.files.len(), nothing.left_out.len()),
        (None, 0, 0)
    );

    let world = &replay.world;
    let checkout = world.root.join("checkout");
    write(&checkout, "src/left.ts", "not of this change\n");
    write(&checkout, "src/new.ts", "new\n");
    write(&checkout, "new folder/a.ts", "new\n");
    fs::remove_file(checkout.join("VERSION")).unwrap();
    let nothing = replay.step(act).unwrap();
    assert_eq!((nothing.commit, nothing.files), (None, vec![]));
    assert_eq!(
        nothing.left_out,
        paths(&["VERSION", "src/left.ts", "new folder/", "src/new.ts"])
    );

    let world = &replay.world;
    let checkout = world.root.join("checkout");
    write(&checkout, "src/app.ts", "tidy\n");
    write(&checkout, "src/line\nbreak.txt", "tidy too\n");
    // The builder's link would lead Git to another file.
    fs::remove_file(checkout.join("src/old.ts")).unwrap();
    make_link(Path::new("app.ts"), &checkout.join("src/old.ts"));
    let tidy = replay.step(act).unwrap();
    assert_eq!(tidy.files, paths(&["src/app.ts", "src/line\nbreak.txt"]));
    replay.same_commit(&tidy.commit.unwrap());
}

#[test]
fn a_refusal_reads_as_that_of_0_3_1() {
    let mut replay = Replay::new("refusals");
    let remote = replay.world.remote();
    for name in [
        "no-such-branch",
        "-upload-pack=x",
        "bad..name",
        "bad name",
        " ",
        "it's",
    ] {
        replay.step(|world, _| world.try_fetch(name)).unwrap_err();
    }
    let (mirror, base) = replay.step(|world, _| world.try_fetch("main")).unwrap();
    let unknown: CommitId = "1".repeat(40).parse().unwrap();

    let path = replay.world.clone_path();
    let clone = clone_of(&mirror, &path);
    replay.step(|_, _| clone.create(&unknown)).unwrap_err();
    assert!(!path.exists());
    let act = |_: &World, _: &Scratch| clone_of(&mirror, Path::new("relative/clone")).create(&base);
    replay.step(act).unwrap_err();
    let as_option = WorkerClone {
        branch: "-b",
        ..clone
    };
    replay.step(|_, _| as_option.create(&base)).unwrap_err();
    replay.step(|_, _| clone.create(&base)).unwrap();

    write(&replay.world.clone_path(), "src/app.ts", "changed\n");
    for message in [
        "",
        " \n",
        "a\0b",
        "x\n\nCo-Authored-By: A <a@b.c>",
        "x\n\n\t co-authored-BY\u{a0}\n: A <a@b.c>",
    ] {
        replay
            .step(|_, _| clone.commit(&base, message))
            .unwrap_err();
        let act = |_: &World, scratch: &Scratch| clone.save_edits(&base, message, scratch);
        replay.step(act).unwrap_err();
    }
    replay.step(|_, _| clone.commit(&unknown, "x")).unwrap_err();
    let world = &replay.world;
    git(&world.clone_path(), &["checkout", "-q", "-b", "elsewhere"]);
    replay.step(|_, _| clone.commit(&base, "x")).unwrap_err();
    let act = |_: &World, scratch: &Scratch| clone.save_edits(&base, "x", scratch);
    let world = &replay.world;
    git(&world.clone_path(), &["init", "-q", "src/nested"]);
    write(&world.clone_path(), "src/nested/a", "a\n");
    replay.step(act).unwrap_err();
    let world = &replay.world;
    fs::remove_dir_all(world.clone_path().join("src/nested")).unwrap();
    write(&world.clone_path(), "src/closed", "a\n");
    set_mode(&world.clone_path().join("src/closed"), 0);
    replay.step(act).unwrap_err();

    replay
        .step(|_, _| mirror.push(&unknown, BRANCH, &remote))
        .unwrap_err();
    let option = ForgeRemote {
        url: "--upload-pack=x".to_owned(),
        ..remote.clone()
    };
    replay
        .step(|_, _| mirror.push(&base, BRANCH, &option))
        .unwrap_err();
    replay
        .step(|_, _| mirror.remote_branch(BRANCH, &option))
        .unwrap_err();
    let away = ForgeRemote {
        url: text(&replay.world.root.join("away")).to_owned(),
        ..remote
    };
    replay
        .step(|_, _| mirror.remote_branch(BRANCH, &away))
        .unwrap_err();
    replay
        .step(|_, _| mirror.diff(&base, &unknown))
        .unwrap_err();
    replay
        .step(|_, _| mirror.set_branch(BRANCH, Some(&unknown)))
        .unwrap_err();
    let act =
        |world: &World, _: &Scratch| mirror.checkout(&unknown, &world.root.join("gone"), None);
    replay.step(act).unwrap_err();

    // Something else has the name of the mirror.
    let world = &replay.world;
    let mirror = world.home.mirror(&world.repo.repo_id);
    fs::remove_file(mirror.join("HEAD")).unwrap();
    replay.step(|world, _| world.try_fetch("main")).unwrap_err();
    git(
        &replay.world.owner(),
        &["config", "remote.origin.url", "-x"],
    );
    replay.step(|world, _| world.try_fetch("main")).unwrap_err();
    git(&replay.world.owner(), &["remote", "remove", "origin"]);
    replay.step(|world, _| world.try_fetch("main")).unwrap_err();
}

/// Git's own words differ between versions. This keeps the command and exit code, and checks that
/// the words have a Git prefix and hold no secret.
fn words_of_git_checked(said: &str) -> Result<(), String> {
    if said.trim().is_empty() {
        return Err(format!("Git gave no words: {said:?}"));
    }
    if said.contains(TOKEN) || redact_secrets(said) != said {
        return Err(format!("Git words hold a secret: {said}"));
    }
    if !(said.starts_with("fatal:") || said.starts_with("error:")) {
        return Err(format!(
            "Git words do not begin with fatal: or error:: {said}"
        ));
    }
    Ok(())
}

/// The answer without the words of Git itself, which each version of Git picks for itself.
fn without_words_of_git(mut answer: Value) -> Value {
    if let Some(Value::String(error)) = answer.get_mut("error")
        && let Some((command, end)) = error.split_once(" failed")
        && let Some((how, said)) = end.split_once(": ")
    {
        if let Err(problem) = words_of_git_checked(said) {
            panic!("{error}: {problem}");
        }
        *error = format!("{command} failed{how}: $WORDS_OF_GIT");
    }
    answer
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn words_of_git_are_checked_without_a_secret_and_with_a_git_prefix() {
        for said in ["fatal: bad thing", "error: bad thing"] {
            assert!(words_of_git_checked(said).is_ok(), "{said}");
        }
        for said in [
            "",
            " ",
            "completely wrong error",
            TOKEN,
            &format!("fatal: {TOKEN}"),
            "fatal: oops ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        ] {
            assert!(words_of_git_checked(said).is_err(), "{said}");
        }
        let masked = without_words_of_git(json!({
            "error": "git fetch -- x failed with exit 128: fatal: no such ref"
        }));
        assert_eq!(
            masked,
            json!({"error": "git fetch -- x failed with exit 128: $WORDS_OF_GIT"})
        );
    }
}
