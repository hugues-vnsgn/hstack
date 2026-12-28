use crate::pystr::repr;
use crate::types::{AttemptRole, DriverName, Vendor};

/// Why a value cannot exist. Each message is the one that 0.3.1 shows for the same value.
///
/// A caller that names the value in another way, such as `--sha`, words its own message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TypesError {
    #[error("{} is not a known {kind}", repr(word))]
    UnknownWord { kind: &'static str, word: String },
    #[error(
        "run id {} must be 1-64 letters, digits, '-' or '_', starting with a letter or digit",
        repr(.0)
    )]
    RunId(String),
    #[error("{} is not a full lowercase hex commit sha", repr(.0))]
    CommitId(String),
    #[error("{} is not a lowercase slug", repr(.0))]
    Slug(String),
    #[error("{} is not a GitHub login", repr(.0))]
    GithubLogin(String),
    #[error("{} is not a https://github.com/<owner>/<repo>/issues/<n> URL", repr(.0))]
    IssueUrl(String),
    #[error("model {} must not contain whitespace", repr(.0))]
    ModelSpace(String),
    #[error("unknown model vendor for {}: expected claude-* or gemini-*", repr(.0))]
    ModelVendor(String),
    #[error("{role} driver '{driver}' cannot run model {}", repr(model))]
    DriverModel {
        role: AttemptRole,
        driver: DriverName,
        model: String,
    },
    #[error(
        "builder and verifier share vendor '{0}'; verification must be cross-vendor unless \
         allow_same_vendor_verifier = true, which makes a verifier PASS advice only"
    )]
    SameVendor(Vendor),
    #[error("read_only_dirs needs a claude builder or verifier, not only agy")]
    ReadOnlyDirs,
    /// A limit of `[budgets]` that is out of range.
    #[error("{0}")]
    Budget(&'static str),
    #[error("a command needs at least one word")]
    EmptyCommand,
    #[error("{} is not an ISO-8601 timestamp with a UTC offset", repr(.0))]
    Timestamp(String),
    #[error("reason {0}")]
    Reason(&'static str),
    /// The text stays out of the message, because it can be part of a token.
    #[error("forge token must be non-empty and single-line")]
    ForgeToken,
    /// What a pull request text lacks, as the end of a sentence that names the run.
    #[error("{0}")]
    PrDraft(&'static str),
}
