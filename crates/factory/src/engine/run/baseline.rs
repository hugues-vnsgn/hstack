use serde_json::json;

use crate::engine::EngineError;
use crate::engine::run::{Work, fields, history, unless_stopped};
use crate::gates::CheckRoom;
use crate::pystr::shell_join;
use crate::store::Transition;
use crate::text::redact::{redact_command, redact_secrets};
use crate::types::{
    Argv, CommitId, GateName, HoldoutPin, Playbook, RunRecord, RunState, Slug, Tier1Result,
};

impl Work<'_> {
    /// Writes down the hashes of the hidden test sets, which no later step may find changed.
    pub(super) fn begin(&mut self) -> Result<RunRecord, EngineError> {
        let mut pins = serde_json::Map::new();
        let mut with_reference: Vec<&Slug> = Vec::new();
        for pin in &self.holdouts {
            if !self.load_pinned(pin)?.references.is_empty() {
                with_reference.push(&pin.name);
            }
            pins.insert(pin.name.to_string(), json!(pin.sha256));
        }
        let detail = if pins.is_empty() {
            json!({})
        } else {
            json!({"holdouts": pins, "holdouts_with_reference": with_reference})
        };
        self.advance(Transition {
            detail: fields(detail),
            ..Transition::to(RunState::BaselineChecking)
        })
    }

    /// Installs the dependencies of the base, checks what the spec says about the base and makes
    /// the clone for the builder.
    pub(super) fn check_baseline(&mut self) -> Result<RunRecord, EngineError> {
        let base = self.record.base_sha.clone();
        let installed = self.mirror.deps_cache(
            &base,
            &self.repo.setup,
            self.repo.budgets.max_worker_timeout(),
            self.scratch,
        );
        self.deps = match unless_stopped(installed.map_err(EngineError::from))? {
            Ok(deps) => deps,
            Err(failure) => {
                let failure = redact_secrets(&failure);
                self.record_summary(GateName::BaselineSetup, &base, false, &failure, json!({}))?;
                let reason = format!("[setup] failed on base: {failure}");
                return self.block(RunState::BlockedBaseline, reason);
            }
        };
        let needs_whole_base = self.playbook() == Playbook::BugFix
            || !self.spec.allowed_failing_base_commands.is_empty();
        if needs_whole_base && let Some(blocked) = self.check_whole_base()? {
            return Ok(blocked);
        }
        if let Some(blocked) = self.check_sets_on_base()? {
            return Ok(blocked);
        }
        let clone = self.worker_clone();
        if self.resuming {
            clone.reset(&base)?;
        } else {
            clone.create(&base)?;
        }
        self.advance(Transition::to(RunState::Executing))
    }

    /// Runs Tier 1 on the base before a builder costs something. What a killed hStack has on record
    /// about it counts. Gives the blocked run if the base is red.
    fn check_whole_base(&mut self) -> Result<Option<RunRecord>, EngineError> {
        if history::last_base_check(&self.events()?, &self.record.base_sha) == Some(false) {
            return self.block_red_base().map(Some);
        }
        let blocked = self.check_base_for(&[])?;
        if blocked.is_none() {
            let events = self.events()?;
            self.base_failures = history::baseline_failures(&events, &self.record, self.spec)?;
        }
        Ok(blocked)
    }

    fn block_red_base(&self) -> Result<RunRecord, EngineError> {
        let reason = format!("Tier 1 is red on {}", self.record.base_sha);
        self.block(RunState::BlockedBaseline, reason)
    }

    /// Checks the base for the Tier 1 commands in `failed`, or for all if it names none, unless a
    /// check has shown it green already. Gives the blocked run if one is red there.
    pub(super) fn check_base_for(
        &mut self,
        failed: &[String],
    ) -> Result<Option<RunRecord>, EngineError> {
        // The commands are cut out of the config, which outlives this step.
        let commands = self.base_commands_to_check(failed)?.to_vec();
        if commands.is_empty() {
            return Ok(None);
        }
        self.check_base(&commands)
    }

    /// Runs Tier 1 commands on the base. Gives the blocked run if one fails that may not.
    fn check_base(&mut self, commands: &[Argv]) -> Result<Option<RunRecord>, EngineError> {
        let base = &self.record.base_sha;
        let allowed = &self.spec.allowed_failing_base_commands;
        let tier1 = self.run_tier1(base, commands, allowed)?;
        let mut more = json!({"commands": tier1.commands});
        if !allowed.is_empty() {
            more["allowed_failures"] = json!(tier1.allowed_failures);
        }
        let gate = GateName::BaselineTier1;
        self.record_summary(gate, base, tier1.passed(), &tier1.summary, more)?;
        if !tier1.passed() {
            return self.block_red_base().map(Some);
        }
        self.base_failures = tier1.allowed_failures;
        Ok(None)
    }

    /// The Tier 1 commands that must run on the base to cover those in `failed`.
    fn base_commands_to_check(&self, failed: &[String]) -> Result<&[Argv], EngineError> {
        let commands = &self.repo.verification.tier1_commands;
        let configured: Vec<String> = commands.iter().map(redact_command).collect();
        let mut needed: Vec<String> = configured
            .iter()
            .filter(|name| failed.contains(name))
            .cloned()
            .collect();
        if needed.is_empty() || failed.iter().any(|name| !configured.contains(name)) {
            needed.clone_from(&configured);
        }
        let base = &self.record.base_sha;
        if history::base_already_passed(&self.events()?, base, &needed, &configured) {
            return Ok(&[]);
        }
        if !self.spec.allowed_failing_base_commands.is_empty() {
            // The briefs show the allowed failures of the last check, so it must cover them all.
            return Ok(commands);
        }
        let last = configured.iter().rposition(|name| needed.contains(name));
        Ok(last.map_or(&[], |last| &commands[..=last]))
    }

    /// Lets each hidden test set with a reference patch show that it can tell a good change from
    /// none, unless an earlier run has shown that. Gives the blocked run if one cannot.
    fn check_sets_on_base(&self) -> Result<Option<RunRecord>, EngineError> {
        let base = &self.record.base_sha;
        for pin in &self.holdouts {
            let set = self.load_pinned(pin)?;
            if set.references.is_empty() || self.is_proven(pin)? {
                continue;
            }
            let check = self.holdout_room(base).check_references(&set)?;
            let (gate, lines) = (GateName::HoldoutReference, check.lines());
            let more = json!({"set": pin.name, "sha256": pin.sha256});
            self.record_summary(gate, base, check.passed(), &lines.join("\n"), more)?;
            if !check.passed() {
                let reason = format!(
                    "Holdout set {} failed its own check ({}). Fix the set, then run {}",
                    pin.name,
                    lines.join(", "),
                    self.check_command(&pin.name)
                );
                return self.block(RunState::BlockedBaseline, reason).map(Some);
            }
        }
        Ok(None)
    }

    /// Whether a run of this repo has shown on this base that the set with this hash is right.
    fn is_proven(&self, pin: &HoldoutPin) -> Result<bool, EngineError> {
        let (repo_id, base) = (&self.record.repo_id, &self.record.base_sha);
        for run in self.ledger.runs()? {
            if (&run.repo_id, &run.base_sha) == (repo_id, base)
                && history::proves_set(&self.ledger.events(&run.run_id)?, base, pin)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The command with which the owner checks a hidden test set on the base of this run.
    pub(super) fn check_command(&self, set: &Slug) -> String {
        let mut words = vec![
            "hstack",
            "check-holdout",
            self.repo.repo_id.as_str(),
            set.as_str(),
        ];
        if self.record.base_branch != self.repo.default_base_branch {
            words.extend(["--base-branch", &self.record.base_branch]);
        }
        format!("`{}`", shell_join(words))
    }

    /// Runs Tier 1 commands in a fresh checkout of a commit.
    pub(super) fn run_tier1(
        &self,
        commit: &CommitId,
        commands: &[Argv],
        allowed_failures: &[Argv],
    ) -> Result<Tier1Result, EngineError> {
        let folder = self.check_folder(commit)?;
        let allow = &self.repo.verification.sandbox_allow;
        let room = CheckRoom::open(self.repo, folder.path(), allow, self.scratch)?;
        Ok(room.run_tier1(commands, allowed_failures)?)
    }
}
