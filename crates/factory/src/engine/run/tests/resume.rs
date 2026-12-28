//! What a run keeps from its start, and what a resume reads again.

use std::fs;

use serde_json::{Value, json};

use crate::drivers::DriverError;
use crate::engine::override_verifier;
use crate::engine::run::tests::rig::{APP, File, GOOD, HALF, Item, Repo, Rig, argv};
use crate::engine::run::tests::workers::{Builder, Review, Verifier, edit};
use crate::types::{
    BuilderEnd, Concern, DriverName, EventKind, GateName, RunRecord, RunState, Vendor, VerifierEnd,
};

fn good() -> Builder<'static> {
    Builder::new().edits(edit(&[GOOD]))
}

fn no_answer() -> Verifier<'static> {
    Verifier::new().says(Review::of(VerifierEnd::TimedOut))
}

fn claude() -> Verifier<'static> {
    Verifier::of(DriverName::Claude, Vendor::Anthropic)
}

impl Rig {
    /// The owner accepts the commit of the run. Gives the text of the pull request.
    fn accept(&self, run: &RunRecord, reason: &str) -> String {
        let (commit, said) = (run.head_sha.as_ref().unwrap(), reason.parse().unwrap());
        let accepted = override_verifier(&self.home, &run.run_id, commit, &said).unwrap();
        assert_eq!(accepted.state, RunState::Verified);
        assert_eq!(accepted.override_sha, run.head_sha);
        let told = self.events(run).split_off(self.events(run).len() - 2);
        let told = told.into_iter().map(|event| {
            assert_eq!(event.head_sha, run.head_sha);
            (event.kind, event.to_state, Value::from(event.detail))
        });
        let (reason, state) = (json!({"reason": reason}), Some(RunState::Verified));
        let mut moved = reason.clone();
        moved["override_sha"] = json!(commit);
        assert_eq!(
            told.collect::<Vec<_>>(),
            [
                (EventKind::Override, None, reason),
                (EventKind::Transition, state, moved)
            ]
        );
        self.draft(run).unwrap()
    }
}

/// A PASS by the vendor that built the change is advice only, and each text has to say so.
#[test]
fn a_resumed_run_of_one_vendor_keeps_its_label_in_the_feedback_and_the_override() {
    let Some(rig) = Rig::new() else { return };
    rig.configure(&Repo::of_one_vendor());
    let builder = Builder::new()
        .edits(edit(&[HALF]))
        .acts(|_| Err(DriverError::Refused("the tool is gone".to_owned())));
    let verifier = claude().says(Review::fail());
    rig.try_run(&Item::default(), &builder, &verifier)
        .unwrap_err();
    let run = rig.last_run();
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Executing, 1));

    let (builder, verifier) = (good(), claude().says(Review::of(VerifierEnd::Blocked)));
    let blocked = rig.resume(&run.run_id, &builder, &verifier).unwrap();
    assert_eq!(blocked.state, RunState::BlockedVerifierUnavailable);
    let brief = &builder.briefs()[0];
    assert!(
        brief.contains("The same-vendor review returned FAIL on `"),
        "{brief}"
    );
    let draft = rig.accept(&blocked, "I read it");
    let label = "- Tier 3 same-vendor review bypassed by human override at `";
    assert!(draft.contains(label), "{draft}");
    assert!(!draft.contains("cross-vendor"), "{draft}");
}

#[test]
fn a_run_keeps_the_vendors_that_it_started_with() {
    let Some(rig) = Rig::new() else { return };
    let blocked = rig.run(&good(), &no_answer());
    assert_eq!(blocked.state, RunState::BlockedVerifierUnavailable);
    let events = rig.events(&blocked);
    rig.configure(&Repo::of_one_vendor());
    let error = rig
        .resume(&blocked.run_id, &Builder::new(), &claude())
        .unwrap_err();
    let id = &blocked.run_id;
    assert_eq!(
        error.to_string(),
        format!(
            "run {id} started with builder and verifier vendors anthropic and google, but the repo \
             config now names anthropic and anthropic; restore its [drivers], or run `hstack close \
             {id}` and start a new run"
        )
    );
    assert_eq!((rig.last_run(), rig.events(&blocked)), (blocked, events));
}

