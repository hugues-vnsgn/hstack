use std::path::PathBuf;

use serde_json::json;
use sha2::{Digest, Sha256};

use crate::config::{hex_bytes, load_holdout_set};
use crate::engine::run::tests::rig::{File, GOOD, HALF, Item, Repo, Rig};
use crate::engine::run::tests::workers::{Builder, Review, Verifier, edit};
use crate::engine::{EngineError, override_verifier};
use crate::git::testing::write;
use crate::types::{BuilderEnd, GateName, RunRecord, RunState, VerifierEnd};

const SET: &str = "shout-empty";
const HIDDEN: &str = "tests/secret_case/xq_probe.sh";
const MARKER: &str = "HOLDOUT-MARKER-7f3a";
const CHECK: &str = r#"echo "HOLDOUT-MARKER-7f3a running"
grep -qx "hello world" src/app.txt || { echo "HOLDOUT-MARKER-7f3a wants the world" >&2; exit 1; }
"#;
const RIGHT: &str = "diff --git a/src/app.txt b/src/app.txt
--- a/src/app.txt
+++ b/src/app.txt
@@ -1,1 +1,1 @@
-hello
+hello world
";

fn with_set() -> Item {
    Item {
        hidden_sets: &[SET],
        ..Item::default()
    }
}

fn right_and_more(more: &str) -> String {
    let patch = RIGHT.replace("+1,1 @@", "+1,2 @@");
    format!("{patch}+{more}\n")
}

/// The patch of a greeting that the set must refuse.
fn wrong() -> String {
    RIGHT.replace("hello world", "hello half world")
}

fn folder(rig: &Rig) -> PathBuf {
    let set = SET.parse().unwrap();
    rig.home.holdout_set(&"widgets".parse().unwrap(), &set)
}

/// Writes a set whose reference patches are these.
fn make_set(rig: &Rig, patches: &[&str]) {
    let folder = folder(rig);
    write(&folder.join("files"), HIDDEN, CHECK);
    let manifest = format!("files = [\"{HIDDEN}\"]\ncommands = [[\"sh\", \"{HIDDEN}\"]]\n");
    write(&folder, "holdout.toml", manifest);
    for (name, patch) in ["reference.patch", "reference-2.patch"].iter().zip(patches) {
        write(&folder, name, patch);
    }
}

fn hash(rig: &Rig) -> String {
    let (repo, name) = ("widgets".parse().unwrap(), SET.parse().unwrap());
    load_holdout_set(&rig.home, &repo, &name).unwrap().sha256
}

fn builds(files: &[File]) -> Builder<'static> {
    let edits = files.iter().map(|file| edit(&[*file]));
    edits.fold(Builder::new(), Builder::edits)
}

fn passes(rig: &Rig) -> RunRecord {
    let run = rig
        .try_run(&with_set(), &builds(&[GOOD]), &Verifier::passes())
        .unwrap();
    assert_eq!(run.state, RunState::Verified, "{:?}", run.block_reason);
    run
}

/// How often the set has shown on the base that it can tell a good change.
fn own_checks(rig: &Rig, run: &RunRecord) -> usize {
    rig.results(run, GateName::HoldoutReference).len()
}

/// Neither the test nor what it printed is anywhere but in the set itself, and no worker hears of
/// the set.
fn assert_hidden(rig: &Rig, briefs: &[String]) {
    for text in [MARKER, "xq_probe"] {
        assert!(rig.traces(text).is_empty(), "{:?}", rig.traces(text));
        assert!(briefs.iter().all(|brief| !brief.contains(text)));
    }
    assert!(briefs.iter().all(|brief| !brief.contains(SET)));
}

#[test]
fn a_set_gets_the_variables_and_the_cached_home_folders_of_the_repo() {
    let Some(rig) = Rig::new() else { return };
    let install = Repo::default().install;
    rig.configure(&Repo {
        install: format!("{install}; mkdir -p \"$TOOL_HOME\"; echo cached > \"$TOOL_HOME/marker\""),
        setup: "cache_dirs = [\".toolhome\"]\nenv = {TOOL_HOME = \"{home}/.toolhome\"}",
        ..Repo::default()
    });
    make_set(&rig, &[]);
    let check = format!("test \"$(cat \"$TOOL_HOME/marker\")\" = cached && sh {HIDDEN}");
    let manifest = format!(
        "files = [\"{HIDDEN}\"]\ncommands = {}\n",
        json!([["sh", "-c", check]])
    );
    write(&folder(&rig), "holdout.toml", manifest);
    let run = passes(&rig);
    assert_eq!(
        rig.results(&run, GateName::Holdout),
        [(
            run.head_sha,
            json!({"gate": "holdout", "set": SET, "sha256": hash(&rig), "passed": true})
        )]
    );
}

