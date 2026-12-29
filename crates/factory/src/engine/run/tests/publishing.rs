//! From VERIFIED to MERGED. Each write to GitHub happens once, for the commit that the owner named,
//! and the ledger knows of it before it begins and once its end is known.

use std::env;
use std::time::Duration;

use serde_json::{Value, json};

use crate::engine::github::PendingWrite;
use crate::engine::merge::merge_with;
use crate::engine::run::tests::rig::{GOOD, PR_URL, Rig, TOKEN};
use crate::engine::run::tests::workers::{Builder, Review, Verifier, edit};
use crate::engine::{EngineError, merge_verified_run, override_verifier, publish_verified_run};
use crate::forge::ForgeError;
use crate::git::testing::git;
use crate::os::fs::FsError;
use crate::os::stop::{self, StopSignal, Stopped};
use crate::os::testing::{Signal, another_hstack, send, soon, write_program};
use crate::store::NewAttempt;
use crate::store::testing::go_back_to_version_4;
use crate::types::{
    AttemptRole, AttemptStatus, CommitId, DriverName, EffortLevel, EventKind, PendingAction,
    Progress, PullRequest, RulesStamp, RunRecord, RunState, VerifierEnd, WorkerConfig,
};

/// Ends the call with these words after GitHub did what it was asked, or before.
fn lost(words: &str, is_done: bool) -> String {
    let at_the_end = if is_done { "trap '" } else { "" };
    let end = if is_done { "' EXIT" } else { "" };
    format!(
        "case \"$said\" in *'{words}'*) {at_the_end}echo \"HTTP 502 for {TOKEN} beside \
         ghp_Heron0123456789abcdef\" >&2; exit 1{end};; esac\n"
    )
}

impl Rig {
    pub(super) fn verified(&self) -> RunRecord {
        let run = self.run(&Builder::new().edits(edit(&[GOOD])), &Verifier::passes());
        assert_eq!(run.state, RunState::Verified);
        self.calls(&run.run_id);
        run
    }

    pub(super) fn opened(&self) -> RunRecord {
        let run = self.verified();
        self.publish(&run).unwrap();
        self.calls(&run.run_id);
        self.now(&run)
    }

    pub(super) fn publish(&self, run: &RunRecord) -> Result<PullRequest, EngineError> {
        publish_verified_run(&self.home, &run.run_id, head(run))
    }

    pub(super) fn merge(&self, run: &RunRecord) -> Result<PullRequest, EngineError> {
        merge_with(&self.home, &run.run_id, head(run), Duration::ZERO)
    }

    pub(super) fn go_on(&self, run: &RunRecord) -> Result<RunRecord, EngineError> {
        self.resume(&run.run_id, &Builder::new(), &Verifier::new())
    }

    pub(super) fn now(&self, run: &RunRecord) -> RunRecord {
        self.ledger().run(&run.run_id).unwrap()
    }

    /// Leaves a run as a kill in the middle of a write would.
    pub(super) fn begin(&self, run: &RunRecord, action: PendingAction) {
        let detail = serde_json::Map::new();
        let ledger = self.ledger();
        ledger
            .set_pending_action(&run.run_id, action, head(run), detail)
            .unwrap();
    }

    /// What the last event of the run says.
    pub(super) fn last_told(&self, run: &RunRecord) -> (EventKind, Value) {
        let event = self.events(run).pop().unwrap();
        assert_eq!(event.head_sha, self.now(run).head_sha);
        (event.kind, event.detail.into())
    }

    /// The calls that change something on GitHub.
    pub(super) fn writes(&self, run: &RunRecord) -> Vec<String> {
        let calls = self.calls(&run.run_id).into_iter().map(|call| call.what);
        calls
            .filter(|what| ["git push", "gh pr create", "gh pr merge"].contains(&what.as_str()))
            .collect()
    }

    pub(super) fn branch_of(&self, run: &RunRecord, commit: Option<&CommitId>) {
        let branch = format!("refs/heads/{}", run.branch_name);
        let origin = self.root.join("origin.git");
        match commit {
            Some(commit) => git(&origin, &["update-ref", &branch, commit.as_str()]),
            None => git(&origin, &["update-ref", "-d", &branch]),
        };
    }