#[test]
fn a_resume_asks_the_verifier_again_with_the_folder_that_was_missing() {
    let Some(rig) = Rig::new() else { return };
    rig.configure(&Repo::of_one_vendor());
    let verifier = claude()
        .says(Review::pass().could_not_check("Never log the token.", Concern::Secrets))
        .says(Review::pass());
    let blocked = rig.run(&good(), &verifier);
    assert_eq!(blocked.state, RunState::BlockedVerifierUnavailable);
    let crates = rig.root.join("crates");
    fs::create_dir(&crates).unwrap();
    rig.configure(&Repo {
        read_only_dirs: vec![crates.clone()],
        ..Repo::of_one_vendor()
    });
    let resumed = rig
        .resume(&blocked.run_id, &Builder::new(), &verifier)
        .unwrap();
    assert_eq!(resumed.state, RunState::Verified);
    let asked = verifier.asked.borrow();
    let folders: Vec<_> = asked
        .iter()
        .map(|asked| &asked.read_only_dirs[..])
        .collect();
    assert_eq!(folders, [&[][..], std::slice::from_ref(&crates)]);
    let named = format!("- `{}`", crates.display());
    assert!(asked[1].brief.contains(&named) && !asked[0].brief.contains(&named));
}

/// The lint is red on the base, and the spec allows it. The workers and the owner have to see it
/// also if another hStack than the one that checked the base goes on.
#[test]
fn a_later_command_knows_what_was_red_on_the_base() {
    let Some(rig) = Rig::new() else { return };
    const LINT: File = (
        "lint.sh",
        "! grep -q bad-lint src/app.txt || { echo unused rule; exit 1; }\n",
    );
    let command = "sh lint.sh";
    let with_lint = || Repo {
        tier1: vec![argv(&["sh", "check.sh"]), argv(&["sh", "lint.sh"])],
        ..Repo::default()
    };
    rig.push_upstream(LINT);
    rig.push_upstream((APP, "bad-lint\n"));
    rig.configure(&with_lint());
    let item = || Item {
        allowed_failing_base_commands: vec![command.to_owned()],
        ..Item::default()
    };
    let stops = || Builder::new().edits(edit(&[GOOD]).ends(BuilderEnd::QuotaExhausted));
    let count = |run: &RunRecord| {
        [GateName::BaselineTier1, GateName::HeadTier1].map(|gate| rig.results(run, gate).len())
    };
    let shown = |brief: &str| {
        assert!(
            brief.contains("### `sh lint.sh`") && brief.contains("unused rule"),
            "{brief}"
        );
    };
    let in_draft = |run: &RunRecord, draft: &str| {
        let (base, head) = (&run.base_sha, run.head_sha.as_ref().unwrap());
        let listed = format!("Listed Tier 1 command red on base `{base}`: `{command}`.");
        let passed = format!("Every Tier 1 command passed on head `{head}`.");
        assert!(
            draft.contains(&listed) && draft.contains(&passed),
            "{draft}"
        );
    };

    let run = rig.try_run(&item(), &stops(), &Verifier::new()).unwrap();
    assert_eq!(run.state, RunState::BlockedBuilderQuota);
    let (builder, verifier) = (good(), no_answer());
    let blocked = rig.resume(&run.run_id, &builder, &verifier).unwrap();
    assert_eq!(blocked.state, RunState::BlockedVerifierUnavailable);
    shown(&builder.briefs()[0]);
    shown(&verifier.briefs()[0]);
    let verifier = Verifier::passes();
    let verified = rig.resume(&run.run_id, &Builder::new(), &verifier).unwrap();
    assert_eq!(verified.state, RunState::Verified);
    shown(&verifier.briefs()[0]);
    in_draft(&verified, &rig.draft(&run).unwrap());
    // What is on record is not run again.
    assert_eq!(count(&run), [1, 1]);

    let blocked = rig.try_run(&item(), &good(), &no_answer()).unwrap();
    in_draft(&blocked, &rig.accept(&blocked, "I read it"));

    // A kill before the base was checked. Nothing is on record then.
    let run = rig.try_run(&item(), &stops(), &Verifier::new()).unwrap();
    rig.rewind(&run, 1, 0);
    assert_eq!(rig.last_run().state, RunState::BaselineChecking);
    let resumed = rig
        .resume(&run.run_id, &good(), &Verifier::passes())
        .unwrap();
    assert_eq!((resumed.state, count(&run)), (RunState::Verified, [1, 1]));

    // The state says that the base was checked, and no event says that it may go on.
    let stopped = rig.try_run(&item(), &stops(), &Verifier::new()).unwrap();
    let blocked = rig.try_run(&item(), &good(), &no_answer()).unwrap();
    let db = rusqlite::Connection::open(rig.ledger().path()).unwrap();
    let changed = db.execute(
        "UPDATE events SET detail_json = json_set(detail_json, '$.passed', json('false'))
            WHERE json_extract(detail_json, '$.gate') = 'baseline_tier1'",
        [],
    );
    assert_eq!(changed.unwrap(), rig.ledger().runs().unwrap().len());
    let missing = |run: &RunRecord| {
        let (id, base) = (&run.run_id, &run.base_sha);
        format!("run {id} has no recorded passing baseline_tier1 event for {base}")
    };
    let resume = |run: &RunRecord| {
        let error = rig.resume(&run.run_id, &Builder::new(), &Verifier::new());
        error.unwrap_err().to_string()
    };
    assert_eq!(resume(&stopped), missing(&stopped));
    let (head, reason) = (
        blocked.head_sha.as_ref().unwrap(),
        "I read it".parse().unwrap(),
    );
    let error = override_verifier(&rig.home, &blocked.run_id, head, &reason).unwrap_err();
    assert_eq!(error.to_string(), missing(&blocked));

    rig.configure(&Repo::default());
    let error = resume(&stopped);
    assert!(
        error.contains(command) && error != missing(&stopped),
        "{error}"
    );
    let runs = rig.ledger().runs().unwrap();
    assert!(runs.contains(&stopped) && runs.contains(&blocked));
}

