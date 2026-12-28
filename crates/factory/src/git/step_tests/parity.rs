//! Each step in two equal worlds, once by this crate and once by 0.3.1: the same calls of Git with
//! the same variables, the same answer and the same commits.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use serde_json::{Value, json};

use crate::git::testing::*;
use crate::git::{
    DepsCache, DiffEntry, ForgeRemote, Formatted, GitError, Mirror, WorkerClone, copy_cache_dirs,
};
use crate::os::testing::{Recorded, make_link, python, set_mode, write_program};
use crate::scratch::Scratch;
use crate::types::{CommitId, EnvTemplates, RepoPath};

/// Answers one expression after the other, with the functions of `factory/clone.py`.
const SERVER: &str = r#"
import json, sys
from pathlib import Path
from factory.clone import *
from factory.gates import DiffEntry
from factory.scratch import run_scratch
from factory.types import *

root = Path(sys.argv[1])
home, tools, repo = root / "home", root / "toolchain", root / "owner"
clone, origin = home / "work/run-1", str(root / "origin.git")
BRANCH, TOKEN = sys.argv[2:]
tc = {"toolchain_path": tools}
installs = (("npm", "ci"), ("npm", "ci", "--prefix", "stack"))
locks = ("package-lock.json", "stack/package-lock.json")
setup = SetupConfig(home / "deps-cache/demo-repo", locks, installs)
cfg = RepoConfig(
    "demo-repo", repo, "main", "someone", tools,
    DriversConfig("claude", "claude-opus-5-5", "high", "agy", "gemini-4-neon", "high"),
    BudgetsConfig(2, 30, 5.0, 600), setup, VerificationConfig((), (), (), (), ()), ("someone",))

def shown(value):
    if isinstance(value, DiffEntry):
        return [shown(value.status), shown(value.path), shown(value.new_path)]
    if isinstance(value, (tuple, list)):
        return [shown(item) for item in value]
    if isinstance(value, (str, Path)):
        return str(value).encode("utf-8", "surrogateescape").decode("utf-8", "replace")
    return value

known = dict(globals())
with run_scratch(home, "run-1"):
    for line in sys.stdin:
        try:
            answer = {"ok": shown(eval(json.loads(line), known))}
        except (CloneError, OSError, ValueError) as error:
            answer = {"error": shown(str(error))}
        print(json.dumps(answer), flush=True)
"#;

/// Also names the mirror and the commit for the expressions after it.
const FETCH: &str = "(got := fetch_base_sha(cfg, 'main', hstack_home=home, forge_token=TOKEN, \
                     remote_url=origin), globals().update(mirror=got[0], base=got[1]))[0]";

/// A result as Python shows it.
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

/// A world for this crate, and what 0.3.1 did in an equal one.
struct Pair {
    ours: World,
    names: Names,
    scratch: Scratch,
    recorded: Recorded,
    theirs: Option<Python>,
}

/// 0.3.1 in a world of its own, while its answers are recorded.
struct Python {
    world: World,
    names: Names,
    child: Child,
    /// `None` once the test is over.
    ask: Option<ChildStdin>,
    answers: BufReader<ChildStdout>,
}

impl Python {
    fn start() -> Self {
        let world = World::new();
        world.record_calls();
        let mut child = python(SERVER)
            .arg(&world.root)
            .args([BRANCH, TOKEN])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            names: Names::new(&world),
            world,
            ask: child.stdin.take(),
            answers: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }

    fn ask(&mut self, python: &str) -> Value {
        writeln!(self.ask.as_mut().unwrap(), "{}", json!(python)).unwrap();
        let mut answer = String::new();
        self.answers.read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    }
}

impl Drop for Python {
    fn drop(&mut self) {
        // Python deletes the folder of its run when its input ends. A signal would leave it.
        self.ask = None;
        let _ = self.child.wait();
    }
}

impl Pair {
    fn new(test: &str) -> Self {
        let ours = World::new();
        ours.record_calls();
        let recorded = Recorded::of(&format!("git/{test}"));
        Self {
            scratch: ours.scratch(),
            names: Names::new(&ours),
            theirs: recorded.is_new.then(Python::start),
            recorded,
            ours,
        }
    }

