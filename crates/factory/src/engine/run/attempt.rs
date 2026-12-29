use std::path::Path;
use std::time::Instant;

use crate::drivers::{OnBeat, takes_brief};
use crate::engine::EngineError;
use crate::engine::run::Work;
use crate::rules;
use crate::store::NewAttempt;
use crate::types::{
    AttemptOutcome, AttemptRole, BuilderResult, CommitId, Detail, DriverName, EndStatus,
    RulesStamp, Timestamp, Verdict, VerifierResult, WorkerBeat,
};

/// What the ledger will say about an attempt once it has ended.
pub(super) struct Ending {
    /// What a builder committed, or what a verifier judges.
    pub(super) head_sha: Option<CommitId>,
    /// What the worker reported. As long as nothing is, the attempt counts as failed.
    reported: Option<Reported>,
}

struct Reported {
    status: EndStatus,
    verdict: Option<Verdict>,
    cost_usd: Option<f64>,
    duration_s: f64,
}

/// A brief in the form that its tool takes.
pub(super) struct Fitted {
    pub(super) brief: String,
    pub(super) has_rules: bool,
    /// What the event about the worker says if the rules made the brief too large. A brief that is
    /// too large anyway fails, and its size without the rules is the one to get under.
    pub(super) about_rules: Detail,
}

impl Fitted {
    pub(super) fn new(
        driver: DriverName,
        with_rules: String,
        without: impl FnOnce() -> String,
    ) -> Self {
        let mut about_rules = Detail::new();
        if takes_brief(driver, &with_rules) {
            return Self {
                brief: with_rules,
                has_rules: true,
                about_rules,
            };
        }
        let brief = without();
        if takes_brief(driver, &brief) {
            let note = "left out, the brief is too large";
            about_rules.insert("rules".to_owned(), note.into());
        }
        Self {
            brief,
            has_rules: false,
            about_rules,
        }
    }
}

impl Ending {
    pub(super) fn built(&mut self, result: &BuilderResult) {
        self.reported = Some(Reported {
            status: result.end.status(),
            verdict: None,
            cost_usd: result.cost_usd,
            duration_s: result.duration_s,
        });
    }

    pub(super) fn reviewed(&mut self, result: &VerifierResult) {
        self.reported = Some(Reported {
            status: result.end.status(),
            verdict: result.end.verdict(),
            cost_usd: result.cost_usd,
            duration_s: result.duration_s,
        });
    }
}

impl Work<'_> {
    /// Keeps an attempt in the ledger from before `work` starts its worker until `work` is done,
    /// also if that fails or hStack must end.
    pub(super) fn attempt<T>(
        &self,
        role: AttemptRole,
        head: Option<&CommitId>,
        artifact_dir: &Path,
        work: impl FnOnce(OnBeat<'_>, &mut Ending) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let (ledger, run_id) = (self.ledger, &self.record.run_id);
        let started = Instant::now();
        let attempt = ledger.start_attempt(&NewAttempt {
            run_id,
            role,
            worker: self.repo.drivers.role(role),
            head_sha: head,
            artifact_dir,
            rules: &RulesStamp::of_this_hstack(&rules::checksum()),
        })?;
        let on_beat = |beat: &WorkerBeat| {
            // The worker goes on without it.
            let _ = ledger.beat_attempt(run_id, attempt.attempt_id, beat);
        };
        let mut ending = Ending {
            head_sha: head.cloned(),
            reported: None,
        };
        let done = work(&on_beat, &mut ending);
        let reported = ending.reported.unwrap_or_else(|| Reported {
            status: EndStatus::Failed,
            verdict: None,
            cost_usd: None,
            duration_s: started.elapsed().as_secs_f64(),
        });
        let finished = ledger.finish_attempt(
            run_id,
            attempt.attempt_id,
            ending.head_sha.as_ref(),
            AttemptOutcome {
                status: reported.status,
                verdict: reported.verdict,
                cost_usd: reported.cost_usd,
                duration_s: Some(reported.duration_s.max(0.0)),
                finished_at: Timestamp::now(),
            },
        );
        let done = done?;
        finished?;
        Ok(done)
    }
}
