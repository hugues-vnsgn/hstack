//! The steps of a run, from its spec to VERIFIED or blocked.
//!
//! A step looks at the state in the ledger, does its work, writes the next state and gives the run
//! as it is then. No step calls the next one. So [`Work::run_to_end`] goes on in the same way after
//! a step of this process and after one that a killed hStack finished.

mod attempt;
mod baseline;
mod build;
mod change;
mod check;
mod design;
mod first_step;
pub(super) mod history;
mod review;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::load_spec_and_repo;
use crate::draft::private_spec_text;
use crate::drivers::{
    BuilderDriver, VerifierDriver, WorkerDriver, WorkerTools, make_builder_driver,
    make_verifier_driver,
};
use crate::engine::holdout::pin_sets;
use crate::engine::{EngineError, Workers, refused};
use crate::forge::{parse_github_repo, read_token};
use crate::gates::LockedTests;
use crate::git::{DepsCache, ForgeRemote, Git, Mirror, WorkerClone};
use crate::os::cage::CLAUDE_LOGIN;
use crate::os::fs::{FsError, resolve};
use crate::os::stop::{self, Stopped};
use crate::os::user;
use crate::pystr::{lines, repr};
use crate::rules::languages_of;
use crate::scratch::Scratch;
use crate::store::{Ledger, RepoLock, Transition};
use crate::text::private_paths::PathHider;
use crate::text::redact::redact_command;
use crate::types::{
    AllowedBaseFailure, AttemptRole, CommitId, Detail, EventKind, EventRecord, GateName,
    HoldoutPin, HstackHome, Language, Playbook, Progress, RepoConfig, RunId, RunRecord, RunState,
    Step, Timestamp, WorkItemSpec, WorkerConfig,
};

/// Starts a run for a spec and works on it until it is VERIFIED or blocked.
///
/// # Errors
///
/// If the spec or the repo config is not usable, if another run holds the repo, and if the base
/// cannot be fetched. Then there is no run. A later error leaves the run where it is, so
/// `hstack resume` can go on.
pub fn run_work_item(
    home: &HstackHome,
    spec: &Path,
    workers: Workers<'_>,
) -> Result<RunRecord, EngineError> {
    let (spec, repo) = load_spec_and_repo(spec, home)?;
    let hider = PathHider::new(home);
    refuse_private_spec(&spec, &hider, "")?;
    check_allowed_base_failures(&spec, &repo)?;
    let holdouts = pin_sets(home, &spec)?;
    let own = OwnDrivers::new(&repo)?;
    let (builder, verifier) = own.or(workers, &repo)?;
    let remote = base_remote(&repo)?;

    let _lock = RepoLock::acquire(home, &repo.repo_id)?;
    let ledger = Ledger::open(home.clone())?;
    let (mirror, base) = Mirror::fetch_base(home, &repo, &spec.base_branch, &remote)?;
    let record = new_run(home, &spec, &repo, base)?;
    ledger.create_run(&record)?;
    // Declared after the lock, so the folders are gone before another hStack can have the repo.
    let scratch = Scratch::for_run(home, &record.run_id);
    let work = Work {
        ledger: &ledger,
        spec: &spec,
        repo: &repo,
        mirror: &mirror,
        scratch: &scratch,
        hider: &hider,
        builder,
        verifier,
        record,
        holdouts,
        deps: None,
        feedback: None,
        tier1_summary: String::new(),
        base_failures: Vec::new(),
        resuming: false,
        login_renewed: false,
    };
    work.run_to_end()
}

fn new_run(
    home: &HstackHome,
    spec: &WorkItemSpec,
    repo: &RepoConfig,
    base_sha: CommitId,
) -> Result<RunRecord, EngineError> {
    let run_id = RunId::random();
    let now = Timestamp::now();
    Ok(RunRecord {
        work_item_id: spec.work_item_id.clone(),
        repo_id: spec.repo_id.clone(),
        spec_path: text_of(&resolve(&spec.spec_path))?,
        spec_sha256: spec.spec_sha256.clone(),
        base_branch: spec.base_branch.clone(),
        base_sha,
        branch_name: format!("hstack/{}-{}", spec.work_item_id, run_id.short()),
        clone_path: text_of(&home.worker_clone(&run_id))?,
        head_sha: None,
        builder_vendor: repo.drivers.builder().vendor(),
        verifier_vendor: repo.drivers.verifier().vendor(),
        state: RunState::Intake,
        block_reason: None,
        pending_action: None,
        fix_rounds_used: 0,
        override_sha: None,
        pr_number: None,
        pr_url: None,
        created_at: now.clone(),
        updated_at: now,
        allow_same_vendor_verifier: repo.drivers.allows_same_vendor_verifier(),
        progress: Some(match (spec.playbook, spec.design) {
            (Playbook::Feature, false) => Progress::BuildFeature,
            (playbook, _) => Progress::First(playbook),
        }),
        run_id,
    })
}

