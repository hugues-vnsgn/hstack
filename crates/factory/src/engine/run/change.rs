use serde_json::json;

use crate::engine::EngineError;
use crate::engine::run::Work;
use crate::gates::{CheckRoom, LockedTests, run_diff_gate};
use crate::git::Formatted;
use crate::store::Transition;
use crate::text::redact::replace_odd;
use crate::types::{CommitId, DiffGateResult, GateName, Progress, RepoPath, RunRecord, RunState};

impl Work<'_> {
    /// Holds the change of the builder against the rules, and lets the repo's formatter tidy it.
    pub(super) fn gate_change(&mut self) -> Result<RunRecord, EngineError> {
        let head = self.head()?.clone();
        let gate = self.run_diff_gate(&head)?;
        if !gate.passed() {
            return self.block(RunState::BlockedDiffGate, violations(&gate));
        }
        if let Some(Progress::First(playbook)) = self.record.progress
            && let Some(next) = self.refuse_more_than_tests(playbook, &head)?
        {
            return Ok(next);
        }
        let formatted = if self.repo.verification.format_commands.is_empty() {
            None
        } else {
            self.format(&head, &gate.changed_files)?
        };
        self.advance(Transition {
            head_sha: formatted,
            ..Transition::to(RunState::Tier1Checking)
        })
    }

    /// Holds the whole change up to this commit against the rules. Writes nothing down.
    pub(super) fn judge_change(&self, commit: &CommitId) -> Result<DiffGateResult, EngineError> {
        Ok(run_diff_gate(
            self.mirror,
            &self.record.base_sha,
            commit,
            &self.repo.verification,
            &self.repo.setup,
            &self.spec.allowed_protected_paths,
            self.locked_tests()?.as_ref(),
        )?)
    }

    /// Lets the clone and the branch in the mirror begin at another commit of the run.
    pub(super) fn go_on_from(&self, commit: &CommitId) -> Result<(), EngineError> {
        self.mirror
            .set_branch(&self.record.branch_name, Some(commit))?;
        Ok(self.worker_clone().reset(commit)?)
    }

    fn run_diff_gate(&self, head: &CommitId) -> Result<DiffGateResult, EngineError> {
        let gate = self.judge_change(head)?;
        self.record_gate(
            Some(head),
            json!({
                "gate": GateName::DiffGate,
                "passed": gate.passed(),
                "changed_files": shown(&gate.changed_files),
                "violations": gate.violations,
            }),
        )?;
        Ok(gate)
    }

    /// Runs the format commands on the head. Gives the commit with the result, or `None` if the
    /// change of the builder stays as it is.
    fn format(
        &self,
        head: &CommitId,
        changed: &[RepoPath],
    ) -> Result<Option<CommitId>, EngineError> {
        let mut faults = Vec::new();
        let locked = self.locked_tests()?;
        let is_locked = |path: &RepoPath| {
            let mut tests = locked.iter().flat_map(LockedTests::files);
            tests.any(|test| test == path)
        };
        let mut allowed = changed.to_vec();
        allowed.retain(|path| !is_locked(path));
        let folder = self.check_folder(head)?;
        let commands = &self.repo.verification.format_commands;
        let room = CheckRoom::open(self.repo, folder.path(), &[], self.scratch)?;
        let done = room.run_tier1(commands, &[])?;
        let mut formatted = if done.passed() {
            let message = format!("Format the change\n\n{}", self.commit_note());
            let checkout = folder.path().join("checkout");
            self.mirror
                .commit_formatted(&checkout, head, &allowed, &message, self.scratch)?
        } else {
            let fault = "the formatter failed, so the change stays as the builder left it";
            faults.push(fault.to_owned());
            Formatted {
                commit: None,
                files: Vec::new(),
                left_out: Vec::new(),
            }
        };
        drop(folder);
        let (tests, others): (Vec<_>, Vec<_>) =
            formatted.left_out.iter().partition(|path| is_locked(path));
        for (paths, fault) in [
            (
                others,
                "config fault: the formatter may only rewrite files of the change",
            ),
            (
                tests,
                "the formatter may not change the tests of the first step",
            ),
        ] {
            if !paths.is_empty() {
                let paths = replace_odd(&shown(paths).join(", "));
                faults.push(format!("{fault}, so these edits were left out: {paths}"));
            }
        }
        if let Some(commit) = &formatted.commit {
            // What the formatter makes of a file must keep the rules too.
            let gate = self.run_diff_gate(commit)?;
            if !gate.passed() {
                faults.push(format!(
                    "config fault: the formatted files break the diff gate: {}",
                    violations(&gate)
                ));
                formatted = Formatted {
                    commit: None,
                    files: Vec::new(),
                    left_out: [formatted.files, formatted.left_out].concat(),
                };
            }
        }
        // The lines about the commands, without the first one, which speaks of Tier 1.
        let commands = done.summary.split_once('\n').map_or("", |(_, rest)| rest);
        let passed = faults.is_empty();
        faults.push(commands.to_owned());
        self.record_summary(
            GateName::Format,
            formatted.commit.as_ref().unwrap_or(head),
            passed,
            &faults.join("\n"),
            json!({"files": shown(&formatted.files), "left_out": shown(&formatted.left_out)}),
        )?;
        if let Some(commit) = &formatted.commit {
            self.go_on_from(commit)?;
        }
        Ok(formatted.commit)
    }
}

/// The rules that a change breaks, in one line.
pub(super) fn violations(gate: &DiffGateResult) -> String {
    let listed: Vec<String> = gate
        .violations
        .iter()
        .map(|broken| {
            let path = match broken.path.as_str() {
                "" => "(diff)",
                path => path,
            };
            format!("{} {path}: {}", broken.rule, broken.detail)
        })
        .collect();
    replace_odd(&listed.join("; "))
}

fn shown<'a>(paths: impl IntoIterator<Item = &'a RepoPath>) -> Vec<String> {
    paths
        .into_iter()
        .map(|path| path.to_text().into_owned())
        .collect()
}