    /// Another run of the same commit that waits for nothing.
    pub(super) fn again(&self, run: &RunRecord) {
        let db = rusqlite::Connection::open(self.ledger().path()).unwrap();
        let changed = db.execute(
            "UPDATE runs SET state = 'VERIFIED', pending_action = NULL, block_reason = NULL,
                pr_number = NULL, pr_url = NULL WHERE run_id = ?1",
            [run.run_id.as_str()],
        );
        assert_eq!(changed.unwrap(), 1);
        self.branch_of(run, None);
        let _ = std::fs::remove_file(self.root.join("github/pr.json"));
        self.trouble("");
        self.calls(&run.run_id);
    }

    pub(super) fn open_again(&self, run: &RunRecord) {
        self.again(run);
        self.publish(run).unwrap();
        self.calls(&run.run_id);
    }
}

pub(super) fn head(run: &RunRecord) -> &CommitId {
    run.head_sha.as_ref().unwrap()
}

pub(super) fn is_unknown(error: &EngineError) -> bool {
    matches!(error, EngineError::Forge(ForgeError::Unknown(_)))
}

#[test]
fn a_run_that_0_11_1_verified_or_opened_moves_over_and_is_published_and_merged() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    assert_eq!(run.progress, Some(Progress::BuildFeature));
    let moves_over = |state: RunState| {
        let ledger = rig.ledger();
        go_back_to_version_4(&ledger.path());
        let moved = rig.now(&run);
        assert_eq!((moved.state, &moved.progress), (state, &None));
        let attempts = ledger.attempts(&run.run_id).unwrap();
        assert_eq!(attempts.len(), 3);
        assert!(attempts.iter().all(|attempt| attempt.rules.is_none()));
        moved
    };
    let verified = moves_over(RunState::Verified);
    rig.publish(&verified).unwrap();
    let opened = moves_over(RunState::PrOpened);
    assert_eq!(opened.pr_url.as_deref(), Some(PR_URL));
    rig.merge(&opened).unwrap();
    assert_eq!(rig.now(&run).state, RunState::Merged);
}

/// A kill at any call must leave a ledger that says what was begun.
#[test]
fn the_ledger_knows_of_each_write_before_it_begins_and_after_it_ends() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let before = rig.events(&run).len();
    let pr = rig.publish(&run).unwrap();
    assert_eq!((pr.number, pr.url.as_str()), (42, PR_URL));
    assert_eq!(
        (&pr.head_sha, &pr.branch_name),
        (head(&run), &run.branch_name)
    );
    let mut calls = rig.calls(&run.run_id);
    rig.merge(&run).unwrap();
    calls.extend(rig.calls(&run.run_id));

    let (push, create, merge) = (
        Some(PendingAction::Push),
        Some(PendingAction::PrCreate),
        Some(PendingAction::PrMerge),
    );
    let seen: Vec<_> = calls
        .iter()
        .map(|call| (&*call.what, call.run.state, call.run.pending_action))
        .collect();
    assert_eq!(
        seen,
        [
            ("git push", RunState::Verified, push),
            ("gh pr create", RunState::Verified, create),
            ("gh pr view", RunState::PrOpened, None),
            ("gh pr checks", RunState::PrOpened, None),
            ("gh pr merge", RunState::PrOpened, merge),
            ("gh pr view", RunState::PrOpened, merge),
        ]
    );
    for call in calls
        .iter()
        .filter(|call| call.run.pending_action.is_some())
    {
        assert_eq!(
            call.last_event.kind,
            EventKind::SafeOutputIntent,
            "{}",
            call.said
        );
        assert!(!call.said.contains(TOKEN));
    }
    let commit = head(&run);
    assert!(
        calls[0]
            .said
            .contains(&format!("{commit}:refs/heads/{}", run.branch_name))
    );
    assert!(
        calls[4]
            .said
            .ends_with(&format!("--squash --match-head-commit={commit}"))
    );

    let view = format!(
        "gh pr view {PR_URL} --json=number,url,state,headRefOid,baseRefName,isCrossRepository"
    );
    assert_eq!([&calls[2].said, &calls[5].said], [&view, &view]);

    use EventKind::{SafeOutputDone, SafeOutputIntent, Transition};
    let branch = &run.branch_name;
    let told: Vec<_> = rig.events(&run).into_iter().skip(before).collect();
    assert!(told.iter().all(|event| event.head_sha == run.head_sha));
    let told = told
        .into_iter()
        .map(|event| (event.kind, Value::from(event.detail)));
    assert_eq!(
        told.collect::<Vec<_>>(),
        [
            (
                SafeOutputIntent,
                json!({"branch": branch, "action": "push"})
            ),
            (SafeOutputDone, json!({"branch": branch, "action": "push"})),
            (
                SafeOutputIntent,
                json!({"branch": branch, "action": "pr_create"})
            ),
            (
                SafeOutputDone,
                json!({"pr_number": 42, "pr_url": PR_URL, "branch_name": branch, "action": "pr_create"})
            ),
            (Transition, json!({})),
            (
                SafeOutputIntent,
                json!({"pr_number": 42, "pr_url": PR_URL, "action": "pr_merge"})
            ),
            (
                SafeOutputDone,
                json!({"pr_number": 42, "pr_url": PR_URL, "branch_name": branch, "action": "pr_merge"})
            ),
            (Transition, json!({})),
        ]
    );
    let done = rig.now(&run);
    assert_eq!((done.state, done.pr_number), (RunState::Merged, Some(42)));
    assert_eq!(rig.pr_state().as_deref(), Some("MERGED"));
    assert_eq!(rig.go_on(&run).unwrap(), done);
    assert_eq!(rig.writes(&run), Vec::<String>::new());
}