/// The ledger holds a path as text.
fn text_of(path: &Path) -> Result<String, EngineError> {
    match path.to_str() {
        Some(text) => Ok(text.to_owned()),
        None => refused(format!("{} must be UTF-8 text", path.display())),
    }
}

/// Refuses a spec that would show a private path in the pull request. `advice` ends the message.
pub(super) fn refuse_private_spec(
    spec: &WorkItemSpec,
    hider: &PathHider,
    advice: &str,
) -> Result<(), EngineError> {
    let path = &spec.spec_path;
    let text = fs::read_to_string(path).map_err(|source| FsError::new(path, source))?;
    // The body ends with the file.
    let body_starts_at = (lines(&text).len() + 1).saturating_sub(lines(&spec.body).len());
    match private_spec_text(spec, hider, body_starts_at) {
        Some(problem) => refused(format!("{}: {problem}{advice}", path.display())),
        None => Ok(()),
    }
}

/// Refuses a spec that allows a command to fail on the base which the repo config does not have.
pub(super) fn check_allowed_base_failures(
    spec: &WorkItemSpec,
    repo: &RepoConfig,
) -> Result<(), EngineError> {
    let configured = &repo.verification.tier1_commands;
    let unknown: Vec<String> = spec
        .allowed_failing_base_commands
        .iter()
        .filter(|command| !configured.contains(command))
        .map(|command| repr(&redact_command(command)))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    refused(format!(
        "spec {} lists allowed_failing_base_commands not in {} tier1_commands: {}",
        spec.spec_path.display(),
        repo.repo_id,
        unknown.join(", ")
    ))
}

/// Where the base is fetched from: the repository on GitHub that the `origin` of the owner's
/// checkout names, with the login of the forge account.
///
/// # Errors
///
/// If the checkout has no `origin` on GitHub, or the forge account has no token.
pub(super) fn base_remote(repo: &RepoConfig) -> Result<ForgeRemote, EngineError> {
    let origin = Git::new(&repo.toolchain_path).origin_url(&repo.repo_path)?;
    let url = parse_github_repo(&origin)?.https_url();
    let token = read_token(&repo.forge_account, &repo.toolchain_path)?;
    Ok(ForgeRemote { url, token })
}

/// The drivers that the repo config names.
pub(super) struct OwnDrivers {
    builder: Box<dyn BuilderDriver>,
    verifier: Box<dyn VerifierDriver>,
}

impl OwnDrivers {
    pub(super) fn new(repo: &RepoConfig) -> Result<Self, EngineError> {
        let (builder, verifier) = (repo.drivers.builder(), repo.drivers.verifier());
        let tools = worker_tools(repo)?;
        Ok(Self {
            builder: make_builder_driver(builder.driver(), builder.vendor(), tools.clone())?,
            verifier: make_verifier_driver(verifier.driver(), verifier.vendor(), tools)?,
        })
    }

    /// The workers of the caller where it gave some, and these for the others.
    ///
    /// # Errors
    ///
    /// If one of the caller's is not of the kind that the repo config names.
    pub(super) fn or<'a>(
        &'a self,
        workers: Workers<'a>,
        repo: &RepoConfig,
    ) -> Result<(&'a dyn BuilderDriver, &'a dyn VerifierDriver), EngineError> {
        let builder = workers.builder.unwrap_or(&*self.builder);
        let verifier = workers.verifier.unwrap_or(&*self.verifier);
        check_driver(AttemptRole::Builder, builder, repo.drivers.builder())?;
        check_driver(AttemptRole::Verifier, verifier, repo.drivers.verifier())?;
        Ok((builder, verifier))
    }
}

