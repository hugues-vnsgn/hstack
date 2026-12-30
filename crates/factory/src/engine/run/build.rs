use serde_json::json;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::draft::title;
use crate::drivers::{BuilderRequest, renew_claude_login};
use crate::engine::EngineError;
use crate::engine::briefs::{BuilderBrief, Task};
use crate::engine::run::attempt::Fitted;
use crate::engine::run::history;
use crate::engine::run::{Work, fields, unless_stopped, worker_tools};
use crate::gates::LockedTests;
use crate::git::{DiffEntry, GitError, Planted};
use crate::pystr::is_space;
use crate::rules::Rules;
use crate::store::{GateResult, Transition};
use crate::text::markdown::{one_line, visible};
use crate::types::{
    AttemptRole, BuilderEnd, BuilderResult, CommitId, Design, Detail, DiffViolation, EventRecord,
    GateName, Playbook, Progress, RunRecord, RunState, Step,
};

/// What came of one start of a builder.
enum Built {
    /// It stopped before its work was done, so nothing is committed. The run goes to this state.
    Stopped(RunState),
    Committed(CommitId),
    /// It left something that Git may not meet, so nothing is committed.
    Refused(Planted),
    /// It changed nothing. These tools were refused in this round.
    Nothing {
        refused: Vec<String>,
    },
    /// It changed nothing because a tool was refused. It may try once more without that tool.
    TryAgain,
}

/// What became of a login that a worker was refused with.
pub(super) enum Renewal {
    /// The same worker starts again.
    Renewed,
    /// The result of the worker counts. The text ends the reason that it gave.
    Counts(String),
}