#[test]
fn a_run_goes_out_only_at_the_commit_that_the_owner_names() {
    let Some(rig) = Rig::new() else { return };
    let failed = rig.run(&Builder::new().edits(edit(&[])), &Verifier::new());
    let error = publish_verified_run(&rig.home, &failed.run_id, &failed.base_sha).unwrap_err();
    assert!(
        error.to_string().contains("is FAILED_WORKER, not VERIFIED"),
        "{error}"
    );

    let run = rig.verified();
    let (id, base, home) = (&run.run_id, &run.base_sha, &rig.home);
    let other = format!(
        "--sha {base} does not match run {id} head_sha {}",
        head(&run)
    );
    let error = publish_verified_run(home, id, base).unwrap_err();
    assert_eq!(error.to_string(), other);
    let error = rig.merge(&run).unwrap_err().to_string();
    assert_eq!(
        error,
        format!("run {id} is VERIFIED, not PR_OPENED; refusing to merge")
    );

    rig.publish(&run).unwrap();
    assert_eq!(
        merge_verified_run(home, id, base).unwrap_err().to_string(),
        other
    );
    let error = rig.publish(&run).unwrap_err().to_string();
    assert!(error.contains("is PR_OPENED, not VERIFIED"), "{error}");
    assert_eq!(rig.writes(&run), ["git push", "gh pr create"]);
    assert_eq!(rig.now(&run).state, RunState::PrOpened);
    let main = format!("main {base}");
    let own = format!("{} {}", run.branch_name, head(&run));
    assert_eq!(rig.branches(), [own, main]);
}

/// The owner accepts a commit and not a run, and so does a verifier.
#[test]
fn only_a_commit_that_someone_accepted_is_merged() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    let db = rusqlite::Connection::open(rig.ledger().path()).unwrap();
    let verdict = |verdict: &str| {
        let change = "UPDATE attempts SET verdict = ?1 WHERE run_id = ?2 AND role = 'verifier'";
        db.execute(change, [verdict, run.run_id.as_str()]).unwrap();
    };
    let overridden = |commit: &CommitId| {
        let change = "UPDATE runs SET override_sha = ?1 WHERE run_id = ?2";
        db.execute(change, [commit.as_str(), run.run_id.as_str()])
            .unwrap();
    };
    verdict("FAIL");
    let refused = format!(
        "run {} has no passing Tier-3 verdict or human override for {}",
        run.run_id,
        head(&run)
    );
    assert_eq!(rig.merge(&run).unwrap_err().to_string(), refused);
    overridden(&run.base_sha);
    assert_eq!(rig.merge(&run).unwrap_err().to_string(), refused);
    assert_eq!(rig.calls(&run.run_id).len(), 0);
    overridden(head(&run));
    rig.merge(&run).unwrap();
    assert_eq!(rig.now(&run).state, RunState::Merged);
}

