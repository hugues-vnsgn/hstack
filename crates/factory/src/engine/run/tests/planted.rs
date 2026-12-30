//! A builder that leaves something in its clone from which Git could run a program.

use std::path::Path;

use serde_json::json;

use crate::drivers::BuilderRequest;
use crate::engine::run::tests::rig::{BAD, File, GOOD, HALF, Item, Rig};
use crate::engine::run::tests::workers::{Builder, Edit, Verifier, edit};
use crate::git::testing::{files_in, write};
use crate::os::testing::set_mode;
use crate::types::{BuilderEnd, GateName, Playbook, RunRecord, RunState};

const PLANTED: &str = "lib/.git";
const MORE: File = ("src/more.txt", "marker-more-91c3\n");
const TEST: File = ("tests/new.test.txt", "new\n");
const REFUSED: &str = "hStack kept nothing of the last attempt";

fn plants(request: &BuilderRequest<'_>) {
    write(request.cwd, "lib/.git/config", "[core]\n");
}

/// Adds a start that makes these edits and leaves a Git folder too.
fn with_git_folder<'a>(builder: Builder<'a>, edit: Edit) -> Builder<'a> {
    builder.acts(move |request| {
        plants(request);
        Ok(edit.make(request))
    })
}

impl Rig {
    fn assert_verified(&self, run: &RunRecord, rounds: u64) {
        assert_eq!((run.state, &run.block_reason), (RunState::Verified, &None));
        assert_eq!(run.fix_rounds_used, rounds);
    }

    fn assert_clean(&self, folder: &Path) {
        assert_eq!(files_in(folder), files_in(&self.upstream()));
    }
}

#[test]
fn a_round_that_starts_at_the_same_commit_has_its_own_retry_after_a_refused_tool() {
    let Some(rig) = Rig::new() else { return };
    let refused = || edit(&[]).denied(&["Bash"]);
    let builder = with_git_folder(Builder::new().edits(refused()), edit(&[HALF]))
        .edits(refused())
        .edits(edit(&[GOOD]));
    let run = rig
        .try_run(&Item::default(), &builder, &Verifier::passes())
        .unwrap();
    rig.assert_verified(&run, 1);
    assert_eq!(builder.briefs().len(), 4);
}

#[test]
fn a_builder_that_left_a_git_folder_makes_room_for_one_that_starts_clean() {
    let Some(rig) = Rig::new() else { return };
    let builder = with_git_folder(Builder::new(), edit(&[HALF, MORE])).acts(|request| {
        rig.assert_clean(request.cwd);
        Ok(edit(&[GOOD]).make(request))
    });
    let run = rig
        .try_run(&Item::default(), &builder, &Verifier::passes())
        .unwrap();
    rig.assert_verified(&run, 1);
    let brief = builder.briefs().remove(1);
    assert!(brief.contains("## Fix round"), "{brief}");
    assert!(
        brief.contains(REFUSED) && brief.contains("lib/.git: "),
        "{brief}"
    );

    let (sha, mut detail) = rig.results(&run, GateName::DiffGate).remove(0);
    assert_eq!(sha.as_ref(), Some(&run.base_sha));
    let why = detail["violations"][0]["detail"].take();
    assert!(why.as_str().unwrap().contains("Git could run a program"));
    assert_eq!(
        (&detail["passed"], &detail["changed_files"]),
        (&json!(false), &json!([]))
    );
    assert_eq!(
        detail["violations"],
        json!([{"path": PLANTED, "status": "", "rule": "git_folder", "detail": null}])
    );
    let commits: Vec<_> = rig.attempts(&run).into_iter().map(|a| a.head_sha).collect();
    assert_eq!(commits, [None, run.head_sha.clone(), run.head_sha.clone()]);
    let range = format!("{}..{}", run.base_sha, run.head_sha.unwrap());
    assert_eq!(rig.git(&["rev-list", "--count", &range]), "1");
    // Not even an object of the refused edits is in the mirror.
    let blob_of = |(_, text): File| {
        write(&rig.root, "blob", text);
        rig.git(&["hash-object", rig.root.join("blob").to_str().unwrap()])
    };
    let objects = rig.git(&["cat-file", "--batch-all-objects", "--batch-check"]);
    assert!(objects.contains(&blob_of(GOOD)) && !objects.contains(&blob_of(MORE)));
}

/// The commit of the round before still has its fault, so the next builder needs both texts.
#[test]
fn a_git_folder_in_a_fix_round_does_not_hide_why_the_round_began() {
    let Some(rig) = Rig::new() else { return };
    let builder = with_git_folder(Builder::new().edits(edit(&[BAD])), edit(&[GOOD]));
    let builder = builder.acts(|request| {
        assert_eq!(files_in(request.cwd)[Path::new(BAD.0)].1, BAD.1.as_bytes());
        Ok(edit(&[GOOD]).make(request))
    });
    let run = rig
        .try_run(&Item::default(), &builder, &Verifier::passes())
        .unwrap();
    rig.assert_verified(&run, 2);
    let last = builder.briefs().remove(2);
    for text in ["Tier 1 failed on `", "is BROKEN", REFUSED, PLANTED] {
        assert!(last.contains(text), "{text}: {last}");
    }
}