impl Work<'_> {
    /// Lets a builder work in the clone, and commits what it changed.
    pub(super) fn build(&mut self) -> Result<RunRecord, EngineError> {
        let (run, budgets) = (&self.record, &self.repo.budgets);
        let drivers = &self.repo.drivers;
        let artifact_dir = self.artifact_dir(AttemptRole::Builder)?;
        let events = self.events()?;
        let refused = history::refused_tools(&events, run.head_sha.as_ref());
        let read_only_dirs = drivers.read_only_dirs_for(drivers.builder().driver());
        let unfinished = self.bring_back_edits(&events)?;
        let locked = self.locked_tests()?;
        let design = match &run.progress {
            Some(Progress::BuildFeature) => {
                let attempts = self.ledger.attempts(&run.run_id)?;
                let mut steps = attempts.iter().map(|attempt| attempt.step);
                if steps.any(|step| step == Some(Step::Design)) {
                    Some(history::accepted_design(&events, run)?)
                } else {
                    None
                }
            }
            _ => None,
        };
        let plain = BuilderBrief {
            spec: self.spec,
            task: self.task(design.as_ref(), locked.as_ref()),
            feedback: self.feedback.as_deref(),
            base_failures: &self.base_failures,
            refused_tools: &refused,
            read_only_dirs,
            unfinished: &unfinished,
            rules: None,
        };
        let rules = Rules::for_step(self.playbook(), self.step(), &self.languages()?);
        let with_rules = BuilderBrief {
            rules: Some(&rules),
            ..plain
        };
        let driver = drivers.builder().driver();
        let fitted = Fitted::new(driver, with_rules.text(), || plain.text());
        let role = AttemptRole::Builder;
        let (result, built) = self.attempt(role, None, &artifact_dir, |on_beat, ending| {
            let clone = self.worker_clone();
            let result = self.builder.run_builder(&BuilderRequest {
                brief: &fitted.brief,
                cwd: clone.path,
                model: drivers.builder().model(),
                effort: drivers.builder().effort(),
                max_turns: budgets.max_builder_turns(),
                max_budget_usd: budgets.max_builder_budget_usd(),
                timeout: budgets.max_worker_timeout(),
                artifact_dir: &artifact_dir,
                on_beat: Some(on_beat),
                read_only_dirs,
            })?;
            ending.built(&result);
            if let Some(state) = stop_state(result.end) {
                return Ok((result, Built::Stopped(state)));
            }
            let message = format!("{}\n\n{}", title(self.spec), self.commit_note());
            match clone.commit(run.step_start(), &message) {
                Ok(Some(head)) => {
                    ending.head_sha = Some(head.clone());
                    return Ok((result, Built::Committed(head)));
                }
                Ok(None) => {}
                Err(GitError::Planted(planted)) => return Ok((result, Built::Refused(planted))),
                Err(error) => return Err(error.into()),
            }
            let has_tried_again = !refused.is_empty();
            let mut refused = refused;
            for tool in result.denials.iter().map(|denial| tool_name(denial)) {
                if !refused.contains(&tool) {
                    refused.push(tool);
                }
            }
            if refused.is_empty() || has_tried_again {
                return Ok((result, Built::Nothing { refused }));
            }
            // On record before the attempt ends, so a kill cannot grant a second try.
            let gate = GateName::Builder;
            self.record_gate(
                run.head_sha.as_ref(),
                json!({"gate": gate, "passed": false, "refused_tools": refused}),
            )?;
            clone.reset(run.clean_sha())?;
            Ok((result, Built::TryAgain))
        })?;
        match &built {
            Built::TryAgain => {
                // It worked, so the next refused login is not the second one in a row.
                self.login_renewed = false;
                return Ok(self.record.clone());
            }
            // Before the login is renewed, so a kill in between loses nothing.
            Built::Stopped(RunState::BlockedBuilderQuota) => self.save_edits(&events)?,
            _ => {}
        }
        let note = match self.renew_login(result.end == BuilderEnd::LoginRefused)? {
            Renewal::Renewed => {
                self.worker_clone().reset(self.record.clean_sha())?;
                return Ok(self.record.clone());
            }
            Renewal::Counts(note) => note,
        };
        let detail = worker_detail(&result, fitted.about_rules);
        let step = match built {
            Built::Committed(head) => Transition {
                head_sha: Some(head),
                ..Transition::to(RunState::DiffGate)
            },
            Built::Refused(planted) => return self.refuse_edits(&events, &planted, detail),
            Built::Stopped(state) => stopped(state, &result, &note),
            Built::Nothing { refused } => self.nothing_built(&refused)?,
            Built::TryAgain => unreachable!("it returned above"),
        };
        self.advance(Transition { detail, ..step })
    }

    /// What the builder of the next attempt has to do.
    fn task<'b>(&'b self, design: Option<&'b Design>, locked: Option<&'b LockedTests>) -> Task<'b> {
        let test_paths = &self.repo.verification.test_paths;
        let locked = locked.map_or(&[][..], LockedTests::files);
        match &self.record.progress {
            None | Some(Progress::BuildFeature) => Task::BuildFeature { design },
            Some(Progress::First(Playbook::BugFix)) => Task::ShowBug { test_paths },
            Some(Progress::First(Playbook::Refactoring)) => Task::ShowBehavior { test_paths },
            Some(Progress::BuildBugFix { .. }) => Task::FixBug { locked },
            Some(Progress::BuildRefactoring { .. }) => Task::Refactor { locked },
            Some(Progress::First(Playbook::Feature)) => {
                unreachable!("the step design has a brief of its own")
            }
        }
    }

    /// Refuses all edits of a builder as the Diff Gate refuses a commit, but the next builder may try
    /// again. It starts from a clean clone. `events` are those from before the builder started, and
    /// `more` goes into the event of the gate.
    fn refuse_edits(
        &mut self,
        events: &[EventRecord],
        planted: &Planted,
        more: Detail,
    ) -> Result<RunRecord, EngineError> {
        let clean = self.record.clean_sha().clone();
        let (rule, summary) = ("git_folder", planted.to_string());
        let violation = DiffViolation {
            path: planted.path.clone(),
            status: String::new(),
            rule: rule.to_owned(),
            detail: planted.why.clone(),
        };
        let mut detail = fields(json!({
            "gate": GateName::DiffGate,
            "passed": false,
            "changed_files": [],
            "violations": [violation],
            "summary": summary,
        }));
        detail.extend(more);
        let gate = GateResult {
            head_sha: Some(clean.clone()),
            detail,
        };
        let feedback = history::refused_edits_feedback(events, &self.record, &summary);
        let failure = format!("Diff Gate refused {} ({rule})", planted.path);
        let next = self.fix_round_from(None, Some(gate), feedback, &failure, "")?;
        // Also if the run ends here, because the owner may use Git in this folder.
        self.worker_clone().reset(&clean)?;
        Ok(next)
    }

    /// Ends a run whose builder changed nothing.
    fn nothing_built(&self, refused: &[String]) -> Result<Transition, EngineError> {
        let events = self.events()?;
        let is_first = !self.record.is_in_fix_round()
            && history::last_refused_edits(&events, &self.record).is_none();
        let mut reason = if is_first {
            "builder left no diff".to_owned()
        } else {
            "fix round produced no new commit".to_owned()
        };
        if !refused.is_empty() {
            reason = format!("{reason} after a denied {}", refused.join(", "));
        }
        if is_first {
            return Ok(Transition {
                block_reason: Some(reason),
                ..Transition::to(RunState::FailedWorker)
            });
        }
        let cause = history::fix_round_cause(&events, &self.record)?;
        Ok(Transition {
            block_reason: Some(format!("{reason} ({cause})")),
            ..Transition::to(RunState::BlockedCircuitBreaker)
        })
    }

    /// Keeps what a stopped builder wrote, for the next builder of this round. `events` are those
    /// from before it started.
    fn save_edits(&self, events: &[EventRecord]) -> Result<(), EngineError> {
        let clean = self.record.clean_sha();
        let message = format!("Unfinished edits\n\n{}", self.commit_note());
        let save = || {
            let clone = self.worker_clone();
            let saved = clone.save_edits(clean, &message, self.scratch)?;
            let edits = match &saved {
                Some(saved) => self.mirror.changed_files(clean, saved)?,
                None => Vec::new(),
            };
            Ok((saved, edits.len()))
        };
        let summary = match unless_stopped(save())? {
            Err(problem) => {
                let problem = one_line(&problem);
                let summary = format!("the edits of the stopped builder are not saved: {problem}");
                return self.record_unfinished(false, &summary, json!({}));
            }
            Ok((Some(saved), count)) => {
                let summary = format!("saved {} of the stopped builder", files(count));
                return self.record_unfinished(true, &summary, json!({"commit": saved}));
            }
            Ok((None, _)) => "the stopped builder left no edits, so the next one starts clean",
        };
        if history::saved_edits(events, &self.record).is_none() {
            return Ok(());
        }
        self.record_unfinished(true, summary, json!({"commit": null}))
    }

    /// Puts the saved edits of this round into the clean clone, all of them or none.
    fn bring_back_edits(&self, events: &[EventRecord]) -> Result<Vec<DiffEntry>, EngineError> {
        let Some(saved) = history::saved_edits(events, &self.record) else {
            return Ok(Vec::new());
        };
        let (clean, refused) = (
            self.record.clean_sha(),
            "the saved edits did not come back, so the builder starts clean",
        );
        let restore = || {
            let saved: CommitId = saved.parse()?;
            if !self.mirror.has_commit(&saved)? {
                return Ok(Err(format!("the mirror has no commit {saved}")));
            }
            let edits = self.mirror.changed_files(clean, &saved)?;
            let gate = self.judge_change(&saved)?;
            if !gate.passed() {
                return Ok(Err(super::change::violations(&gate)));
            }
            if self.step() == Step::Test {
                let others = self.more_than_tests(&saved)?;
                if !others.is_empty() {
                    return Ok(Err(format!(
                        "the step test may only add new files that match test_paths, but {}",
                        others.join(", ")
                    )));
                }
            }
            self.worker_clone()
                .restore_edits(clean, &saved, self.scratch)?;
            Ok(Ok(edits))
        };
        let problem = match unless_stopped(restore())? {
            Ok(Ok(edits)) => {
                let summary = format!("brought back {} of a stopped builder", files(edits.len()));
                self.record_unfinished(true, &summary, json!({}))?;
                return Ok(edits);
            }
            Ok(Err(problem)) => problem,
            Err(problem) => {
                let summary = format!("{refused}: {}", one_line(&problem));
                self.record_unfinished(false, &summary, json!({}))?;
                self.worker_clone().reset(clean)?;
                return Ok(Vec::new());
            }
        };
        self.record_unfinished(false, &format!("{refused}: {problem}"), json!({}))?;
        Ok(Vec::new())
    }

    fn record_unfinished(
        &self,
        passed: bool,
        summary: &str,
        more: serde_json::Value,
    ) -> Result<(), EngineError> {
        let (gate, sha) = (GateName::UnfinishedWork, self.record.clean_sha());
        self.record_summary(gate, sha, passed, &visible(summary), more)
    }

    /// Renews the login once after a worker was refused with it. A second refusal in a row counts.
    pub(super) fn renew_login(&mut self, was_refused: bool) -> Result<Renewal, EngineError> {
        if !was_refused || self.login_renewed {
            self.login_renewed = false;
            let note = if was_refused {
                " (just after a renewal)"
            } else {
                ""
            };
            return Ok(Renewal::Counts(note.to_owned()));
        }
        let failure = renew_claude_login(&worker_tools(self.repo)?, self.scratch)?;
        self.login_renewed = failure.is_none();
        let gate = GateName::Login;
        self.record_gate(
            self.record.head_sha.as_ref(),
            json!({"gate": gate, "passed": self.login_renewed, "reason": failure}),
        )?;
        Ok(match failure {
            None => Renewal::Renewed,
            Some(failure) => Renewal::Counts(format!(" (the renewal failed too: {failure})")),
        })
    }
}

