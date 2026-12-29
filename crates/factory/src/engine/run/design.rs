//! The step `design`, with which a feature begins.
//!
//! The builder's model reads the base and answers with a plan. It never sees the clone, so nothing
//! that it does can get into the change. The result and the move that follows from it are one write
//! to the ledger, so a kill leaves both or none.

use std::cell::RefCell;

use serde_json::json;

use crate::drivers::{BuilderRequest, takes_brief};
use crate::engine::EngineError;
use crate::engine::briefs::{DesignBrief, DesignSight};
use crate::engine::design::{Ground, accept};
use crate::engine::run::build::{Renewal, stop_state, stopped, worker_detail};
use crate::engine::run::review::RULES_LEFT_OUT;
use crate::engine::run::{Work, fields};
use crate::rules::Rules;
use crate::store::{GateResult, Transition};
use crate::types::{
    AttemptRole, BuilderEnd, Design, DesignResult, Detail, DriverName, GateName, Progress,
    RepoPath, RunRecord, RunState, Step,
};

impl Work<'_> {
    /// Asks for a design. The build begins if hStack accepts it.
    pub(super) fn design(&mut self) -> Result<RunRecord, EngineError> {
        let files = self.mirror.files(&self.record.base_sha)?;
        let (result, has_rules) = self.ask_for_design(&files)?;
        let was_refused = result.worker.end == BuilderEnd::LoginRefused;
        let note = match self.renew_login(was_refused)? {
            Renewal::Renewed => return Ok(self.record.clone()),
            Renewal::Counts(note) => note,
        };
        let detail = worker_detail(&result.worker, has_rules);
        if let Some(state) = stop_state(result.worker.end) {
            let step = stopped(state, &result.worker, &note);
            return self.advance(Transition { detail, ..step });
        }
        let mut more = fields(if has_rules {
            json!({})
        } else {
            json!({"rules": RULES_LEFT_OUT})
        });
        match self.judge_design(result, &files)? {
            Ok(design) => {
                more.insert("design".to_owned(), json!(design));
                let summary = format!(
                    "The design plans {} and names {}.",
                    counted(design.files.len(), "file"),
                    counted(design.tests.len(), "test")
                );
                self.feedback = None;
                self.advance(Transition {
                    progress: Some(Progress::BuildFeature),
                    gate: Some(self.design_gate(true, &summary, more)),
                    detail: fields(json!({"step": Step::Build})),
                    ..Transition::to(RunState::Executing)
                })
            }
            Err(feedback) => {
                let gate = self.design_gate(false, &feedback, more);
                let failure = "Step design gave no usable design";
                self.fix_round_from(None, Some(gate), feedback, failure, "")
            }
        }
    }

    /// Starts the worker. Says also whether its brief had the hStack rules.
    fn ask_for_design(&self, files: &[RepoPath]) -> Result<(DesignResult, bool), EngineError> {
        let (config, budgets) = (self.repo.drivers.builder(), &self.repo.budgets);
        let driver = config.driver();
        let read_only_dirs = self.repo.drivers.read_only_dirs_for(driver);
        let artifact_dir = self.artifact_dir(AttemptRole::Builder)?;
        let rules = Rules::for_step(self.playbook(), self.step(), &self.languages()?);
        let plain = DesignBrief {
            spec: self.spec,
            sight: match driver {
                DriverName::Claude => DesignSight::Checkout { read_only_dirs },
                DriverName::Agy => DesignSight::Names { files, driver },
            },
            base_failures: &self.base_failures,
            verification: &self.repo.verification,
            setup: &self.repo.setup,
            rules: None,
            feedback: self.feedback.as_deref(),
        };
        let with_rules = DesignBrief {
            rules: Some(&rules),
            ..plain
        };
        let mut brief = with_rules.text();
        let has_rules = takes_brief(driver, &brief);
        if !has_rules {
            brief = plain.text();
        }
        let role = AttemptRole::Builder;
        let result = self.attempt(role, None, &artifact_dir, |on_beat, ending| {
            let room = self.reading_room(driver, &self.record.base_sha)?;
            let result = self.builder.run_design(&BuilderRequest {
                brief: &brief,
                cwd: &room.cwd,
                model: config.model(),
                effort: config.effort(),
                max_turns: budgets.max_builder_turns(),
                max_budget_usd: budgets.max_builder_budget_usd(),
                timeout: budgets.max_worker_timeout(),
                artifact_dir: &artifact_dir,
                on_beat: Some(on_beat),
                read_only_dirs,
            })?;
            ending.built(&result.worker);
            Ok(result)
        })?;
        Ok((result, has_rules))
    }

    /// Holds the answer against the base. Gives the feedback for the next try if it does not fit.
    fn judge_design(
        &self,
        result: DesignResult,
        files: &[RepoPath],
    ) -> Result<Result<Design, String>, EngineError> {
        let failed = RefCell::new(None);
        let read = |path: &RepoPath| match self.mirror.file(&self.record.base_sha, path) {
            Ok(text) => text,
            Err(error) => {
                failed.replace(Some(error));
                None
            }
        };
        let judged = accept(
            result,
            &Ground {
                files,
                read: &read,
                verification: &self.repo.verification,
                setup: &self.repo.setup,
                allowed_protected_paths: &self.spec.allowed_protected_paths,
            },
        );
        match failed.into_inner() {
            // The design is not at fault if Git fails or hStack must end.
            Some(error) => Err(error.into()),
            None => Ok(judged),
        }
    }

    fn design_gate(&self, passed: bool, summary: &str, more: Detail) -> GateResult {
        let gate = GateName::Design;
        let mut detail = fields(json!({"gate": gate, "passed": passed, "summary": summary}));
        detail.extend(more);
        GateResult {
            head_sha: Some(self.record.base_sha.clone()),
            detail,
        }
    }
}

fn counted(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        count => format!("{count} {noun}s"),
    }
}