#[test]
fn a_git_folder_each_time_ends_the_run_and_does_not_stay() {
    let Some(rig) = Rig::new() else { return };
    let builder = (0..3).fold(Builder::new(), |all, _| with_git_folder(all, edit(&[GOOD])));
    let run = rig
        .try_run(&Item::default(), &builder, &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedCircuitBreaker);
    let reason = "Diff Gate refused lib/.git (git_folder) after 2 of 2 fix rounds";
    assert_eq!(run.block_reason.as_deref(), Some(reason));
    assert_eq!((run.head_sha.as_ref(), run.fix_rounds_used), (None, 2));
    rig.assert_clean(Path::new(&run.clone_path));
}

#[test]
fn a_builder_with_nothing_to_add_after_a_git_folder_ends_the_run() {
    let Some(rig) = Rig::new() else { return };
    let builder = with_git_folder(Builder::new(), edit(&[])).edits(edit(&[]));
    let run = rig
        .try_run(&Item::default(), &builder, &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedCircuitBreaker);
    let reason = "fix round produced no new commit (Diff Gate refused lib/.git (git_folder))";
    assert_eq!(run.block_reason.as_deref(), Some(reason));
}

#[test]
fn each_step_of_a_playbook_refuses_a_git_folder() {
    let Some(rig) = Rig::new() else { return };
    let item = Item {
        playbook: Playbook::Refactoring,
        ..Item::default()
    };
    let builder = with_git_folder(Builder::new(), edit(&[TEST])).edits(edit(&[TEST]));
    let builder = with_git_folder(builder, edit(&[GOOD])).edits(edit(&[GOOD]));
    let run = rig.try_run(&item, &builder, &Verifier::passes()).unwrap();
    rig.assert_verified(&run, 2);
    for (brief, is_told) in builder.briefs().iter().zip([false, true, false, true]) {
        assert_eq!(brief.contains(REFUSED), is_told, "{brief}");
    }
}

/// hStack is killed right after it wrote the refusal down, before the clone is clean again.
#[test]
fn a_resume_goes_on_as_the_same_process_does() {
    let Some(rig) = Rig::new() else { return };
    // In the first round there is no commit yet, and in a later one there is.
    for (builds, rounds) in [(1, 1), (2, 2)] {
        let builder = match builds {
            1 => Builder::new(),
            _ => Builder::new().edits(edit(&[BAD])),
        };
        let again = with_git_folder(builder, edit(&[GOOD])).edits(edit(&[GOOD]));
        let run = rig
            .try_run(&Item::default(), &again, &Verifier::passes())
            .unwrap();
        rig.assert_verified(&run, rounds);
        let events = rig.events(&run);
        let mut events = events.iter();
        let last = events.rposition(|event| event.detail.contains_key("fix_round"));
        rig.rewind(&run, last.unwrap() + 1, builds);
        write(Path::new(&run.clone_path), "lib/.git/config", "[core]\n");

        let builder = Builder::new().acts(|request| {
            assert!(!request.cwd.join("lib").exists());
            Ok(edit(&[GOOD]).make(request))
        });
        let done = rig
            .resume(&run.run_id, &builder, &Verifier::passes())
            .unwrap();
        rig.assert_verified(&done, rounds);
        assert_eq!(builder.briefs()[0], again.briefs()[builds]);
    }
}

#[test]
fn edits_that_were_saved_before_a_git_folder_do_not_come_back() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().edits(edit(&[HALF, MORE]).ends(BuilderEnd::QuotaExhausted));
    let run = rig
        .try_run(&Item::default(), &builder, &Verifier::new())
        .unwrap();
    assert_eq!(run.state, RunState::BlockedBuilderQuota);
    let builder = with_git_folder(Builder::new(), edit(&[])).acts(|request| {
        rig.assert_clean(request.cwd);
        Ok(edit(&[GOOD]).make(request))
    });
    let run = rig
        .resume(&run.run_id, &builder, &Verifier::passes())
        .unwrap();
    rig.assert_verified(&run, 1);
    let briefs = builder.briefs();
    let unfinished = "## Unfinished edits";
    assert!(briefs[0].contains(unfinished) && !briefs[1].contains(unfinished));
}

#[test]
fn the_edits_of_a_stopped_builder_with_a_git_folder_are_not_saved() {
    let Some(rig) = Rig::new() else { return };
    let closes = |request: &BuilderRequest<'_>| {
        write(request.cwd, "closed/a.txt", "a\n");
        set_mode(&request.cwd.join("closed"), 0);
    };
    for path in ["lib/.git: ", "closed: "] {
        let builder = Builder::new().acts(|request| {
            match path {
                "closed: " => closes(request),
                _ => plants(request),
            }
            Ok(edit(&[HALF]).ends(BuilderEnd::QuotaExhausted).make(request))
        });
        let run = rig
            .try_run(&Item::default(), &builder, &Verifier::new())
            .unwrap();
        assert_eq!(
            (run.state, run.fix_rounds_used),
            (RunState::BlockedBuilderQuota, 0)
        );
        let saves = rig.details(&run, GateName::UnfinishedWork);
        assert_eq!((saves.len(), &saves[0]["passed"]), (1, &json!(false)));
        let summary = saves[0]["summary"].as_str().unwrap();
        let expected = format!("the edits of the stopped builder are not saved: {path}");
        assert!(summary.starts_with(&expected), "{summary}");

        let builder = Builder::new().acts(|request| {
            rig.assert_clean(request.cwd);
            Ok(edit(&[GOOD]).make(request))
        });
        let run = rig
            .resume(&run.run_id, &builder, &Verifier::passes())
            .unwrap();
        rig.assert_verified(&run, 0);
    }
}