#[test]
fn a_fix_round_without_a_change_tells_only_the_owner_which_set_is_red() {
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[]);
    let builder = builds(&[HALF]).edits(edit(&[]));
    let run = rig
        .try_run(&with_set(), &builder, &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedCircuitBreaker);
    let reason = format!("fix round produced no new commit (Holdout set {SET} is red)");
    assert_eq!(run.block_reason, Some(reason));
    let briefs = builder.briefs();
    let head = run.head_sha.unwrap();
    assert!(briefs[1].contains(&format!(
        "A hidden behavioral test set failed on `{head}`. Its tests and output are not shown."
    )));
    assert_hidden(&rig, &briefs);
}

#[test]
fn a_set_that_changes_during_a_run_stops_it_before_it_runs() {
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[RIGHT]);
    let pin = hash(&rig);
    for (path, text) in [
        (format!("files/{HIDDEN}"), "exit 0\n".to_owned()),
        ("reference.patch".to_owned(), wrong()),
    ] {
        make_set(&rig, &[RIGHT]);
        let builder = Builder::new().acts(|request| {
            write(&folder(&rig), &path, &text);
            Ok(edit(&[HALF]).make(request))
        });
        let error = rig
            .try_run(&with_set(), &builder, &Verifier::new())
            .unwrap_err();
        assert!(matches!(error, EngineError::Refused(_)));
        let run = rig.last_run();
        assert_eq!(
            error.to_string(),
            format!(
                "holdout set '{SET}' changed since run {} pinned it (expected {pin}, got {})",
                run.run_id,
                hash(&rig)
            )
        );
        assert_eq!(run.state, RunState::Tier1Checking);
        assert!(rig.results(&run, GateName::Holdout).is_empty());
    }
}

#[test]
fn a_run_that_goes_on_keeps_the_hash_from_its_start() {
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[]);
    let pin = hash(&rig);
    let first = builds(&[HALF]).edits(edit(&[GOOD]).ends(BuilderEnd::QuotaExhausted));
    let run = rig.try_run(&with_set(), &first, &Verifier::new()).unwrap();
    assert_eq!(
        (run.state, run.fix_rounds_used),
        (RunState::BlockedBuilderQuota, 1)
    );

    write(&folder(&rig).join("files"), HIDDEN, "exit 0\n");
    let fix = Builder::new().edits(edit(&[GOOD]));
    let error = rig.resume(&run.run_id, &fix, &Verifier::new()).unwrap_err();
    assert!(error.to_string().contains(&format!("expected {pin}")));
    assert_eq!(rig.last_run().state, RunState::Tier1Checking);
    assert!(fix.briefs()[0].contains("A hidden behavioral test set failed on `"));

    write(&folder(&rig).join("files"), HIDDEN, CHECK);
    let verifier = Verifier::passes();
    let run = rig.resume(&run.run_id, &Builder::new(), &verifier).unwrap();
    assert_eq!(run.state, RunState::Verified);
    let draft = rig.draft(&run).unwrap();
    assert!(
        draft.contains(&format!("(sha256 `{}`)", &pin[..12])),
        "{draft}"
    );
    let briefs = [first.briefs(), fix.briefs(), verifier.briefs()].concat();
    assert_hidden(&rig, &briefs);
}

#[test]
fn a_pass_of_a_set_counts_for_later_runs_until_the_set_or_the_base_changes() {
    let Some(rig) = Rig::new() else { return };
    let also_right = right_and_more("and more");
    make_set(&rig, &[RIGHT, &also_right]);
    let first = passes(&rig);
    let result = rig.results(&first, GateName::HoldoutReference);
    assert_eq!(
        result,
        [(
            Some(first.base_sha.clone()),
            json!({"gate": "holdout_reference", "passed": true,
                "summary": "base: red\nreference: green\nreference-2: green",
                "set": SET, "sha256": hash(&rig)})
        )]
    );
    let events = rig.events(&first);
    let began = &events[0].detail["holdouts_with_reference"];
    assert_eq!(*began, json!([SET]));
    assert_eq!(own_checks(&rig, &passes(&rig)), 0);

    write(
        &folder(&rig),
        "reference-2.patch",
        right_and_more("another"),
    );
    assert_eq!(own_checks(&rig, &passes(&rig)), 1);
    assert_eq!(own_checks(&rig, &passes(&rig)), 0);
    rig.push_upstream(("src/other.txt", "x\n"));
    assert_eq!(own_checks(&rig, &passes(&rig)), 1);
    assert_eq!(own_checks(&rig, &passes(&rig)), 0);

    // The set passes on this base without a change, so it can tell nothing.
    rig.push_upstream(GOOD);
    let run = rig
        .try_run(&with_set(), &Builder::new(), &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedBaseline);
}