/// Where the run goes if the builder did not finish its work.
pub(super) fn stop_state(end: BuilderEnd) -> Option<RunState> {
    match end {
        BuilderEnd::Done => None,
        BuilderEnd::QuotaExhausted | BuilderEnd::LoginRefused => {
            Some(RunState::BlockedBuilderQuota)
        }
        BuilderEnd::BudgetExceeded | BuilderEnd::TimedOut => Some(RunState::BlockedCircuitBreaker),
        BuilderEnd::Failed => Some(RunState::FailedWorker),
    }
}

/// The end of a run, or its pause, for a worker that did not finish. `note` ends its reason.
pub(super) fn stopped(state: RunState, worker: &BuilderResult, note: &str) -> Transition {
    let status = worker.end.status();
    Transition {
        block_reason: Some(format!("builder {status}: {}{note}", worker.reason)),
        ..Transition::to(state)
    }
}

/// What the event after a worker says about it.
pub(super) fn worker_detail(worker: &BuilderResult, about_rules: Detail) -> Detail {
    let mut detail = fields(json!({"status": worker.end.status(), "denials": worker.denials}));
    detail.extend(about_rules);
    detail
}

/// The name at the start of a refused call, without the call itself, which can hold a secret.
fn tool_name(denial: &str) -> String {
    let is_word = |ch: char| {
        let group = ch.general_category_group();
        ch == '_'
            || matches!(
                group,
                GeneralCategoryGroup::Letter | GeneralCategoryGroup::Number
            )
    };
    let end = denial.find(|ch| !is_word(ch) && ch != '-');
    let (name, rest) = denial.split_at(end.unwrap_or(denial.len()));
    let starts_well = name.starts_with(|ch: char| ch.is_ascii_alphabetic());
    let ends_well = rest.is_empty() || rest.starts_with(|ch| is_space(ch) || "(:".contains(ch));
    if starts_well && ends_well {
        name.to_owned()
    } else {
        "tool".to_owned()
    }
}

fn files(count: usize) -> String {
    match count {
        1 => "1 file".to_owned(),
        count => format!("{count} files"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::os::testing::Recorded;

    #[test]
    fn a_refused_call_shows_only_the_name_of_its_tool() {
        let denials = [
            "Bash",
            "Bash(rm -rf /)",
            "Bash: curl -H 'token'",
            "Write src/private/plan.md",
            "mcp__server__do-it(x)",
            "read_file\targs",
            "Bash\u{a0}rm",
            "Bash\n",
            "Édit x",
            "Edité x",
            "Edit\u{663} x",
            "Edit\u{bd}(x)",
            "Edit\u{301} x",
            "Edit/x",
            "Edit,x",
            "2fast x",
            "_edit x",
            "-edit x",
            " Bash",
            "",
        ];
        let names: Vec<_> = denials.iter().map(|denial| tool_name(denial)).collect();
        Recorded::of("tool_names").check("the names", &json!(names));
        assert_eq!(names[1], "Bash");
        assert_eq!(names[13], "tool");
    }
}
