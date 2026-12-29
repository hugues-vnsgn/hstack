//! What the ledger holds about a run, its attempts and its events.

use serde::Serialize;

use crate::types::{
    AttemptRole, AttemptStatus, CommitId, DriverName, EffortLevel, EndStatus, EventKind, GateName,
    PendingAction, Playbook, ReviewKind, RunId, RunState, Slug, Step, Timestamp, Vendor, Verdict,
};

/// The most characters that `last_activity` may have.
pub const ACTIVITY_LIMIT: usize = 200;

/// How far a run is in its playbook. Each value is one that the ledger can hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// In the first step, which hStack has not accepted yet.
    First(Playbook),
    BuildFeature,
    BuildBugFix {
        /// The commit with the test that shows the bug.
        step_sha: CommitId,
    },
    BuildRefactoring {
        /// The commit with the tests that hold before and after the change.
        step_sha: CommitId,
    },
}

impl Progress {
    /// The value for these three words of the ledger, or `None` if they do not go together.
    pub fn new(playbook: Playbook, step: Step, step_sha: Option<CommitId>) -> Option<Self> {
        match (playbook, step, step_sha) {
            (playbook, step, None) if step == playbook.first_step() => Some(Self::First(playbook)),
            (Playbook::Feature, Step::Build, None) => Some(Self::BuildFeature),
            (Playbook::BugFix, Step::Build, Some(step_sha)) => Some(Self::BuildBugFix { step_sha }),
            (Playbook::Refactoring, Step::Build, Some(step_sha)) => {
                Some(Self::BuildRefactoring { step_sha })
            }
            _ => None,
        }
    }

    pub fn playbook(&self) -> Playbook {
        match self {
            Self::First(playbook) => *playbook,
            Self::BuildFeature => Playbook::Feature,
            Self::BuildBugFix { .. } => Playbook::BugFix,
            Self::BuildRefactoring { .. } => Playbook::Refactoring,
        }
    }

    pub fn step(&self) -> Step {
        match self {
            Self::First(playbook) => playbook.first_step(),
            Self::BuildFeature | Self::BuildBugFix { .. } | Self::BuildRefactoring { .. } => {
                Step::Build
            }
        }
    }

    /// The accepted commit of the step before the build. A feature has none.
    pub fn step_sha(&self) -> Option<&CommitId> {
        match self {
            Self::First(_) | Self::BuildFeature => None,
            Self::BuildBugFix { step_sha } | Self::BuildRefactoring { step_sha } => Some(step_sha),
        }
    }
}

/// One work item on its way to a pull request. A row of `runs`, in the order of its columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    pub run_id: RunId,
    pub work_item_id: Slug,
    pub repo_id: Slug,
    pub spec_path: String,
    pub spec_sha256: String,
    pub base_branch: String,
    pub base_sha: CommitId,
    pub branch_name: String,
    pub clone_path: String,
    /// The last commit of the run, or `None` before the builder's first one.
    pub head_sha: Option<CommitId>,
    pub builder_vendor: Vendor,
    pub verifier_vendor: Vendor,
    pub state: RunState,
    pub block_reason: Option<String>,
    pub pending_action: Option<PendingAction>,
    pub fix_rounds_used: u64,
    /// The commit that the owner accepted without a verifier's PASS.
    pub override_sha: Option<CommitId>,
    pub pr_number: Option<u64>,
    pub pr_url: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub allow_same_vendor_verifier: bool,
    /// `None` in a run from before 0.12.0, which followed no playbook.
    pub progress: Option<Progress>,
}

impl RunRecord {
    pub fn review(&self) -> ReviewKind {
        ReviewKind::of(self.builder_vendor, self.verifier_vendor)
    }

    /// The commit that the next worker starts from: the head, or the base before the first commit.
    pub fn clean_sha(&self) -> &CommitId {
        self.head_sha.as_ref().unwrap_or(&self.base_sha)
    }