#[test]
fn only_a_resume_goes_on_while_a_write_is_pending() {
    let Some(rig) = Rig::new() else { return };
    let blocked = rig.run(
        &Builder::new().edits(edit(&[GOOD])),
        &Verifier::new().says(Review::of(VerifierEnd::Failed)),
    );
    let run = rig.verified();
    let reason = "I read it".parse().unwrap();
    for action in [
        PendingAction::Push,
        PendingAction::PrCreate,
        PendingAction::PrMerge,
    ] {
        for run in [&blocked, &run] {
            rig.begin(run, action);
        }
        let before = [rig.events(&blocked), rig.events(&run)];
        let id = &run.run_id;
        let expected =
            |id| format!("run {id} has pending action {action}; run `hstack resume {id}`");
        assert_eq!(rig.publish(&run).unwrap_err().to_string(), expected(id));
        assert_eq!(rig.merge(&run).unwrap_err().to_string(), expected(id));
        let id = &blocked.run_id;
        let error = override_verifier(&rig.home, id, head(&blocked), &reason).unwrap_err();
        assert_eq!(error.to_string(), expected(id));
        assert_eq!([rig.events(&blocked), rig.events(&run)], before);
        let db = rusqlite::Connection::open(rig.ledger().path()).unwrap();
        db.execute("UPDATE runs SET pending_action = NULL", [])
            .unwrap();
    }
    assert_eq!(rig.calls(&run.run_id).len(), 0);
}

/// `gh` breaks between two steps, so the system cannot start it and GitHub was not asked.
#[test]
fn a_write_that_never_began_is_pending_no_more() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let gh = rig.toolchain().join("gh");
    let whole = std::fs::read_to_string(&gh).unwrap();
    let breaks_after = |words: &str| {
        let broken = rig.root.join("broken");
        write_program(&broken, "#!/no/such/program\n");
        let (broken, gh) = (broken.display(), gh.display());
        rig.trouble(&format!(
            "case \"$said\" in *'{words}'*) trap \"cp '{broken}' '{gh}.new'; mv '{gh}.new' '{gh}'\" EXIT;; esac\n"
        ));
    };
    for (after, action, state) in [
        (" push ", "pr_create", RunState::Verified),
        ("pr checks", "pr_merge", RunState::PrOpened),
    ] {
        breaks_after(after);
        let error = match state {
            RunState::Verified => rig.publish(&run),
            _ => rig.merge(&run),
        };
        let error = error.unwrap_err();
        assert!(
            matches!(error, EngineError::Forge(ForgeError::Refused(_))),
            "{error:?}"
        );
        let now = rig.now(&run);
        assert_eq!((now.state, now.pending_action), (state, None));
        let (kind, detail) = rig.last_told(&run);
        assert_eq!(kind, EventKind::SafeOutputFailed);
        assert_eq!(
            detail,
            json!({"action": action, "error": error.to_string()})
        );
        write_program(&gh, &whole);
        rig.trouble("");
        if state == RunState::Verified {
            // The branch is on GitHub already. Nobody minds a second push of the same commit.
            rig.publish(&run).unwrap();
        }
    }
    rig.merge(&run).unwrap();
    assert_eq!(rig.now(&run).state, RunState::Merged);
}