    /// Changes something in both worlds.
    fn both(&self, change: impl Fn(&World)) {
        change(&self.ours);
        if let Some(theirs) = &self.theirs {
            change(&theirs.world);
        }
    }

    /// Lets both programs do a step, and compares all that can be seen of it.
    fn step<T: Shown>(
        &mut self,
        python: &str,
        ours: impl FnOnce(&World, &Scratch) -> Result<T, GitError>,
    ) -> Result<T, GitError> {
        let result = ours(&self.ours, &self.scratch);
        let shown = match &result {
            Ok(value) => json!({"ok": value.shown()}),
            Err(error) => json!({"error": error.to_string()}),
        };
        let seen = |world: &World, names: &mut Names, answer: &Value| {
            let calls = calls(world, names);
            json!({"calls": calls, "answer": without_words_of_git(names.plain_value(answer))})
        };
        let found = seen(&self.ours, &mut self.names, &shown);
        self.recorded.check(python, &found, || {
            let theirs = self.theirs.as_mut().unwrap();
            let answer = theirs.ask(python);
            seen(&theirs.world, &mut theirs.names, &answer)
        });
        result
    }

    /// Checks that both made the same commit, but for its time.
    fn same_commit(&mut self, python: &str, commit: &CommitId) {
        let seen = |world: &World, names: &mut Names, commit: &str| {
            let mirror = world.home.mirror(&world.repo.repo_id);
            let tree = git(&mirror, &["ls-tree", "-r", "-t", commit]);
            json!({"commit": names.plain(&content(world, commit)), "tree": tree})
        };
        let found = seen(&self.ours, &mut self.names, commit.as_str());
        self.recorded.check(python, &found, || {
            let theirs = self.theirs.as_mut().unwrap();
            let commit = theirs.ask(python)["ok"].take();
            seen(&theirs.world, &mut theirs.names, commit.as_str().unwrap())
        });
    }