#[test]
fn a_set_that_failed_its_own_check_is_checked_again() {
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[&wrong()]);
    for _ in 0..2 {
        let run = rig
            .try_run(&with_set(), &Builder::new(), &Verifier::new())
            .unwrap();
        assert_eq!(run.state, RunState::BlockedBaseline);
        assert_eq!(
            run.block_reason.as_deref(),
            Some(&*format!(
                "Holdout set {SET} failed its own check (base: red, reference: red). Fix \
                 the set, then run `hstack check-holdout widgets {SET}`"
            ))
        );
        let detail = rig.details(&run, GateName::HoldoutReference);
        assert_eq!(detail.len(), 1);
        assert_eq!(detail[0]["passed"], false);
    }
}

#[test]
fn the_hash_covers_each_patch_and_is_that_of_older_sets_without_one() {
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[]);
    let manifest = std::fs::read(folder(&rig).join("holdout.toml")).unwrap();
    let mut plain = Sha256::new();
    for part in [&manifest[..], HIDDEN.as_bytes(), CHECK.as_bytes()] {
        plain.update((part.len() as u64).to_be_bytes());
        plain.update(part);
    }
    let mut hashes = vec![hash(&rig)];
    assert_eq!(hashes[0], hex_bytes(&plain.finalize()));
    let also_right = right_and_more("and more");
    for patches in [
        [RIGHT].as_slice(),
        &[&wrong()],
        &[&wrong(), RIGHT],
        &[&wrong(), &also_right],
    ] {
        make_set(&rig, patches);
        hashes.push(hash(&rig));
    }
    hashes.sort();
    hashes.dedup();
    assert_eq!(hashes.len(), 5);
}

#[test]
fn a_set_outside_the_home_folder_of_the_user_is_refused() {
    let elsewhere = tempfile::tempdir().unwrap();
    let rig = Rig::at(crate::os::fs::resolve(elsewhere.path()));
    make_set(&rig, &[]);
    let (repo, name) = ("widgets".parse().unwrap(), SET.parse().unwrap());
    let error = load_holdout_set(&rig.home, &repo, &name).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("must live under the home directory"),
        "{error}"
    );
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[]);
    load_holdout_set(&rig.home, &repo, &name).unwrap();
}

/// Then no change can be judged by the set, so its patches do not run.
#[test]
fn a_set_whose_test_the_base_already_has_fails_its_own_check() {
    let Some(rig) = Rig::new() else { return };
    rig.push_upstream((HIDDEN, "exit 0\n"));
    make_set(&rig, &[RIGHT]);
    let run = rig
        .try_run(&with_set(), &Builder::new(), &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedBaseline);
    let detail = rig.details(&run, GateName::HoldoutReference).remove(0);
    assert_eq!(detail["summary"], "base: red\nreference: red");
}

#[test]
fn a_set_has_the_dependencies_of_the_repo() {
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[]);
    let check = format!("test -f node_modules/dep/index.txt && sh {HIDDEN}");
    let commands = json!([["sh", "-c", check]]);
    let manifest = format!("files = [\"{HIDDEN}\"]\ncommands = {commands}\n");
    write(&folder(&rig), "holdout.toml", manifest);
    passes(&rig);
}

/// The owner can stand in for the verifier, but not for a hidden test.
#[test]
fn an_override_needs_a_green_result_of_each_set_as_it_was() {
    let Some(rig) = Rig::new() else { return };
    make_set(&rig, &[]);
    let no_answer = Verifier::new().says(Review::of(VerifierEnd::TimedOut));
    let blocked = rig
        .try_run(&with_set(), &builds(&[GOOD]), &no_answer)
        .unwrap();
    assert_eq!(blocked.state, RunState::BlockedVerifierUnavailable);
    let head = blocked.head_sha.as_ref().unwrap();
    let accept = || {
        let reason = "I read it".parse().unwrap();
        override_verifier(&rig.home, &blocked.run_id, head, &reason)
    };
    let db = rusqlite::Connection::open(rig.ledger().path()).unwrap();
    let says = |field: &str, value: &str| {
        let changed = db.execute(
            "UPDATE events SET detail_json = json_set(detail_json, ?1, json(?2))
                WHERE json_extract(detail_json, '$.gate') = 'holdout'",
            [field, value],
        );
        assert_eq!(changed.unwrap(), 1);
    };
    let hash = json!(hash(&rig)).to_string();
    for (field, other, own) in [
        ("$.passed", "false", "true"),
        ("$.sha256", "\"another\"", &*hash),
        ("$.set", "\"another-set\"", "\"shout-empty\""),
    ] {
        says(field, other);
        let error = accept().unwrap_err().to_string();
        let expected = "has no passing holdout result for every pinned set at";
        assert!(error.contains(expected), "{error}");
        assert_eq!(rig.last_run(), blocked);
        says(field, own);
    }
    assert_eq!(accept().unwrap().state, RunState::Verified);
}