/// Nobody can tell whether GitHub did it, so the next hStack has to ask. It writes only what is
/// not there.
#[test]
fn a_write_without_an_answer_is_pending_until_a_resume_has_asked() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    for (words, action, is_done, then) in [
        ("git push", "push", false, &["git push", "gh pr create"][..]),
        ("git push", "push", true, &["gh pr create"]),
        ("pr create", "pr_create", false, &["gh pr create"]),
        ("pr create", "pr_create", true, &[]),
        ("pr merge", "pr_merge", false, &[]),
        ("pr merge", "pr_merge", true, &[]),
    ] {
        let is_merge = action == "pr_merge";
        if is_merge {
            rig.open_again(&run);
        } else {
            rig.again(&run);
        }
        let words = words.replace("git push", " push ");
        rig.trouble(&lost(&words, is_done));
        let error = if is_merge {
            rig.merge(&run)
        } else {
            rig.publish(&run)
        };
        let error = error.unwrap_err();
        assert!(is_unknown(&error), "{error:?}");
        let now = rig.now(&run);
        assert_eq!(now.pending_action.unwrap().as_str(), action);
        let (kind, detail) = rig.last_told(&run);
        assert_eq!(
            (kind, &detail["action"]),
            (EventKind::SafeOutputFailed, &json!(action))
        );
        let shown = detail["error"].to_string();
        assert!(
            shown.contains("HTTP 502 for [REDACTED] beside [REDACTED]"),
            "{shown}"
        );
        // A second failure of the same kind changes nothing.
        rig.calls(&run.run_id);
        rig.trouble(
            &lost("pr list", false).replace("*'pr list'*", "*'pr list'*|*'pr view'*|*ls-remote*"),
        );
        assert!(rig.go_on(&run).is_err());
        assert_eq!(rig.now(&run).pending_action, now.pending_action);
        assert_eq!(rig.writes(&run), Vec::<String>::new());

        rig.trouble("");
        let resumed = rig.go_on(&run).unwrap();
        let state = if is_merge && is_done {
            RunState::Merged
        } else {
            RunState::PrOpened
        };
        assert_eq!(
            (resumed.state, resumed.pending_action),
            (state, None),
            "{action} {is_done}"
        );
        assert_eq!(
            (resumed.pr_number, resumed.pr_url.as_deref()),
            (Some(42), Some(PR_URL))
        );
        assert_eq!(rig.writes(&run), then, "{action} {is_done}");
        assert_eq!(resumed, rig.now(&run));
    }
}

/// The owner can point their checkout elsewhere in the meantime. The run was checked against the
/// repository that the mirror comes from, so its write belongs there.
#[test]
fn a_resume_asks_the_repository_that_the_write_went_to() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    rig.begin(&run, PendingAction::Push);
    let other = "https://github.com/acme/other.git";
    let owner = rig.root.join("owner");
    git(&owner, &["remote", "set-url", "origin", other]);
    assert_eq!(rig.go_on(&run).unwrap().state, RunState::PrOpened);
    let calls = rig.calls(&run.run_id);
    assert!(calls.iter().any(|call| call.what == "gh pr create"));
    for call in calls {
        assert!(call.said.contains("acme/widgets"), "{}", call.said);
    }
}

/// GitHub may have done it before the system refused the file, so only a resume can tell.
#[test]
fn a_file_that_fails_in_a_write_leaves_it_pending() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let ledger = rig.ledger();
    let action = PendingAction::PrCreate;
    let write = PendingWrite::begin(&ledger, &run, head(&run), action, json!({})).unwrap();
    let before = rig.events(&run);
    let refused = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    let error = write.attempt(|| Err::<(), _>(FsError::new("/x", refused()).into()));
    assert!(matches!(
        error,
        Err(EngineError::Forge(ForgeError::File(_)))
    ));
    assert_eq!(rig.now(&run).pending_action, Some(action));
    assert_eq!(rig.events(&run), before);
}

/// An hStack that publishes or merges the run of the test below until that stops it.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn writes_until_someone_stops_it() {
    let Some(root) = env::var_os("HSTACK_TEST_RIG") else {
        return;
    };
    let rig = Rig::at(root.into());
    stop::listen().unwrap();
    let run = rig.last_run();
    let done = match run.state {
        RunState::Verified if run.pending_action.is_none() => rig.publish(&run).map(drop),
        RunState::Verified => rig.go_on(&run).map(drop),
        _ => rig.merge(&run).map(drop),
    };
    let stopped = Stopped(StopSignal::Terminate);
    assert_eq!(Stopped::cause_of(&done.unwrap_err()), Some(stopped));
}

