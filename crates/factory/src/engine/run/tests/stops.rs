//! Someone stops hStack in a step that turns a failure into a result. The stop must not become one.

use std::env;

use crate::engine::run::tests::rig::{HALF, Item, Rig};
use crate::engine::run::tests::workers::{Builder, Verifier, edit};
use crate::os::stop::{self, StopSignal, Stopped};
use crate::os::testing::{Signal, another_hstack, send, soon};
use crate::types::{AttemptStatus, BuilderEnd, GateName, RunState};

fn builder() -> Builder<'static> {
    Builder::new().edits(edit(&[HALF]).ends(BuilderEnd::QuotaExhausted))
}

/// An hStack that works on the run of the test below until that stops it.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn works_until_someone_stops_it() {
    let Some(root) = env::var_os("HSTACK_TEST_RIG") else {
        return;
    };
    let rig = Rig::at(root.into());
    stop::listen().unwrap();
    let (builder, verifier) = (builder(), Verifier::new());
    let done = match env::var("HSTACK_TEST_RUN") {
        Ok(run_id) => rig.resume(&run_id.parse().unwrap(), &builder, &verifier),
        Err(_) => rig.try_run(&Item::default(), &builder, &verifier),
    };
    let error = done.unwrap_err();
    assert_eq!(
        Stopped::cause_of(&error),
        Some(Stopped(StopSignal::Terminate))
    );
}

/// Lets `git` hang at the call with these words and stops hStack there.
fn stop_at(rig: &Rig, words: &str, run_id: Option<&str>) {
    let hangs = rig.root.join("hangs");
    let _ = std::fs::remove_file(&hangs);
    let real = crate::git::testing::system_program("git");
    rig.tool(
        "git",
        &format!(
            "case \"$*\" in *'{words}'*) touch '{}'; exec sleep 60;; esac\nexec '{}' \"$@\"\n",
            hangs.display(),
            real.display()
        ),
    );
    let mut hstack = another_hstack(module_path!(), "works_until_someone_stops_it");
    hstack.env("HSTACK_TEST_RIG", &rig.root);
    if let Some(run_id) = run_id {
        hstack.env("HSTACK_TEST_RUN", run_id);
    }
    let mut hstack = hstack.spawn().unwrap();
    let is_there = soon(|| hangs.exists());
    send(Signal::TERM, &hstack);
    let status = hstack.wait().unwrap();
    assert!(is_there, "no call with {words}");
    assert!(status.success(), "{words}: {status}");
    std::fs::remove_file(rig.toolchain().join("git")).unwrap();
}

#[test]
fn a_stop_becomes_no_result_of_a_step() {
    let Some(rig) = Rig::new() else { return };
    // While the dependencies of the base are installed.
    stop_at(&rig, "--depth 1", None);
    let run = rig.last_run();
    assert_eq!(
        (run.state, run.block_reason.as_deref()),
        (RunState::BaselineChecking, None)
    );
    assert!(rig.results(&run, GateName::BaselineSetup).is_empty());

    // While the edits of a stopped builder are saved. The attempt itself had ended.
    stop_at(&rig, "--exclude-standard", Some(run.run_id.as_str()));
    let run = rig.last_run();
    assert_eq!(run.state, RunState::Executing);
    assert_eq!(rig.attempts(&run)[0].status(), AttemptStatus::Blocked);
    assert!(rig.results(&run, GateName::UnfinishedWork).is_empty());

    // While they come back.
    let run = rig
        .resume(&run.run_id, &builder(), &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedBuilderQuota);
    let before = (
        rig.attempts(&run).len(),
        rig.results(&run, GateName::UnfinishedWork).len(),
    );
    assert_eq!(before, (2, 1));
    stop_at(&rig, "--reset -u", Some(run.run_id.as_str()));
    let run = rig.last_run();
    assert_eq!(run.state, RunState::Executing);
    let after = (
        rig.attempts(&run).len(),
        rig.results(&run, GateName::UnfinishedWork).len(),
    );
    assert_eq!(after, before);
}