    /// The commit that the step of the run began with: the accepted tests, or the base.
    pub fn step_start(&self) -> &CommitId {
        let tests = self.progress.as_ref().and_then(Progress::step_sha);
        tests.unwrap_or(&self.base_sha)
    }

    /// Whether the next builder goes on from a commit of the same step that failed a check.
    pub fn is_in_fix_round(&self) -> bool {
        self.fix_rounds_used > 0 && self.clean_sha() != self.step_start()
    }
}

/// Which hStack started a worker, and which rules it gave the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesStamp {
    pub hstack_version: String,
    /// The checksum of the rules, 64 lowercase hex digits.
    pub rules_sha256: String,
}

impl RulesStamp {
    /// The stamp of this program, with the checksum of the rules that it gives.
    pub fn of_this_hstack(rules_sha256: &str) -> Self {
        Self {
            hstack_version: env!("CARGO_PKG_VERSION").to_owned(),
            rules_sha256: rules_sha256.to_owned(),
        }
    }
}

/// One start of a worker. A row of `attempts`.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptRecord {
    /// Counts from 1 in each run.
    pub attempt_id: u64,
    pub run_id: RunId,
    pub role: AttemptRole,
    pub driver: DriverName,
    pub vendor: Vendor,
    pub model: String,
    pub effort: EffortLevel,
    /// What a builder committed, or what a verifier judged.
    pub head_sha: Option<CommitId>,
    pub artifact_dir: String,
    pub started_at: Timestamp,
    /// How it ended, or `None` while it runs.
    pub outcome: Option<AttemptOutcome>,
    /// What a builder did. `None` for a verifier, and in an attempt from before 0.12.0.
    pub step: Option<Step>,
    /// `None` in an attempt from before 0.12.0.
    pub rules: Option<RulesStamp>,
}

/// How an attempt ended.
#[derive(Debug, Clone, PartialEq)]
pub struct AttemptOutcome {
    pub status: EndStatus,
    /// Only a verifier that is done with a commit has one.
    pub verdict: Option<Verdict>,
    pub cost_usd: Option<f64>,
    pub duration_s: Option<f64>,
    pub finished_at: Timestamp,
}

impl AttemptRecord {
    pub fn status(&self) -> AttemptStatus {
        self.outcome
            .as_ref()
            .map_or(AttemptStatus::Running, |outcome| outcome.status.into())
    }

    pub fn verdict(&self) -> Option<Verdict> {
        self.outcome.as_ref().and_then(|outcome| outcome.verdict)
    }
}

/// A sign of life of a running worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerBeat {
    pub pid: u32,
    /// The last tool that the worker used, without secrets and at most [`ACTIVITY_LIMIT`] long.
    pub last_activity: Option<String>,
}

/// The last sign of life of an attempt, as the ledger holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptLiveness {
    pub pid: Option<u32>,
    pub heartbeat_at: Option<Timestamp>,
    pub last_activity: Option<String>,
}

/// The JSON object that says more about an event.
pub type Detail = serde_json::Map<String, serde_json::Value>;

/// Something that happened to a run. A row of `events`, and the JSON object that `hstack mcp` gives.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventRecord {
    /// Counts from 1 in each run.
    pub event_id: u64,
    pub run_id: RunId,
    pub kind: EventKind,
    pub head_sha: Option<CommitId>,
    pub from_state: Option<RunState>,
    pub to_state: Option<RunState>,
    pub detail: Detail,
    pub created_at: Timestamp,
}

impl EventRecord {
    /// The gate that a `gate_result` event is about, or `None` for any other event.
    pub fn gate(&self) -> Option<GateName> {
        if self.kind != EventKind::GateResult {
            return None;
        }
        self.detail.get("gate")?.as_str()?.parse().ok()
    }