/// A stop is no answer of GitHub, so the write stays pending and no event speaks of a failure.
#[test]
fn a_stop_in_a_write_leaves_it_pending() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let is_merged = "grep -q MERGED \"$here/pr.json\"";
    for (words, when, action, state) in [
        (" push ", "true", "push", RunState::Verified),
        // The resume of the push gets as far as the pull request.
        ("pr create", "true", "pr_create", RunState::Verified),
        ("pr merge", "true", "pr_merge", RunState::PrOpened),
        ("pr view", is_merged, "pr_merge", RunState::PrOpened),
        ("pr checks", "true", "", RunState::PrOpened),
    ] {
        if state == RunState::PrOpened {
            rig.open_again(&run);
        }
        let hangs = rig.root.join("hangs");
        let _ = std::fs::remove_file(&hangs);
        rig.trouble(&format!(
            "case \"$said\" in *'{words}'*) if {when}; then touch '{}'; exec sleep 60; fi;; esac\n",
            hangs.display()
        ));
        let mut hstack = another_hstack(module_path!(), "writes_until_someone_stops_it")
            .env("HSTACK_TEST_RIG", &rig.root)
            .spawn()
            .unwrap();
        let is_there = soon(|| hangs.exists());
        send(Signal::TERM, &hstack);
        assert!(hstack.wait().unwrap().success() && is_there, "{words}");
        let now = rig.now(&run);
        assert_eq!(now.state, state);
        assert_eq!(now.pending_action.map_or("", PendingAction::as_str), action);
        let last = rig.last_told(&run).0;
        assert_ne!(last, EventKind::SafeOutputFailed, "{words}");
    }
}

#[test]
fn a_merge_needs_green_checks_and_says_which_are_not() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    let check = |name: &str, bucket: &str| json!({"name": name, "bucket": bucket});
    for (checks, named) in [
        (
            json!([check("lint", "pass"), check("test-macOS", "cancel")]),
            "'test-macOS' (cancel)",
        ),
        (
            json!([check("lint", "fail"), check("test", "pending")]),
            "'lint' (fail), 'test' (pending)",
        ),
        (json!([]), "an empty list of checks"),
    ] {
        rig.checks(checks);
        let error = rig.merge(&run).unwrap_err().to_string();
        assert!(error.contains(named), "{error}");
        assert_eq!(rig.now(&run), run);
        let (kind, detail) = rig.last_told(&run);
        assert_eq!(kind, EventKind::SafeOutputFailed);
        assert_eq!(detail, json!({"action": "pr_checks", "error": error}));
    }
    assert_eq!(rig.writes(&run), Vec::<String>::new());
    assert_eq!(rig.pr_state().as_deref(), Some("OPEN"));
    rig.checks(json!([check("docs", "skipping")]));
    rig.merge(&run).unwrap();
}

