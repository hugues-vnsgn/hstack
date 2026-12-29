//! The step `test`, with which a bug fix and a refactoring begin.
//!
//! Its builder adds tests and changes nothing else. Tier 1 then says whether they show the bug, or
//! whether they hold on the code as it is. If they do, the step `build` begins and may not change
//! them any more. No way leads from here to a review.

use serde_json::json;

use crate::engine::run::history::{self, HeadCheck, StepCheck};
use crate::engine::run::{Work, fields};
use crate::engine::{EngineError, refused};
use crate::gates::repo_path_matches;
use crate::git::DiffEntry;
use crate::store::Transition;
use crate::text::markdown::visible;
use crate::text::redact::redact_command;
use crate::types::{
    Argv, CommitId, EventRecord, GateName, Playbook, Progress, RunRecord, RunState, Step,
};

impl Work<'_> {
    /// Ends the step as failed if its commit does more than add tests. Gives `None` if it does not.
    ///
    /// The next builder starts from the files of the base, because a builder has neither Git nor a
    /// tool that deletes a file, so it could not take such a change back.
    pub(super) fn refuse_more_than_tests(
        &mut self,
        playbook: Playbook,
        head: &CommitId,
    ) -> Result<Option<RunRecord>, EngineError> {
        let base = &self.record.base_sha;
        let others = self.more_than_tests(head)?;
        if others.is_empty() {
            return Ok(None);
        }
        let summary = format!(
            "The step may only add new files that match test_paths. This commit did more:\n- {}",
            others.join("\n- ")
        );
        // After a kill it is on record already.
        if history::last_step_check(&self.events()?, head).is_none() {
            self.record_step(playbook, head, false, &summary)?;
        }
        let message = format!("Take back the step test\n\n{}", self.commit_note());
        let clean = self.mirror.take_back(base, head, &message)?;
        let feedback = history::step_feedback(head, &summary, &clean);
        let failure = "Step test changed more than new test files";
        let next = self.fix_round_from(Some(&clean), None, feedback, failure, "")?;
        if next.state == RunState::Executing {
            self.go_on_from(&clean)?;
        }
        Ok(Some(next))
    }

    /// What a commit does beside adding tests, one text for each file.
    pub(super) fn more_than_tests(&self, commit: &CommitId) -> Result<Vec<String>, EngineError> {
        let test_paths = &self.repo.verification.test_paths;
        let links = self.mirror.links(commit)?;
        let mut others = Vec::new();
        for change in self.mirror.changed_files(&self.record.base_sha, commit)? {
            let is_link = links.contains(&change.path);
            let is_new = change.status == "A" && !is_link;
            if !is_new || !repo_path_matches(&change.path, test_paths) {
                others.push(shown(&change, is_link));
            }
        }
        Ok(others)
    }

    /// Runs Tier 1 on the tests. The build begins if they show what they must.
    pub(super) fn check_first_step(
        &mut self,
        playbook: Playbook,
    ) -> Result<RunRecord, EngineError> {
        let head = self.head()?.clone();
        let events = self.events()?;
        let check = match history::last_step_check(&events, &head) {
            // hStack was killed right after it wrote this down.
            Some(known) => known,
            None => {
                // The repo config can have got another command since the check before the builder.
                if playbook == Playbook::BugFix
                    && let Some(blocked) = self.check_base_for(&[])?
                {
                    return Ok(blocked);
                }
                let tests = self.run_tests(playbook, &events, &head)?;
                if playbook != Playbook::BugFix
                    && !tests.passed
                    && let Some(blocked) = self.check_base_for(&tests.failed_commands)?
                {
                    return Ok(blocked);
                }
                let check = judge(playbook, &tests);
                self.record_step(playbook, &head, check.passed, &check.summary)?;
                check
            }
        };
        if !check.passed {
            let failure = match playbook {
                Playbook::BugFix => "Step test does not show the bug",
                _ => "Tier 1 is red in step test",
            };
            let feedback = history::step_feedback(&head, &check.summary, &head);
            return self.fix_round(feedback, failure, "");
        }
        let Some(build) = Progress::new(playbook, Step::Build, Some(head)) else {
            let run_id = &self.record.run_id;
            return refused(format!("run {run_id} has no step test in {playbook}"));
        };
        self.feedback = None;
        self.advance(Transition {
            progress: Some(build),
            detail: fields(json!({"step": Step::Build})),
            ..Transition::to(RunState::Executing)
        })
    }

    /// How Tier 1 ran on the tests. What is on record counts, so a kill cannot buy another try.
    fn run_tests(
        &self,
        playbook: Playbook,
        events: &[EventRecord],
        head: &CommitId,
    ) -> Result<HeadCheck, EngineError> {
        if let Some(known) = history::last_head_check(events, head) {
            return Ok(known);
        }
        let listed = &self.spec.allowed_failing_base_commands;
        let is_red_on_base = |command: &&Argv| {
            let name = redact_command(command);
            let mut red = self.base_failures.iter();
            red.any(|failure| failure.command == name)
        };
        let may_fail: Vec<Argv> = match playbook {
            // Such a command can be red without the bug, so it never shows it.
            Playbook::BugFix => listed.clone(),
            // New tests cannot repair what is red on the base, and may not break what is green.
            _ => listed.iter().filter(is_red_on_base).cloned().collect(),
        };
        self.run_tier1_on_head(head, &may_fail)
    }

    fn record_step(
        &self,
        playbook: Playbook,
        head: &CommitId,
        passed: bool,
        summary: &str,
    ) -> Result<(), EngineError> {
        let more = json!({"playbook": playbook});
        self.record_summary(GateName::FirstStep, head, passed, summary, more)
    }
}

/// Whether the tests show what they must, and why.
fn judge(playbook: Playbook, tests: &HeadCheck) -> StepCheck {
    let (passed, why) = match (playbook, tests.passed) {
        (Playbook::BugFix, true) => (
            false,
            "Tier 1 passes with the new tests, so they do not show the bug.".to_owned(),
        ),
        (Playbook::BugFix, false) => {
            let red: Vec<String> = tests
                .failed_commands
                .iter()
                .map(|command| format!("`{command}`"))
                .collect();
            let red = red.join(", ");
            (
                true,
                format!("Red with the new tests and green on the base: {red}."),
            )
        }
        (_, true) => (true, "Tier 1 passes with the new tests.".to_owned()),
        (_, false) => (
            false,
            "Tier 1 is red with the new tests. They must pass on the code as it is.".to_owned(),
        ),
    };
    StepCheck {
        passed,
        summary: format!("{why}\n\n{}", tests.summary),
    }
}

/// What became of a file, on one line.
fn shown(change: &DiffEntry, is_link: bool) -> String {
    let what = match change.status.as_str() {
        "A" if is_link => "added as a link",
        "A" => "added",
        "D" => "deleted",
        _ => "edited",
    };
    format!("{} was {what}", visible(&change.path.to_text()))
}