    /// Whether the gate let the run pass. `None` if the event does not say.
    pub fn passed(&self) -> Option<bool> {
        self.detail.get("passed")?.as_bool()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(kind: EventKind, detail: serde_json::Value) -> EventRecord {
        EventRecord {
            event_id: 1,
            run_id: "run0001".parse().unwrap(),
            kind,
            head_sha: Some("b".repeat(40).parse().unwrap()),
            from_state: None,
            to_state: None,
            detail: detail.as_object().unwrap().clone(),
            created_at: "2026-12-18T10:00:00.000000+00:00".parse().unwrap(),
        }
    }

    #[test]
    fn a_run_has_a_commit_of_its_first_step_only_while_it_builds_on_it() {
        let sha: CommitId = "b".repeat(40).parse().unwrap();
        let mut possible = Vec::new();
        for playbook in Playbook::ALL {
            for step in Step::ALL {
                for step_sha in [None, Some(&sha)] {
                    let Some(made) = Progress::new(*playbook, *step, step_sha.cloned()) else {
                        continue;
                    };
                    assert_eq!(
                        (made.playbook(), made.step(), made.step_sha()),
                        (*playbook, *step, step_sha)
                    );
                    possible.push((playbook.as_str(), step.as_str(), step_sha.is_some()));
                }
            }
        }
        assert_eq!(
            possible,
            [
                ("feature", "design", false),
                ("feature", "build", false),
                ("bug-fix", "test", false),
                ("bug-fix", "build", true),
                ("refactoring", "test", false),
                ("refactoring", "build", true),
            ]
        );
    }

    #[test]
    fn an_event_knows_its_gate_and_result() {
        let red = event(
            EventKind::GateResult,
            json!({"gate": "head_tier1", "passed": false}),
        );
        assert_eq!(
            (red.gate(), red.passed()),
            (Some(GateName::HeadTier1), Some(false))
        );
        let moved = event(EventKind::Transition, json!({"gate": "head_tier1"}));
        assert_eq!((moved.gate(), moved.passed()), (None, None));
        let unknown = event(
            EventKind::GateResult,
            json!({"gate": "other", "passed": "yes"}),
        );
        assert_eq!((unknown.gate(), unknown.passed()), (None, None));
    }

    #[test]
    fn an_event_becomes_the_json_object_of_0_3_1() {
        let shown = event(
            EventKind::GateResult,
            json!({"passed": true, "gate": "diff_gate"}),
        );
        assert_eq!(
            serde_json::to_string(&shown).unwrap(),
            concat!(
                r#"{"event_id":1,"run_id":"run0001","kind":"gate_result","#,
                r#""head_sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","from_state":null,"#,
                r#""to_state":null,"detail":{"passed":true,"gate":"diff_gate"},"#,
                r#""created_at":"2026-12-18T10:00:00.000000+00:00"}"#
            )
        );
    }

    #[test]
    fn an_attempt_runs_until_it_has_an_outcome() {
        let mut attempt = AttemptRecord {
            attempt_id: 1,
            run_id: "run0001".parse().unwrap(),
            role: AttemptRole::Verifier,
            driver: DriverName::Agy,
            vendor: Vendor::Google,
            model: "gemini-4-neon".to_owned(),
            effort: EffortLevel::High,
            head_sha: None,
            artifact_dir: "/runs/run0001/attempts/verifier-1".to_owned(),
            started_at: "2026-12-18T10:01:00.000000+00:00".parse().unwrap(),
            outcome: None,
            step: None,
            rules: None,
        };
        assert_eq!(
            (attempt.status(), attempt.verdict()),
            (AttemptStatus::Running, None)
        );
        attempt.outcome = Some(AttemptOutcome {
            status: EndStatus::Done,
            verdict: Some(Verdict::Pass),
            cost_usd: None,
            duration_s: Some(12.5),
            finished_at: "2026-12-18T10:02:00.000000+00:00".parse().unwrap(),
        });
        assert_eq!(
            (attempt.status(), attempt.verdict()),
            (AttemptStatus::Done, Some(Verdict::Pass))
        );
    }
}