fn check_driver(
    role: AttemptRole,
    driver: &(impl WorkerDriver + ?Sized),
    config: &WorkerConfig,
) -> Result<(), EngineError> {
    let (name, vendor) = (driver.driver_name(), driver.vendor());
    if (name, vendor) == (config.driver(), config.vendor()) {
        return Ok(());
    }
    refused(format!(
        "{role} driver is {name} ({vendor}) but the repo config names {} ({})",
        config.driver(),
        config.vendor()
    ))
}

fn worker_tools(repo: &RepoConfig) -> Result<WorkerTools, EngineError> {
    Ok(WorkerTools {
        toolchain: repo.toolchain_path.clone(),
        user_home: user::home()?,
        claude_login: CLAUDE_LOGIN,
    })
}

/// A run that this process works on. The caller holds the lock of the repo.
pub(super) struct Work<'a> {
    pub(super) ledger: &'a Ledger,
    pub(super) spec: &'a WorkItemSpec,
    pub(super) repo: &'a RepoConfig,
    pub(super) mirror: &'a Mirror,
    pub(super) scratch: &'a Scratch,
    pub(super) hider: &'a PathHider,
    pub(super) builder: &'a dyn BuilderDriver,
    pub(super) verifier: &'a dyn VerifierDriver,
    /// As the ledger holds it.
    pub(super) record: RunRecord,
    pub(super) holdouts: Vec<HoldoutPin>,
    pub(super) deps: Option<DepsCache>,
    /// Why the last commit failed, for the next builder.
    pub(super) feedback: Option<String>,
    /// How Tier 1 ran on the head, for the verifier.
    pub(super) tier1_summary: String,
    pub(super) base_failures: Vec<AllowedBaseFailure>,
    /// Whether an earlier process began the run. Then its clone exists.
    pub(super) resuming: bool,
    /// Whether the login was renewed for the last attempt. A second refusal then counts.
    pub(super) login_renewed: bool,
}

