use crate::types::words::words;

words! {
    /// Where a run stands.
    RunState, "run state" {
        Intake = "INTAKE",
        BaselineChecking = "BASELINE_CHECKING",
        Executing = "EXECUTING",
        DiffGate = "DIFF_GATE",
        Tier1Checking = "TIER1_CHECKING",
        Tier3Reviewing = "TIER3_REVIEWING",
        Verified = "VERIFIED",
        PrOpened = "PR_OPENED",
        Merged = "MERGED",
        BlockedBaseline = "BLOCKED_BASELINE",
        BlockedBuilderQuota = "BLOCKED_BUILDER_QUOTA",
        BlockedDiffGate = "BLOCKED_DIFF_GATE",
        BlockedCircuitBreaker = "BLOCKED_CIRCUIT_BREAKER",
        BlockedVerifierUnavailable = "BLOCKED_VERIFIER_UNAVAILABLE",
        BlockedPrDrifted = "BLOCKED_PR_DRIFTED",
        FailedWorker = "FAILED_WORKER",
        Aborted = "ABORTED",
    }
}

impl RunState {
    /// The states that a run in this state can move to. In the first step of a playbook it has a few
    /// others, and not the way to a review. From `EXECUTING` it can also begin its next fix round,
    /// in each step. [`Ledger::transition`](crate::store::Ledger::transition) knows them.
    pub const fn next(self) -> &'static [Self] {
        match self {
            Self::Intake => &[Self::BaselineChecking, Self::Aborted],
            Self::BaselineChecking => &[Self::Executing, Self::BlockedBaseline, Self::Aborted],
            Self::Executing => &[
                Self::DiffGate,
                Self::BlockedBuilderQuota,
                Self::BlockedCircuitBreaker,
                Self::FailedWorker,
                Self::Aborted,
            ],
            Self::DiffGate => &[Self::Tier1Checking, Self::BlockedDiffGate, Self::Aborted],
            Self::Tier1Checking => &[
                Self::Tier3Reviewing,
                Self::Executing,
                Self::BlockedBaseline,
                Self::BlockedCircuitBreaker,
                Self::Aborted,
            ],
            Self::Tier3Reviewing => &[
                Self::Verified,
                Self::Executing,
                Self::BlockedCircuitBreaker,
                Self::BlockedVerifierUnavailable,
                Self::Aborted,
            ],
            Self::Verified => &[Self::PrOpened, Self::Aborted],
            Self::PrOpened => &[Self::BlockedPrDrifted, Self::Merged, Self::Aborted],
            Self::BlockedBuilderQuota => &[Self::Executing, Self::Aborted],
            Self::BlockedVerifierUnavailable => {
                &[Self::Tier3Reviewing, Self::Verified, Self::Aborted]
            }
            Self::Merged
            | Self::BlockedBaseline
            | Self::BlockedDiffGate
            | Self::BlockedCircuitBreaker
            | Self::BlockedPrDrifted
            | Self::FailedWorker
            | Self::Aborted => &[],
        }
    }

    pub fn can_move_to(self, to: Self) -> bool {
        self.next().contains(&to)
    }

    /// Whether a builder, a check or a review is still to come before the run is verified.
    pub const fn is_unfinished(self) -> bool {
        match self {
            Self::Intake
            | Self::BaselineChecking
            | Self::Executing
            | Self::DiffGate
            | Self::Tier1Checking
            | Self::Tier3Reviewing
            | Self::BlockedBuilderQuota
            | Self::BlockedVerifierUnavailable => true,
            Self::Verified
            | Self::PrOpened
            | Self::Merged
            | Self::BlockedBaseline
            | Self::BlockedDiffGate
            | Self::BlockedCircuitBreaker
            | Self::BlockedPrDrifted
            | Self::FailedWorker
            | Self::Aborted => false,
        }
    }

    /// Whether a run in this state never moves again.
    pub const fn is_final(self) -> bool {
        self.next().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::RunState::{self, *};

    const RFC_EDGES: [(RunState, RunState); 33] = [
        (Intake, BaselineChecking),
        (BaselineChecking, Executing),
        (BaselineChecking, BlockedBaseline),
        (Executing, DiffGate),
        (Executing, BlockedBuilderQuota),
        (Executing, BlockedCircuitBreaker),
        (Executing, FailedWorker),
        (BlockedBuilderQuota, Executing),
        (DiffGate, Tier1Checking),
        (DiffGate, BlockedDiffGate),
        (Tier1Checking, Tier3Reviewing),
        (Tier1Checking, Executing),
        (Tier1Checking, BlockedBaseline),
        (Tier1Checking, BlockedCircuitBreaker),
        (Tier3Reviewing, Verified),
        (Tier3Reviewing, Executing),
        (Tier3Reviewing, BlockedCircuitBreaker),
        (Tier3Reviewing, BlockedVerifierUnavailable),
        (BlockedVerifierUnavailable, Tier3Reviewing),
        (BlockedVerifierUnavailable, Verified),
        (Verified, PrOpened),
        (PrOpened, BlockedPrDrifted),
        (PrOpened, Merged),
        (PrOpened, Aborted),
        (Intake, Aborted),
        (BaselineChecking, Aborted),
        (Executing, Aborted),
        (DiffGate, Aborted),
        (Tier1Checking, Aborted),
        (Tier3Reviewing, Aborted),
        (Verified, Aborted),
        (BlockedBuilderQuota, Aborted),
        (BlockedVerifierUnavailable, Aborted),
    ];

    #[test]
    fn there_are_exactly_the_seventeen_rfc_states() {
        let words: Vec<&str> = RunState::ALL.iter().map(|state| state.as_str()).collect();
        assert_eq!(
            words,
            [
                "INTAKE",
                "BASELINE_CHECKING",
                "EXECUTING",
                "DIFF_GATE",
                "TIER1_CHECKING",
                "TIER3_REVIEWING",
                "VERIFIED",
                "PR_OPENED",
                "MERGED",
                "BLOCKED_BASELINE",
                "BLOCKED_BUILDER_QUOTA",
                "BLOCKED_DIFF_GATE",
                "BLOCKED_CIRCUIT_BREAKER",
                "BLOCKED_VERIFIER_UNAVAILABLE",
                "BLOCKED_PR_DRIFTED",
                "FAILED_WORKER",
                "ABORTED",
            ]
        );
        assert_eq!("VERIFIED".parse(), Ok(Verified));
        assert_eq!(Merged.to_string(), "MERGED");
    }

    #[test]
    fn a_run_moves_along_the_rfc_edges_and_no_others() {
        for from in RunState::ALL {
            for to in RunState::ALL {
                assert_eq!(
                    from.can_move_to(*to),
                    RFC_EDGES.contains(&(*from, *to)),
                    "{from} -> {to}"
                );
            }
        }
    }

    #[test]
    fn illegal_moves_are_refused() {
        for (from, to) in [
            (Executing, Verified),
            (Intake, Merged),
            (Intake, Executing),
            (DiffGate, Tier3Reviewing),
            (Tier1Checking, Verified),
            (Verified, Merged),
            (BlockedDiffGate, Tier1Checking),
            (Merged, PrOpened),
            (Aborted, Intake),
            (Verified, Verified),
        ] {
            assert!(!from.can_move_to(to), "{from} -> {to}");
        }
    }

    #[test]
    fn final_states_have_no_exit() {
        let finals: Vec<RunState> = RunState::ALL
            .iter()
            .copied()
            .filter(|state| state.is_final())
            .collect();
        assert_eq!(
            finals,
            [
                Merged,
                BlockedBaseline,
                BlockedDiffGate,
                BlockedCircuitBreaker,
                BlockedPrDrifted,
                FailedWorker,
                Aborted,
            ]
        );
    }
}
