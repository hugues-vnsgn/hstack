use serde_json::json;

use crate::engine::EngineError;
use crate::engine::run::Work;
use crate::gates::{CheckRoom, run_diff_gate};
use crate::git::Formatted;
use crate::store::Transition;
use crate::text::redact::replace_odd;
use crate::types::{CommitId, DiffGateResult, GateName, RepoPath, RunRecord, RunState};

impl Work<'_> {
    /// Holds the change of the builder against the rules, and lets the repo's formatter tidy it.
    pub(super) fn gate_change(&mut self) -> Result<RunRecord, EngineError> {
        let head = self.head()?;
        let gate = self.run_diff_gate(head)?;
        if !gate.passed() {
            return self.block(RunState::BlockedDiffGate, violations(&gate));
        }
        let formatted = if self.repo.verification.format_commands.is_empty() {
            None
        } else {
            self.format(head, &gate.changed_files)?
        };
        self.advance(Transition {
            head_sha: formatted,
            ..Transition::to(RunState::Tier1Checking)
        })
    }

    fn run_diff_gate(&self, head: &CommitId) -> Result<DiffGateResult, EngineError> {
        let gate = run_diff_gate(
            self.mirror,
            &self.record.base_sha,
            head,
            &self.repo.verification,
            &self.repo.setup,
            &self.spec.allowed_protected_paths,
            None,
        )?;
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
        let folder = self.check_folder(head)?;
        let commands = &self.repo.verification.format_commands;
        let room = CheckRoom::open(self.repo, folder.path(), &[], self.scratch)?;
        let done = room.run_tier1(commands, &[])?;
        let mut formatted = if done.passed() {
            let message = format!("Format the change\n\n{}", self.commit_note());
            let checkout = folder.path().join("checkout");
            self.mirror
                .commit_formatted(&checkout, head, changed, &message, self.scratch)?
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
        if !formatted.left_out.is_empty() {
            faults.push(format!(
                "config fault: the formatter may only rewrite files of the change, so these edits \
                 were left out: {}",
                replace_odd(&shown(&formatted.left_out).join(", "))
            ));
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
            let branch = &self.record.branch_name;
            self.mirror.set_branch(branch, Some(commit))?;
            self.worker_clone().reset(commit)?;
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

fn shown(paths: &[RepoPath]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.to_text().into_owned())
        .collect()
}
