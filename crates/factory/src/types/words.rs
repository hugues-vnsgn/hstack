//! Every closed set of words that a config, the ledger or a worker's answer uses.

macro_rules! words {
    (
        $(#[$meta:meta])*
        $name:ident, $kind:literal {
            $($(#[$variant_meta:meta])* $variant:ident = $word:literal,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($(#[$variant_meta])* $variant,)+
        }

        impl $name {
            /// Every value, in the order in which 0.3.1 lists them.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)+
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                out.pad(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = $crate::types::TypesError;

            fn from_str(word: &str) -> Result<Self, Self::Err> {
                match word {
                    $($word => Ok(Self::$variant),)+
                    _ => Err(Self::Err::UnknownWord { kind: $kind, word: word.to_owned() }),
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(
                &self,
                serializer: S,
            ) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }
    };
}
pub(super) use words;

words! {
    /// Who made a model.
    Vendor, "vendor" {
        Anthropic = "anthropic",
        Google = "google",
    }
}

words! {
    /// The command-line tool that runs a model.
    DriverName, "driver" {
        Claude = "claude",
        Agy = "agy",
    }
}

impl DriverName {
    /// The vendors whose models this tool can run, in alphabetical order.
    pub const fn vendors(self) -> &'static [Vendor] {
        match self {
            Self::Claude => &[Vendor::Anthropic],
            Self::Agy => &[Vendor::Anthropic, Vendor::Google],
        }
    }

    pub fn supports(self, vendor: Vendor) -> bool {
        self.vendors().contains(&vendor)
    }
}

words! {
    /// How long a model may think.
    EffortLevel, "effort" {
        Low = "low",
        Medium = "medium",
        High = "high",
        XHigh = "xhigh",
    }
}

words! {
    /// The hStack playbook that a run follows.
    Playbook, "playbook" {
        Feature = "feature",
        BugFix = "bug-fix",
        Refactoring = "refactoring",
    }
}

impl Playbook {
    /// The step before [`Step::Build`], which ends every playbook.
    pub const fn first_step(self) -> Step {
        match self {
            Self::Feature => Step::Design,
            Self::BugFix | Self::Refactoring => Step::Test,
        }
    }
}

words! {
    /// What a builder does in one part of a run.
    Step, "step" {
        /// Read the code and answer with a plan. It changes nothing.
        Design = "design",
        /// Add tests and nothing else.
        Test = "test",
        /// Make the change.
        Build = "build",
    }
}

words! {
    /// A language for which hStack has rules.
    Language, "skill" {
        Rust = "rust",
        TypeScript = "typescript",
        Kotlin = "kotlin",
        Swift = "swift",
        Sql = "sql",
    }
}

words! {
    AttemptRole, "attempt role" {
        Builder = "builder",
        Verifier = "verifier",
    }
}

words! {
    /// The `status` of an attempt in the ledger.
    AttemptStatus, "attempt status" {
        Running = "running",
        Done = "done",
        Blocked = "blocked",
        Denied = "denied",
        Failed = "failed",
        Timeout = "timeout",
    }
}

words! {
    /// The status of an attempt that has ended.
    EndStatus, "end status" {
        Done = "done",
        Blocked = "blocked",
        Denied = "denied",
        Failed = "failed",
        Timeout = "timeout",
    }
}

impl From<EndStatus> for AttemptStatus {
    fn from(end: EndStatus) -> Self {
        match end {
            EndStatus::Done => Self::Done,
            EndStatus::Blocked => Self::Blocked,
            EndStatus::Denied => Self::Denied,
            EndStatus::Failed => Self::Failed,
            EndStatus::Timeout => Self::Timeout,
        }
    }
}

words! {
    Verdict, "verdict" {
        Pass = "PASS",
        Fail = "FAIL",
    }
}

words! {
    /// How much a verifier's finding weighs. A PASS has no blocking finding.
    Severity, "severity" {
        Blocking = "blocking",
        NonBlocking = "non-blocking",
    }
}

words! {
    /// What a rule is about that the verifier could not check.
    Concern, "concern" {
        Secrets = "secrets",
        Permissions = "permissions",
        Money = "money",
        PersonalData = "personal-data",
        Other = "other",
    }
}

words! {
    /// Whether a second vendor checks the builder's work.
    ReviewKind, "review kind" {
        CrossVendor = "cross-vendor",
        /// A PASS is advice only.
        SameVendor = "same-vendor",
    }
}

impl ReviewKind {
    pub fn of(builder: Vendor, verifier: Vendor) -> Self {
        if builder == verifier {
            Self::SameVendor
        } else {
            Self::CrossVendor
        }
    }
}

words! {
    /// How a hidden test set ended on one commit.
    HoldoutOutcome, "holdout outcome" {
        Pass = "pass",
        Fail = "fail",
        /// The commit already has a file where the set wants to put one, so nothing ran.
        Shadowed = "shadowed",
    }
}

words! {
    HoldoutColor, "holdout color" {
        Red = "red",
        Green = "green",
    }
}

words! {
    /// A write to GitHub that has begun and whose end the ledger does not know yet.
    PendingAction, "pending action" {
        Push = "push",
        PrCreate = "pr_create",
        PrMerge = "pr_merge",
    }
}

words! {
    /// The state of a pull request, as `gh` names it.
    PrState, "pull request state" {
        Open = "OPEN",
        Closed = "CLOSED",
        Merged = "MERGED",
    }
}

words! {
    /// What `sandbox_allow` of a repo config adds to the rights of a Tier 1 command.
    SandboxAllow, "sandbox_allow entry" {
        /// Listen and connect on this computer's own network address.
        Localhost = "localhost",
        /// Listen and connect on Unix sockets below its temporary folder.
        TmpdirUnixSockets = "tmpdir_unix_sockets",
        /// Write in the temporary folder that all users share.
        PrivateTmpWrite = "private_tmp_write",
        /// Start `ps` without a cage, because it needs rights that no cage can give.
        BinPsNoSandbox = "bin_ps_no_sandbox",
        /// Unpack the native library of the SQLite driver for Java where that driver wants it.
        SqliteJdbcNativeLib = "sqlite_jdbc_native_lib",
        /// Use System V shared memory and semaphores.
        SysvIpc = "sysv_ipc",
    }
}

words! {
    EventKind, "event kind" {
        Transition = "transition",
        GateResult = "gate_result",
        Override = "override",
        SafeOutputIntent = "safe_output_intent",
        SafeOutputDone = "safe_output_done",
        SafeOutputFailed = "safe_output_failed",
    }
}

words! {
    /// The `gate` of a `gate_result` event.
    GateName, "gate" {
        BaselineSetup = "baseline_setup",
        BaselineTier1 = "baseline_tier1",
        HoldoutReference = "holdout_reference",
        Builder = "builder",
        UnfinishedWork = "unfinished_work",
        Login = "login",
        DiffGate = "diff_gate",
        Format = "format",
        HeadTier1 = "head_tier1",
        /// Whether hStack accepts the design of a feature.
        Design = "design",
        /// Whether the tests of a first step show what they must.
        FirstStep = "first_step",
        Holdout = "holdout",
        Tier3 = "tier3",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TypesError;

    #[test]
    fn a_driver_runs_the_models_of_its_vendors() {
        assert_eq!(DriverName::ALL, [DriverName::Claude, DriverName::Agy]);
        assert!(DriverName::Claude.supports(Vendor::Anthropic));
        assert!(!DriverName::Claude.supports(Vendor::Google));
        assert!(DriverName::Agy.supports(Vendor::Anthropic));
        assert!(DriverName::Agy.supports(Vendor::Google));
    }

    #[test]
    fn sandbox_allow_has_exactly_these_entries() {
        let words: Vec<&str> = SandboxAllow::ALL
            .iter()
            .map(|allow| allow.as_str())
            .collect();
        assert_eq!(
            words,
            [
                "localhost",
                "tmpdir_unix_sockets",
                "private_tmp_write",
                "bin_ps_no_sandbox",
                "sqlite_jdbc_native_lib",
                "sysv_ipc",
            ]
        );
        assert_eq!(
            "network".parse::<SandboxAllow>().unwrap_err().to_string(),
            "'network' is not a known sandbox_allow entry"
        );
    }

    #[test]
    fn a_word_reads_back_as_its_value_and_nothing_else_does() {
        for effort in EffortLevel::ALL {
            assert_eq!(effort.as_str().parse(), Ok(*effort));
        }
        for word in ["", "HIGH", "high ", "max"] {
            assert_eq!(
                word.parse::<EffortLevel>(),
                Err(TypesError::UnknownWord {
                    kind: "effort",
                    word: word.to_owned()
                })
            );
        }
        assert_eq!(
            "max".parse::<EffortLevel>().unwrap_err().to_string(),
            "'max' is not a known effort"
        );
    }

    #[test]
    fn a_word_fills_a_column_and_becomes_a_json_string() {
        assert_eq!(format!("{:<6}|", EffortLevel::Low), "low   |");
        assert_eq!(
            serde_json::to_string(&Concern::PersonalData).unwrap(),
            r#""personal-data""#
        );
    }

    #[test]
    fn every_end_status_is_an_attempt_status_with_the_same_word() {
        for end in EndStatus::ALL {
            assert_eq!(AttemptStatus::from(*end).as_str(), end.as_str());
        }
        assert_eq!(EndStatus::ALL.len() + 1, AttemptStatus::ALL.len());
    }
}
