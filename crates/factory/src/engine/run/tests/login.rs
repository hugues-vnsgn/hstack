use serde_json::{Value, json};

use crate::engine::run::tests::rig::{APP, GOOD, HALF, Repo, Rig};
use crate::engine::run::tests::workers::{Builder, Review, Verifier, edit};
use crate::git::testing::git;
use crate::types::{
    AttemptRole, BuilderEnd, DriverName, GateName, RunRecord, RunState, Vendor, VerifierEnd,
};

/// Claude builds and reviews, and `claude` in the toolchain renews its login or fails to.
pub(super) fn rig_with_renewal(renews: bool) -> Option<Rig> {
    let rig = Rig::new()?;
    rig.configure(&Repo::of_one_vendor());
    let end = if renews {
        ""
    } else {
        "echo 'not logged in' >&2; exit 1\n"
    };
    rig.tool("claude", &format!("cat > prompt\n{end}"));
    Some(rig)
}

/// Each start of a worker and each renewal, in their order.
fn roles(rig: &Rig, run: &RunRecord) -> Vec<Value> {
    let mut starts = rig.attempts(run).into_iter().map(|attempt| attempt.role);
    let mut roles = vec![json!(starts.next())];
    for detail in rig.details(run, GateName::Login) {
        roles.push(detail["passed"].clone());
    }
    roles.extend(starts.map(|role| json!(role)));
    roles
}

fn refused() -> Review {
    Review::of(VerifierEnd::LoginRefused)
}

fn claude() -> Verifier<'static> {
    Verifier::of(DriverName::Claude, Vendor::Anthropic)
}

#[test]
fn a_worker_gets_one_renewal_until_the_run_starts_again() {
    let Some(rig) = rig_with_renewal(true) else {
        return;
    };
    let refused = edit(&[HALF]).ends(BuilderEnd::LoginRefused);
    let builder = Builder::new().edits(refused.clone()).edits(refused.clone());
    let run = rig.run(&builder, &claude());
    assert_eq!(run.state, RunState::BlockedBuilderQuota);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("builder blocked: stub builder blocked (just after a renewal)")
    );
    assert_eq!(
        roles(&rig, &run),
        [json!("builder"), json!(true), json!("builder")]
    );

    let builder = Builder::new().edits(refused).edits(edit(&[GOOD]));
    let run = rig
        .resume(&run.run_id, &builder, &claude().says(Review::pass()))
        .unwrap();
    assert_eq!(run.state, RunState::Verified);
    assert_eq!(rig.details(&run, GateName::Login).len(), 2);
    let roles: Vec<_> = rig
        .attempts(&run)
        .iter()
        .map(|attempt| attempt.role)
        .collect();
    let builder = AttemptRole::Builder;
    assert_eq!(
        roles,
        [builder, builder, builder, builder, AttemptRole::Verifier]
    );
}

#[test]
fn a_login_that_ends_twice_in_a_run_is_renewed_twice() {
    let Some(rig) = rig_with_renewal(true) else {
        return;
    };
    let builder = Builder::new()
        .edits(edit(&[]).ends(BuilderEnd::LoginRefused))
        .edits(edit(&[GOOD]));
    let verifier = claude().says(refused()).says(Review::pass());
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, RunState::Verified);
    let renewals = rig.results(&run, GateName::Login);
    let passed = json!({"gate": "login", "passed": true, "reason": null});
    assert_eq!(renewals, [(None, passed.clone()), (run.head_sha, passed)]);
    // The reviewer whose login was gone gave no verdict, and its start costs no fix round.
    assert_eq!(run.fix_rounds_used, 0);
    assert_eq!(verifier.asked.borrow().len(), 2);
}

/// The builder in between worked with the new login. It only lacked a tool.
#[test]
fn a_builder_that_lacked_a_tool_after_a_renewal_allows_the_next_renewal() {
    let Some(rig) = rig_with_renewal(true) else {
        return;
    };
    let refused = || edit(&[]).ends(BuilderEnd::LoginRefused);
    let builder = Builder::new()
        .edits(refused())
        .edits(edit(&[]).denied(&["Bash"]))
        .edits(refused())
        .edits(edit(&[GOOD]));
    let run = rig.run(&builder, &claude().says(Review::pass()));
    assert_eq!(run.state, RunState::Verified);
    assert_eq!(rig.details(&run, GateName::Login).len(), 2);
}

#[test]
fn a_renewal_that_fails_ends_the_reason_of_the_worker() {
    let Some(rig) = rig_with_renewal(false) else {
        return;
    };
    let builder = Builder::new().edits(edit(&[]).ends(BuilderEnd::LoginRefused));
    let run = rig.run(&builder, &claude());
    assert_eq!(run.state, RunState::BlockedBuilderQuota);
    let detail = rig.details(&run, GateName::Login).remove(0);
    assert_eq!(detail["passed"], false);
    let failure = detail["reason"].as_str().unwrap();
    assert!(failure.contains("not logged in"), "{failure}");
    let reason =
        format!("builder blocked: stub builder blocked (the renewal failed too: {failure})");
    assert_eq!(run.block_reason, Some(reason));

    let builder = Builder::new().edits(edit(&[GOOD]));
    let run = rig.run(&builder, &claude().says(refused()));
    assert_eq!(run.state, RunState::BlockedVerifierUnavailable);
    let reason = format!("stub verifier blocked (the renewal failed too: {failure})");
    assert_eq!(
        run.block_reason,
        Some(format!("verifier blocked: {reason}"))
    );
    let review = rig.details(&run, GateName::Tier3).remove(0);
    assert_eq!(review["reason"], reason);
}

/// Its edits cannot be saved, so none of them may stay in the clone.
#[test]
fn the_builder_after_a_renewal_starts_clean() {
    let Some(rig) = rig_with_renewal(true) else {
        return;
    };
    let builder = Builder::new()
        .acts(|request| {
            git(request.cwd, &["init", "-q", "nested"]);
            Ok(edit(&[HALF]).ends(BuilderEnd::LoginRefused).make(request))
        })
        .acts(|request| {
            assert!(!request.cwd.join("nested").exists());
            let app = std::fs::read_to_string(request.cwd.join(APP)).unwrap();
            assert_eq!(app, "hello\n");
            Ok(edit(&[GOOD]).make(request))
        });
    let run = rig.run(&builder, &claude().says(Review::pass()));
    assert_eq!(run.state, RunState::Verified);
    let saved = rig.details(&run, GateName::UnfinishedWork);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["passed"], false);
}