/// What people do to a pull request ends the run in the same state, whichever command sees it.
#[test]
fn a_run_follows_what_people_did_to_its_pull_request() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let (own, other) = (head(&run), &run.base_sha);
    let drift = format!("PR head commit is {other}, expected {own}; refusing due to drift");
    let closed = "PR #42 was closed without merging".to_owned();
    let into_release = format!(
        "PR #42 was merged into 'release', but run {} was checked against 'main', so nobody \
         checked this change against 'release'",
        run.run_id
    );
    let (drifted, aborted) = (RunState::BlockedPrDrifted, RunState::Aborted);
    let cases = [
        ("OPEN", other, "main", drifted, Some(&drift)),
        ("MERGED", other, "main", drifted, Some(&drift)),
        ("CLOSED", other, "main", drifted, Some(&drift)),
        ("OPEN", other, "release", drifted, Some(&drift)),
        ("MERGED", own, "release", drifted, Some(&into_release)),
        ("CLOSED", own, "release", aborted, Some(&closed)),
        ("CLOSED", own, "main", aborted, Some(&closed)),
        ("MERGED", own, "main", RunState::Merged, None),
    ];
    for (pr_state, commit, base, state, reason) in cases {
        for pending in [
            None,
            Some(PendingAction::PrMerge),
            Some(PendingAction::PrCreate),
            Some(PendingAction::Push),
        ] {
            rig.open_again(&run);
            if matches!(pending, Some(PendingAction::Push | PendingAction::PrCreate)) {
                rig.again(&run);
                rig.branch_of(&run, Some(own));
            }
            if let Some(action) = pending {
                rig.begin(&run, action);
            }
            rig.show_pr(pr_state, commit);
            rig.change_pr("baseRefName", json!(base));
            let resumed = rig.go_on(&run).unwrap();
            let seen = (
                resumed.state,
                resumed.pending_action,
                resumed.block_reason.as_ref(),
            );
            assert_eq!(seen, (state, None, reason), "{pr_state} {base} {pending:?}");
            assert_eq!(resumed.pr_number, Some(42));
            assert_eq!(rig.writes(&run), Vec::<String>::new());
        }
        rig.open_again(&run);
        rig.show_pr(pr_state, commit);
        rig.change_pr("baseRefName", json!(base));
        match rig.merge(&run) {
            Ok(pr) => {
                assert_eq!((state, pr.number), (RunState::Merged, 42));
                let told = rig.events(&run);
                let [.., done, _] = &told[..] else {
                    panic!("{told:?}")
                };
                let expected = json!({"action": "pr_merge", "pr_number": 42, "pr_url": PR_URL, "already_merged": true});
                assert_eq!(done.kind, EventKind::SafeOutputDone);
                assert_eq!(Value::from(done.detail.clone()), expected);
            }
            Err(error) => {
                assert_eq!(Some(&error.to_string()), reason);
                let is_drift = matches!(error, EngineError::Forge(ForgeError::Drifted { .. }));
                assert_eq!(is_drift, commit == other);
            }
        }
        let now = rig.now(&run);
        assert_eq!((now.state, now.block_reason.as_ref()), (state, reason));
        assert_eq!(rig.writes(&run), Vec::<String>::new());
    }
}

/// Someone else's commit on the branch of the run is not touched, and gets no pull request.
#[test]
fn a_resume_does_not_publish_what_someone_else_pushed() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    for (action, there, why) in [
        (
            PendingAction::Push,
            Some(&run.base_sha),
            "remote branch diverged",
        ),
        (
            PendingAction::PrCreate,
            Some(&run.base_sha),
            "remote branch missing or diverged before PR creation",
        ),
        (
            PendingAction::PrCreate,
            None,
            "remote branch missing or diverged before PR creation",
        ),
    ] {
        rig.again(&run);
        rig.branch_of(&run, there);
        rig.begin(&run, action);
        let error = rig.go_on(&run).unwrap_err().to_string();
        let (branch, commit) = (&run.branch_name, head(&run));
        let shown = there.map_or("None", CommitId::as_str);
        assert_eq!(
            error,
            format!("remote refs/heads/{branch} is {shown}, expected {commit}")
        );
        let now = rig.now(&run);
        assert_eq!((now.state, now.pending_action), (RunState::Verified, None));
        let (kind, detail) = rig.last_told(&run);
        let expected =
            json!({"remote_sha": there, "expected_sha": commit, "error": why, "action": action});
        assert_eq!((kind, detail), (EventKind::SafeOutputFailed, expected));
        assert_eq!(rig.writes(&run), Vec::<String>::new());
    }
}

/// The draft is read before the ledger says that the push is over. So nothing is lost without one.
#[test]
fn a_push_stays_pending_as_long_as_there_is_no_draft_to_go_on_with() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let path = rig.home.run(&run.run_id).join("pr-draft.json");
    let draft = std::fs::read(&path).unwrap();
    for (action, there) in [
        (PendingAction::Push, None),
        (PendingAction::Push, Some(head(&run))),
        (PendingAction::PrCreate, Some(head(&run))),
    ] {
        rig.again(&run);
        // The commit has to be on GitHub before a branch can name it.
        if there.is_some() {
            let refspec = format!("{}:refs/heads/{}", head(&run), run.branch_name);
            let origin = rig.root.join("origin.git");
            rig.git(&["push", "-q", origin.to_str().unwrap(), &refspec]);
        }
        rig.begin(&run, action);
        std::fs::remove_file(&path).unwrap();
        let error = rig.go_on(&run).unwrap_err().to_string();
        assert!(error.starts_with("no PR draft for run"), "{error}");
        assert_eq!(rig.now(&run).pending_action, Some(action));
        assert_eq!(rig.writes(&run), Vec::<String>::new());
        std::fs::write(&path, &draft).unwrap();
        assert_eq!(rig.go_on(&run).unwrap().state, RunState::PrOpened);
    }
}