    /// Checks that a folder of both holds the same files.
    fn same_files(&self, folder: impl Fn(&World) -> PathBuf) {
        let seen = |world: &World| {
            let files = files_in(&folder(world)).into_iter();
            let files = files.map(|(path, (kind, content))| {
                let content = String::from_utf8_lossy(&content).into_owned();
                (path.to_str().unwrap().to_owned(), json!([kind, content]))
            });
            Value::Object(files.collect())
        };
        self.recorded.check("the files", &seen(&self.ours), || {
            seen(&self.theirs.as_ref().unwrap().world)
        });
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
    let mut pair = Pair::new("run");
    let remote = pair.ours.remote();

    let ours = |world: &World, _: &Scratch| world.try_fetch("main");
    let first = pair.step(FETCH, ours).unwrap();
    pair.both(|world| drop(world.push_upstream("VERSION", "v2\n")));
    let (mirror, base) = pair.step(FETCH, ours).unwrap();
    assert_ne!(first.1, base);

    let origin_url = "read_origin_url(mirror, **tc)";
    pair.step(origin_url, |_, _| mirror.origin_url()).unwrap();

    let path = pair.ours.clone_path();
    let clone = clone_of(&mirror, &path);
    let create = "create_worker_clone(mirror, base, clone, BRANCH, **tc) and None";
    pair.step(create, |_, _| clone.create(&base)).unwrap();
    pair.step(create, |_, _| clone.create(&base)).unwrap_err();

    let commit = "globals().update(head=commit_worker_changes(clone, mirror, base, BRANCH, \
                  'feat: edit\\n\\nBody.', **tc)) or head";
    let ours = |_: &World, _: &Scratch| clone.commit(&base, "feat: edit\n\nBody.");
    assert_eq!(pair.step(commit, ours).unwrap(), None);
    pair.both(|world| write(&world.clone_path(), "notes.local", "ignored\n"));
    assert_eq!(pair.step(commit, ours).unwrap(), None);
    pair.both(|world| write(&world.clone_path(), "src/app.ts", "changed\n"));
    let head = pair.step(commit, ours).unwrap().unwrap();
    pair.same_commit("head", &head);
    pair.both(|world| write(&world.clone_path(), "src/app.ts", "export const a = 1;\n"));
    assert_eq!(pair.step(commit, ours).unwrap(), None);
    pair.both(|world| write(&world.clone_path(), "src/app.ts", "a\r\nb\rc\n"));
    let head = pair.step(commit, ours).unwrap().unwrap();
    pair.same_commit("head", &head);

    let branch = "branch_sha(mirror, BRANCH, **tc)";
    assert_eq!(
        pair.step(branch, |_, _| mirror.branch(BRANCH)).unwrap(),
        head
    );
    let messages = "commit_messages(mirror, base, head, **tc)";
    pair.step(messages, |_, _| mirror.commit_messages(&base, &head))
        .unwrap();
    let diff = "diff_commits(mirror, base, head, **tc)";
    let diff = pair.step(diff, |_, _| mirror.diff(&base, &head)).unwrap();
    assert!(diff.contains("+a\n+b\nc\n"), "{diff}");
    let changed = "changed_files(mirror, base, head, **tc)";
    pair.step(changed, |_, _| mirror.changed_files(&base, &head))
        .unwrap();
    let has = "has_commit(mirror, head, **tc)";
    assert!(pair.step(has, |_, _| mirror.has_commit(&head)).unwrap());
    let nothing: CommitId = "0".repeat(40).parse().unwrap();
    let has = "has_commit(mirror, '0' * 40, **tc)";
    assert!(!pair.step(has, |_, _| mirror.has_commit(&nothing)).unwrap());

    let look = "remote_branch_sha(mirror, BRANCH, origin, TOKEN, **tc)";
    let ours = |_: &World, _: &Scratch| mirror.remote_branch(BRANCH, &remote);
    assert_eq!(pair.step(look, ours).unwrap(), None);
    let push = "push_branch(mirror, head, BRANCH, origin, TOKEN, **tc)";
    pair.step(push, |_, _| mirror.push(&head, BRANCH, &remote))
        .unwrap();
    assert_eq!(pair.step(look, ours).unwrap(), Some(head.clone()));
    let push = "push_branch(mirror, base, BRANCH, origin, TOKEN, **tc)";
    pair.step(push, |_, _| mirror.push(&base, BRANCH, &remote))
        .unwrap_err();

    let save =
        "globals().update(saved=save_worker_edits(clone, mirror, head, 'half', **tc)) or saved";
    let ours = |_: &World, scratch: &Scratch| clone.save_edits(&head, "half", scratch);
    assert_eq!(pair.step(save, ours).unwrap(), None);
    pair.both(|world| write(&world.clone_path(), "src/half.ts", "half\n"));
    let saved = pair.step(save, ours).unwrap().unwrap();
    pair.same_commit("saved", &saved);
    let restore = "restore_worker_edits(clone, mirror, head, saved, BRANCH, **tc)";
    pair.step(restore, |_, scratch| {
        clone.restore_edits(&head, &saved, scratch)
    })
    .unwrap();
    let reset = "reset_worker_clone(clone, mirror, base, BRANCH, **tc)";
    pair.step(reset, |_, _| clone.reset(&base)).unwrap();

    let set = "sync_mirror_branch(mirror, BRANCH, base, **tc)";
    pair.step(set, |_, _| mirror.set_branch(BRANCH, Some(&base)))
        .unwrap();
    let delete = "sync_mirror_branch(mirror, BRANCH, None, **tc)";
    pair.step(delete, |_, _| mirror.set_branch(BRANCH, None))
        .unwrap();
    pair.step(delete, |_, _| mirror.set_branch(BRANCH, None))
        .unwrap();
    pair.step(branch, |_, _| mirror.branch(BRANCH)).unwrap_err();
}

#[test]
fn a_checkout_and_its_dependencies_call_git_as_0_3_1_does() {
    let mut pair = Pair::new("checkout");
    let (mirror, base) = pair
        .step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap();
    pair.both(|world| {
        let npm = "for dir in . stack; do mkdir -p $dir/node_modules \"$HOME/.tool\"; \
                   echo x > $dir/node_modules/x; done\n";
        write_program(&world.toolchain().join("npm"), &shell(npm));
    });

    let mut repo = pair.ours.repo.clone();
    let deps = |repo: &crate::types::RepoConfig, scratch: &Scratch| {
        mirror.deps_cache(
            &base,
            &repo.setup,
            repo.budgets.max_worker_timeout(),
            scratch,
        )
    };
    let get = "globals().update(cache=ensure_base_deps_cache(mirror, base, setup, tools)) or cache";
    // The key hashes the path of the toolchain, so the names of the entries differ here. That the
    // key is the same for the same files is a test of its own.
    let entry = |cache: Option<DepsCache>| cache.is_some();
    let get = format!("({get}) is not None");
    assert!(
        pair.step(&get, |_, scratch| deps(&repo, scratch).map(entry))
            .unwrap()
    );
    assert!(
        pair.step(&get, |_, scratch| deps(&repo, scratch).map(entry))
            .unwrap()
    );

    let cache = deps(&repo, &pair.scratch).unwrap().unwrap();
    pair.ours.take_calls();
    let plain = "create_tier1_checkout(mirror, base, root / 'plain', None, locks, **tc) and None";
    pair.step(plain, |world, _| {
        mirror.checkout(&base, &world.root.join("plain"), None)
    })
    .unwrap();
    let full = "create_tier1_checkout(mirror, base, root / 'full', cache, locks, **tc) and None";
    let with_deps = Some((&cache, repo.setup.lockfiles.as_slice()));
    let ours =
        |world: &World, _: &Scratch| mirror.checkout(&base, &world.root.join("full"), with_deps);
    pair.step(full, ours).unwrap();
    pair.step(full, ours).unwrap_err();
    pair.same_files(|world| world.root.join("full"));

    let good = "--- a/VERSION\n+++ b/VERSION\n@@ -1 +1 @@\n-v1\n+v2\n";
    pair.both(|world| write(&world.root, "good.patch", good));
    for (name, fits) in [("good", true), ("good", false), ("missing", false)] {
        let apply = format!("apply_patch(root / 'plain', root / '{name}.patch', **tc)");
        let ours = |world: &World, _: &Scratch| {
            let patch = world.root.join(format!("{name}.patch"));
            mirror.git().apply_patch(&world.root.join("plain"), &patch)
        };
        assert_eq!(pair.step(&apply, ours).unwrap(), fits, "{name}");
    }

    repo.setup.cache_dirs = vec![".tool".to_owned()];
    repo.setup.env = EnvTemplates(vec![("TOOL".to_owned(), "{home}/.tool".to_owned())]);
    let more = "globals().update(setup=SetupConfig(setup.deps_cache_dir, locks, installs, \
                ('.tool',), (('TOOL', '{home}/.tool'),)))";
    pair.step(more, |_, _| Ok(())).unwrap();
    assert!(
        pair.step(&get, |_, scratch| deps(&repo, scratch).map(entry))
            .unwrap()
    );
    let cache = deps(&repo, &pair.scratch).unwrap();
    pair.ours.take_calls();
    let copy = "copy_cache_dirs(cache, ('.tool',), root / 'a-home')";
    let ours = |world: &World, _: &Scratch| {
        copy_cache_dirs(
            cache.as_ref(),
            &repo.setup.cache_dirs,
            &world.root.join("a-home"),
        )
    };
    pair.step(copy, ours).unwrap();
    pair.step(copy, ours).unwrap_err();
}

#[test]
fn every_kind_of_file_gives_the_commits_of_0_3_1() {
    let mut pair = Pair::new("kinds");
    pair.both(kinds_before);
    let (mirror, base) = pair
        .step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap();
    let path = pair.ours.clone_path();
    let clone = clone_of(&mirror, &path);
    let create = "create_worker_clone(mirror, base, clone, BRANCH, **tc) and None";
    pair.step(create, |_, _| clone.create(&base)).unwrap();
    pair.both(|world| edit_all_kinds(&world.clone_path()));
    let edited = files_in(&path);

    let save =
        "globals().update(saved=save_worker_edits(clone, mirror, base, 'half', **tc)) or saved";
    let ours = |_: &World, scratch: &Scratch| clone.save_edits(&base, "half", scratch);
    let saved = pair.step(save, ours).unwrap().unwrap();
    pair.same_commit("saved", &saved);
    let changed = "changed_files(mirror, base, saved, **tc)";
    let changed = pair
        .step(changed, |_, _| mirror.changed_files(&base, &saved))
        .unwrap();
    assert_eq!(changed.len(), 28, "{changed:?}");
    let diff = "diff_commits(mirror, base, saved, **tc)";
    pair.step(diff, |_, _| mirror.diff(&base, &saved)).unwrap();

    let restore = "restore_worker_edits(clone, mirror, base, saved, BRANCH, **tc)";
    pair.step(restore, |_, scratch| {
        clone.restore_edits(&base, &saved, scratch)
    })
    .unwrap();
    let restored = files_in(&path);
    pair.same_files(World::clone_path);
    let mut expected = edited;
    for ignored in ["node_modules/other.js", "notes.local"] {
        expected.remove(Path::new(ignored)).unwrap();
    }
    assert_eq!(restored, expected);

    let commit = "globals().update(head=commit_worker_changes(clone, mirror, base, BRANCH, \
                  'feat: all', **tc)) or head";
    let ours = |_: &World, _: &Scratch| clone.commit(&base, "feat: all");
    let head = pair.step(commit, ours).unwrap().unwrap();
    pair.same_commit("head", &head);
    assert_eq!(
        git(mirror.path(), &["rev-parse", &format!("{head}^{{tree}}")]),
        git(mirror.path(), &["rev-parse", &format!("{saved}^{{tree}}")]),
    );
}

/// Not every disk takes such a name, macOS refuses it. So this puts it into a commit without a file.
#[test]
fn a_name_that_is_no_text_reads_as_in_0_3_1() {
    let mut pair = Pair::new("no_text");
    let (mirror, before) = pair
        .step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap();
    pair.step("globals().update(before=base)", |_, _| Ok(()))
        .unwrap();
    pair.both(|world| {
        let add = "alias.odd=!printf '100644 blob %s\\tsrc/\\377\\303\\251.txt\\n' \
                   $(git hash-object -w VERSION) | git update-index --index-info";
        git(&world.upstream(), &["-c", add, "odd"]);
        git(&world.upstream(), &["commit", "-q", "-m", "an odd name"]);
        world.publish_upstream();
    });
    let (_, base) = pair
        .step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap();
    let changed = "changed_files(mirror, before, base, **tc)";
    let ours = |_: &World, _: &Scratch| mirror.changed_files(&before, &base);
    let changed = pair.step(changed, ours).unwrap();
    assert_eq!(changed[0].path.as_bytes(), b"src/\xff\xc3\xa9.txt");
    let diff = "diff_commits(mirror, before, base, **tc)";
    pair.step(diff, |_, _| mirror.diff(&before, &base)).unwrap();

    let path = pair.ours.clone_path();
    let clone = clone_of(&mirror, &path);
    // macOS refuses the name, and other systems take it.
    if clone.create(&base).is_err() {
        assert!(!path.exists());
        return;
    }
    fs::remove_dir_all(path.join("src")).unwrap();
    let saved = clone.save_edits(&base, "x", &pair.scratch).unwrap();
    let gone = mirror.changed_files(&base, &saved.unwrap()).unwrap();
    assert!(gone.iter().any(|entry| entry.path == changed[0].path));
}

#[test]
fn a_formatter_gives_the_commit_of_0_3_1() {
    let mut pair = Pair::new("formatter");
    pair.both(|world| {
        write(&world.upstream(), "src/line\nbreak.txt", "odd\n");
        world.push_upstream("src/left.ts", "left\n");
    });
    let (mirror, base) = pair
        .step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap();
    let checkout =
        "create_tier1_checkout(mirror, base, root / 'checkout', None, locks, **tc) and None";
    let ours =
        |world: &World, _: &Scratch| mirror.checkout(&base, &world.root.join("checkout"), None);
    pair.step(checkout, ours).unwrap();
    let format = "(got := commit_formatted_files(mirror, root / 'checkout', base, ('src/app.ts', \
                  'src/old.ts', 'src/line\\nbreak.txt', 'src/new.ts', 'VERSION'), \
                  'style: format', **tc), globals().update(tidy=got[0]))[0]";
    let allowed = paths(&[
        "src/app.ts",
        "src/old.ts",
        "src/line\nbreak.txt",
        "src/new.ts",
        "VERSION",
    ]);
    let ours = |world: &World, scratch: &Scratch| {
        let folder = world.root.join("checkout");
        mirror.commit_formatted(&folder, &base, &allowed, "style: format", scratch)
    };
    let nothing = pair.step(format, ours).unwrap();
    assert_eq!(
        (nothing.commit, nothing.files.len(), nothing.left_out.len()),
        (None, 0, 0)
    );

    pair.both(|world| {
        let checkout = world.root.join("checkout");
        write(&checkout, "src/left.ts", "not of this change\n");
        write(&checkout, "src/new.ts", "new\n");
        write(&checkout, "new folder/a.ts", "new\n");
        fs::remove_file(checkout.join("VERSION")).unwrap();
    });
    let nothing = pair.step(format, ours).unwrap();
    assert_eq!((nothing.commit, nothing.files), (None, vec![]));
    assert_eq!(
        nothing.left_out,
        paths(&["VERSION", "src/left.ts", "new folder/", "src/new.ts"])
    );

    pair.both(|world| {
        let checkout = world.root.join("checkout");
        write(&checkout, "src/app.ts", "tidy\n");
        write(&checkout, "src/line\nbreak.txt", "tidy too\n");
        // The builder's link would lead Git to another file.
        fs::remove_file(checkout.join("src/old.ts")).unwrap();
        make_link(Path::new("app.ts"), &checkout.join("src/old.ts"));
    });
    let tidy = pair.step(format, ours).unwrap();
    assert_eq!(tidy.files, paths(&["src/app.ts", "src/line\nbreak.txt"]));
    pair.same_commit("tidy", &tidy.commit.unwrap());
}

#[test]
fn a_refusal_reads_as_that_of_0_3_1() {
    let mut pair = Pair::new("refusals");
    let remote = pair.ours.remote();
    for name in [
        "no-such-branch",
        "-upload-pack=x",
        "bad..name",
        "bad name",
        " ",
        "it's",
    ] {
        let python = FETCH.replace("'main'", &json!(name).to_string());
        pair.step(&python, |world, _| world.try_fetch(name))
            .unwrap_err();
    }
    let (mirror, base) = pair
        .step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap();
    let unknown: CommitId = "1".repeat(40).parse().unwrap();

    let path = pair.ours.clone_path();
    let clone = clone_of(&mirror, &path);
    let create = "create_worker_clone(mirror, '1' * 40, clone, BRANCH, **tc)";
    pair.step(create, |_, _| clone.create(&unknown))
        .unwrap_err();
    assert!(!path.exists());
    let relative = "create_worker_clone(mirror, base, Path('relative/clone'), BRANCH, **tc)";
    let ours =
        |_: &World, _: &Scratch| clone_of(&mirror, Path::new("relative/clone")).create(&base);
    pair.step(relative, ours).unwrap_err();
    let option = "create_worker_clone(mirror, base, clone, '-b', **tc)";
    let as_option = WorkerClone {
        branch: "-b",
        ..clone
    };
    pair.step(option, |_, _| as_option.create(&base))
        .unwrap_err();
    let create = "create_worker_clone(mirror, base, clone, BRANCH, **tc) and None";
    pair.step(create, |_, _| clone.create(&base)).unwrap();

    pair.both(|world| write(&world.clone_path(), "src/app.ts", "changed\n"));
    for message in [
        "",
        " \n",
        "a\0b",
        "x\n\nCo-Authored-By: A <a@b.c>",
        "x\n\n\t co-authored-BY\u{a0}\n: A <a@b.c>",
    ] {
        let message_ = json!(message);
        let commit =
            format!("commit_worker_changes(clone, mirror, base, BRANCH, {message_}, **tc)");
        pair.step(&commit, |_, _| clone.commit(&base, message))
            .unwrap_err();
        let save = format!("save_worker_edits(clone, mirror, base, {message_}, **tc)");
        let ours = |_: &World, scratch: &Scratch| clone.save_edits(&base, message, scratch);
        pair.step(&save, ours).unwrap_err();
    }
    let commit = "commit_worker_changes(clone, mirror, '1' * 40, BRANCH, 'x', **tc)";
    pair.step(commit, |_, _| clone.commit(&unknown, "x"))
        .unwrap_err();
    pair.both(|world| {
        drop(git(
            &world.clone_path(),
            &["checkout", "-q", "-b", "elsewhere"],
        ))
    });
    let commit = "commit_worker_changes(clone, mirror, base, BRANCH, 'x', **tc)";
    pair.step(commit, |_, _| clone.commit(&base, "x"))
        .unwrap_err();
    let save = "save_worker_edits(clone, mirror, base, 'x', **tc)";
    let ours = |_: &World, scratch: &Scratch| clone.save_edits(&base, "x", scratch);
    pair.both(|world| {
        git(&world.clone_path(), &["init", "-q", "src/nested"]);
        write(&world.clone_path(), "src/nested/a", "a\n");
    });
    pair.step(save, ours).unwrap_err();
    pair.both(|world| {
        fs::remove_dir_all(world.clone_path().join("src/nested")).unwrap();
        write(&world.clone_path(), "src/closed", "a\n");
        set_mode(&world.clone_path().join("src/closed"), 0);
    });
    pair.step(save, ours).unwrap_err();

    let push = "push_branch(mirror, '1' * 40, BRANCH, origin, TOKEN, **tc)";
    pair.step(push, |_, _| mirror.push(&unknown, BRANCH, &remote))
        .unwrap_err();
    let option = ForgeRemote {
        url: "--upload-pack=x".to_owned(),
        ..remote.clone()
    };
    let push = "push_branch(mirror, base, BRANCH, '--upload-pack=x', TOKEN, **tc)";
    pair.step(push, |_, _| mirror.push(&base, BRANCH, &option))
        .unwrap_err();
    let look = "remote_branch_sha(mirror, BRANCH, '--upload-pack=x', TOKEN, **tc)";
    pair.step(look, |_, _| mirror.remote_branch(BRANCH, &option))
        .unwrap_err();
    let away = ForgeRemote {
        url: text(&pair.ours.root.join("away")).to_owned(),
        ..remote
    };
    let look = "remote_branch_sha(mirror, BRANCH, str(root / 'away'), TOKEN, **tc)";
    pair.step(look, |_, _| mirror.remote_branch(BRANCH, &away))
        .unwrap_err();
    let diff = "diff_commits(mirror, base, '1' * 40, **tc)";
    pair.step(diff, |_, _| mirror.diff(&base, &unknown))
        .unwrap_err();
    let set = "sync_mirror_branch(mirror, BRANCH, '1' * 40, **tc)";
    pair.step(set, |_, _| mirror.set_branch(BRANCH, Some(&unknown)))
        .unwrap_err();
    let checkout = "create_tier1_checkout(mirror, '1' * 40, root / 'gone', None, locks, **tc)";
    let ours =
        |world: &World, _: &Scratch| mirror.checkout(&unknown, &world.root.join("gone"), None);
    pair.step(checkout, ours).unwrap_err();

    // Something else has the name of the mirror.
    pair.both(|world| {
        let mirror = world.home.mirror(&world.repo.repo_id);
        fs::remove_file(mirror.join("HEAD")).unwrap();
    });
    pair.step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap_err();
    pair.both(|world| drop(git(&world.owner(), &["config", "remote.origin.url", "-x"])));
    pair.step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap_err();
    pair.both(|world| drop(git(&world.owner(), &["remote", "remove", "origin"])));
    pair.step(FETCH, |world, _| world.try_fetch("main"))
        .unwrap_err();
}

/// The answer without the words of Git itself, which each version of Git picks for itself.
fn without_words_of_git(mut answer: Value) -> Value {
    if let Some(Value::String(error)) = answer.get_mut("error")
        && let Some((command, end)) = error.split_once(" failed")
        && let Some((how, said)) = end.split_once(": ")
    {
        assert!(!said.trim().is_empty(), "{error}");
        *error = format!("{command} failed{how}: $WORDS_OF_GIT");
    }
    answer
}