impl Work<'_> {
    /// Takes one step after the other until the run is in a state in which none follows.
    ///
    /// # Errors
    ///
    /// Leaves the run in the state of the step that failed.
    pub(super) fn run_to_end(mut self) -> Result<RunRecord, EngineError> {
        loop {
            let step = match self.record.state {
                RunState::Intake => Self::begin,
                RunState::BaselineChecking => Self::check_baseline,
                RunState::Executing if self.step() == Step::Design => Self::design,
                RunState::Executing => Self::build,
                RunState::DiffGate => Self::gate_change,
                RunState::Tier1Checking => Self::check_head,
                RunState::Tier3Reviewing => Self::review,
                RunState::Verified
                | RunState::PrOpened
                | RunState::Merged
                | RunState::BlockedBaseline
                | RunState::BlockedBuilderQuota
                | RunState::BlockedDiffGate
                | RunState::BlockedCircuitBreaker
                | RunState::BlockedVerifierUnavailable
                | RunState::BlockedPrDrifted
                | RunState::FailedWorker
                | RunState::Aborted => return Ok(self.record),
            };
            // A step can write to the ledger before it starts a program that would notice this.
            if let Some(signal) = stop::signal() {
                return Err(Stopped(signal).into());
            }
            self.record = step(&mut self)?;
        }
    }

    /// Moves the run on from the state in which this process has it. It keeps its head and its
    /// count of fix rounds unless `step` names others.
    fn advance(&self, step: Transition) -> Result<RunRecord, EngineError> {
        let run = &self.record;
        let step = Transition {
            from: Some(run.state),
            head_sha: step.head_sha.or_else(|| run.head_sha.clone()),
            fix_rounds_used: step.fix_rounds_used.or(Some(run.fix_rounds_used)),
            ..step
        };
        Ok(self.ledger.transition(&run.run_id, step)?)
    }

    fn block(&self, to: RunState, reason: String) -> Result<RunRecord, EngineError> {
        self.advance(Transition {
            block_reason: Some(reason),
            ..Transition::to(to)
        })
    }

    fn events(&self) -> Result<Vec<EventRecord>, EngineError> {
        Ok(self.ledger.events(&self.record.run_id)?)
    }

    fn record_gate(&self, sha: Option<&CommitId>, detail: Value) -> Result<(), EngineError> {
        let (run_id, kind) = (&self.record.run_id, EventKind::GateResult);
        Ok(self
            .ledger
            .record_event(run_id, kind, sha, fields(detail))?)
    }

    /// Notes the result of a gate with a text about it, and what else there is to say.
    fn record_summary(
        &self,
        gate: GateName,
        sha: &CommitId,
        passed: bool,
        summary: &str,
        more: Value,
    ) -> Result<(), EngineError> {
        let mut detail =
            fields(serde_json::json!({"gate": gate, "passed": passed, "summary": summary}));
        detail.extend(fields(more));
        self.record_gate(Some(sha), detail.into())
    }

    fn worker_clone(&self) -> WorkerClone<'_> {
        WorkerClone {
            mirror: self.mirror,
            path: Path::new(&self.record.clone_path),
            branch: &self.record.branch_name,
        }
    }

    /// The end of the message of each commit that this round makes.
    fn commit_note(&self) -> String {
        let run = &self.record;
        format!(
            "hStack run {}, work item {}, round {}.",
            run.run_id,
            self.spec.work_item_id,
            run.fix_rounds_used + 1
        )
    }

    fn head(&self) -> Result<&CommitId, EngineError> {
        let run = &self.record;
        match &run.head_sha {
            Some(head) => Ok(head),
            None => refused(format!(
                "run {} has no head_sha in {}",
                run.run_id, run.state
            )),
        }
    }

    /// A run from before 0.12.0 follows no playbook. It works as a feature that is being built.
    fn playbook(&self) -> Playbook {
        let progress = self.record.progress.as_ref();
        progress.map_or(Playbook::Feature, Progress::playbook)
    }

    fn step(&self) -> Step {
        let progress = self.record.progress.as_ref();
        progress.map_or(Step::Build, Progress::step)
    }

    /// The tests of the first step, once they are accepted.
    fn locked_tests(&self) -> Result<Option<LockedTests>, EngineError> {
        let step_sha = self.record.progress.as_ref().and_then(Progress::step_sha);
        let tests = step_sha
            .map(|step_sha| LockedTests::of_step(self.mirror, &self.record.base_sha, step_sha));
        Ok(tests.transpose()?)
    }

    /// The languages whose rules the workers get: those that the repo config names, or else those
    /// of the files at the base.
    fn languages(&self) -> Result<Vec<Language>, EngineError> {
        match &self.repo.skills {
            Some(named) => Ok(named.clone()),
            None => Ok(languages_of(&self.mirror.files(&self.record.base_sha)?)),
        }
    }

    /// Where the evidence of the next attempt goes.
    fn artifact_dir(&self, role: AttemptRole) -> Result<PathBuf, EngineError> {
        let run_id = &self.record.run_id;
        let kind = folder_kind(role, Some(self.step()));
        let attempts = self.ledger.attempts(run_id)?;
        let done = attempts
            .iter()
            .map(|done| folder_kind(done.role, done.step));
        let number = done.filter(|done| *done == kind).count() + 1;
        let attempts = self.ledger.home().run(run_id).join("attempts");
        Ok(attempts.join(format!("{kind}-{number}")))
    }
}

/// The name of the folder of an attempt, without its number. A builder from before 0.12.0 has no
/// step.
fn folder_kind(role: AttemptRole, step: Option<Step>) -> &'static str {
    match (role, step) {
        (AttemptRole::Verifier, _) => "verifier",
        (AttemptRole::Builder, Some(step @ (Step::Design | Step::Test))) => step.as_str(),
        (AttemptRole::Builder, Some(Step::Build) | None) => "builder",
    }
}

/// The detail of an event, which `json!` made.
pub(super) fn fields(object: Value) -> Detail {
    match object {
        Value::Object(fields) => fields,
        other => unreachable!("the detail of an event is an object and not {other}"),
    }
}

/// Gives the text of an error that the run can note down. A stop of hStack stays an error.
fn unless_stopped<T>(tried: Result<T, EngineError>) -> Result<Result<T, String>, EngineError> {
    match tried {
        Err(error) if Stopped::cause_of(&error).is_none() => Ok(Err(error.to_string())),
        other => other.map(Ok),
    }
}