/// A private path can also stand in the message of a commit, which goes out with the push.
#[test]
fn a_commit_with_a_private_path_in_its_message_is_never_pushed() {
    let Some(rig) = Rig::new() else { return };
    let mut run = rig.verified();
    let private = "Move /Users/somebody/private/probe";
    let (tree, base) = (format!("{}^{{tree}}", head(&run)), run.base_sha.as_str());
    let commit = rig.git(&["commit-tree", &tree, "-p", base, "-m", private]);
    rig.git(&[
        "update-ref",
        &format!("refs/heads/{}", run.branch_name),
        &commit,
    ]);
    let db = rusqlite::Connection::open(rig.ledger().path()).unwrap();
    db.execute("UPDATE runs SET head_sha = ?1", [&commit])
        .unwrap();
    run.head_sha = Some(commit.parse().unwrap());
    let expected = format!(
        "run {id} commit message holds a private path; refusing to publish. Run `hstack close \
         {id}`, fix the spec and start a new run",
        id = run.run_id
    );
    assert_eq!(rig.publish(&run).unwrap_err().to_string(), expected);
    // It was refused before anything began.
    let last = rig.events(&run).pop().unwrap();
    assert_eq!(last.to_state, Some(RunState::Verified));
    rig.begin(&run, PendingAction::Push);
    assert_eq!(rig.go_on(&run).unwrap_err().to_string(), expected);
    // The owner can close the run now.
    assert_eq!(rig.now(&run).pending_action, None);
    assert_eq!(rig.writes(&run), Vec::<String>::new());
    assert_eq!(rig.branches(), [format!("main {base}")]);
}

/// A command that is refused changes nothing, so it leaves that alone too.
#[test]
fn each_later_command_ends_the_attempt_that_a_killed_hstack_left() {
    let Some(rig) = Rig::new() else { return };
    let no_answer = Verifier::new().says(Review::of(VerifierEnd::TimedOut));
    let run = rig.run(&Builder::new().edits(edit(&[GOOD])), &no_answer);
    let (id, home, base) = (&run.run_id, &rig.home, &run.base_sha);
    let worker = WorkerConfig::new(
        AttemptRole::Verifier,
        DriverName::Agy,
        "gemini-4-neon",
        EffortLevel::High,
    );
    let leave = || {
        let attempt = NewAttempt {
            run_id: id,
            role: AttemptRole::Verifier,
            worker: worker.as_ref().unwrap(),
            head_sha: run.head_sha.as_ref(),
            artifact_dir: &rig.root.join("left"),
            rules: &RulesStamp::of_this_hstack(&"0".repeat(64)),
        };
        rig.ledger().start_attempt(&attempt).unwrap();
    };
    let last = || rig.attempts(&run).pop().unwrap().status();
    let reason = "I read it".parse().unwrap();
    let does = |command: &str, commit: &CommitId| match command {
        "override" => override_verifier(home, id, commit, &reason).map(drop),
        "publish" => publish_verified_run(home, id, commit).map(drop),
        _ => merge_verified_run(home, id, commit).map(drop),
    };
    for command in ["override", "publish", "merge"] {
        leave();
        does(command, base).unwrap_err();
        assert_eq!(last(), AttemptStatus::Running, "{command}");
        does(command, head(&run)).unwrap();
        assert_eq!(last(), AttemptStatus::Failed, "{command}");
    }
    leave();
    assert_eq!(rig.go_on(&run).unwrap().state, RunState::Merged);
    assert_eq!(last(), AttemptStatus::Failed);
}