/// The last review gave no list of its own, so the one before it counts.
#[test]
fn the_draft_of_an_override_shows_the_reason_and_the_unchecked_rules() {
    let Some(rig) = Rig::new() else { return };
    let unsure = Review::pass().could_not_check("Never log the token.", Concern::Secrets);
    let blocked = rig.run(&good(), &Verifier::new().says(unsure));
    let again = rig
        .resume(&blocked.run_id, &Builder::new(), &no_answer())
        .unwrap();
    assert_eq!(again.state, RunState::BlockedVerifierUnavailable);
    let draft = rig.accept(&blocked, "read the log by hand");
    let lines: Vec<_> = draft.lines().collect();
    let [.., reason, rule] = lines[..] else {
        panic!("{draft}")
    };
    assert!(reason.ends_with("read the log by hand."), "{reason}");
    assert_eq!(
        rule,
        "  - unchecked [secrets] Never log the token. (the source is not readable)"
    );
}

/// The owner read one commit that was made for one spec. Another one of either is a mistake.
#[test]
fn no_later_command_takes_another_commit_or_another_spec() {
    let Some(rig) = Rig::new() else { return };
    let blocked = rig.run(&good(), &no_answer());
    let (id, head) = (&blocked.run_id, blocked.head_sha.as_ref().unwrap());
    let accept = |commit| {
        let reason = "I read it".parse().unwrap();
        let error = override_verifier(&rig.home, id, commit, &reason);
        error.unwrap_err().to_string()
    };
    let base = &blocked.base_sha;
    let expected = format!("--sha {base} does not match run {id} head_sha {head}");
    assert_eq!(accept(base), expected);

    let spec = fs::read_to_string(&blocked.spec_path).unwrap();
    fs::write(&blocked.spec_path, format!("{spec}\nGreet the moon too.\n")).unwrap();
    let expected = format!(
        "spec {} changed since run {id} started (expected {}, got ",
        blocked.spec_path, blocked.spec_sha256
    );
    let resumed = rig.resume(id, &Builder::new(), &Verifier::new());
    for error in [accept(head), resumed.unwrap_err().to_string()] {
        assert!(error.starts_with(&expected), "{error}");
    }
    assert_eq!(rig.last_run(), blocked);
    fs::write(&blocked.spec_path, spec).unwrap();
    rig.accept(&blocked, "I read it");
}
