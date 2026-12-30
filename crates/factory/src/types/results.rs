//! What a gate, a worker or GitHub answered.

use std::path::PathBuf;

use serde::{Serialize, Serializer};

use crate::pystr;
use crate::types::{
    Argv, CommitId, Concern, EndStatus, GithubRepo, PrState, RepoPath, Severity, TypesError,
    Verdict, words::words,
};

/// How a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It left with this code. A signal that ended it counts as its number below zero.
    Exited(i32),
    /// Its time was up, so hStack stopped it.
    TimedOut,
}

impl Ended {
    pub fn is_success(self) -> bool {
        self == Self::Exited(0)
    }
}

/// How a command of a repo ran on one commit.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandResult {
    pub command: Argv,
    pub end: Ended,
    pub stdout: String,
    pub stderr: String,
    pub duration_s: f64,
}

/// One rule that a change breaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffViolation {
    /// Empty if the rule is about the whole change.
    pub path: String,
    /// The status letter that Git gives the file, with its number, such as `M` or `R100`. Empty if
    /// Git was not asked.
    pub status: String,
    pub rule: String,
    pub detail: String,
}

/// What the Diff Gate says about a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffGateResult {
    pub changed_files: Vec<RepoPath>,
    pub violations: Vec<DiffViolation>,
}

impl DiffGateResult {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }
}

/// A Tier 1 command that the spec allows to be red on the base, and what it printed there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AllowedBaseFailure {
    pub command: String,
    pub output_tail: String,
}

/// How all Tier 1 commands ran on one commit. Commands are shell text without secrets.
#[derive(Debug, Clone, PartialEq)]
pub struct Tier1Result {
    /// One for each start, so a command that ran twice is there twice.
    pub command_results: Vec<CommandResult>,
    /// The failed test files that made a command run once more.
    pub rerun_files: Vec<String>,
    pub summary: String,
    pub allowed_failures: Vec<AllowedBaseFailure>,
    /// Those that ran. A command that ran out of time ends the list.
    pub commands: Vec<String>,
    pub failed_commands: Vec<String>,
}

impl Tier1Result {
    pub fn passed(&self) -> bool {
        self.failed_commands.is_empty()
    }
}

/// How a builder ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuilderEnd {
    Done,
    /// The account has no quota left, or its vendor asks to come back later.
    QuotaExhausted,
    /// The login needs a renewal.
    LoginRefused,
    /// It used up its turns or its money.
    BudgetExceeded,
    Failed,
    TimedOut,
}

impl BuilderEnd {
    pub fn status(self) -> EndStatus {
        match self {
            Self::Done => EndStatus::Done,
            Self::QuotaExhausted | Self::LoginRefused => EndStatus::Blocked,
            Self::BudgetExceeded | Self::Failed => EndStatus::Failed,
            Self::TimedOut => EndStatus::Timeout,
        }
    }
}

/// What a builder's tool reported. As JSON it is the `result.json` of the attempt.
#[derive(Debug, Clone, PartialEq)]
pub struct BuilderResult {
    pub end: BuilderEnd,
    pub reason: String,
    pub cost_usd: Option<f64>,
    pub turns: Option<u64>,
    pub duration_s: f64,
    /// The tool calls that the driver refused.
    pub denials: Vec<String>,
    pub session_id: Option<String>,
    pub artifact_dir: PathBuf,
}

impl Serialize for BuilderResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct File<'a> {
            status: EndStatus,
            reason: &'a str,
            cost_usd: Option<f64>,
            turns: Option<u64>,
            duration_s: f64,
            denials: &'a [String],
            session_id: Option<&'a str>,
            budget_exceeded: bool,
            quota_exhausted: bool,
            artifact_dir: &'a PathBuf,
            login_refused: bool,
        }
        File {
            status: self.end.status(),
            reason: &self.reason,
            cost_usd: self.cost_usd,
            turns: self.turns,
            duration_s: self.duration_s,
            denials: &self.denials,
            session_id: self.session_id.as_deref(),
            budget_exceeded: self.end == BuilderEnd::BudgetExceeded,
            quota_exhausted: self.end == BuilderEnd::QuotaExhausted,
            artifact_dir: &self.artifact_dir,
            login_refused: self.end == BuilderEnd::LoginRefused,
        }
        .serialize(serializer)
    }
}

words! {
    /// What a design wants to do with a file.
    FileChange, "file change" {
        Add = "add",
        Edit = "edit",
        Delete = "delete",
    }
}

/// The plan for a feature that a builder makes before it changes anything. As JSON it has exactly
/// the form that the builder is asked for. Nobody has held it against the project yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Design {
    pub files: Vec<PlannedFile>,
    /// The types, tables or messages that change.
    pub data: String,
    pub tests: Vec<PlannedTest>,
    pub risks: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedFile {
    pub path: String,
    pub change: FileChange,
    pub why: String,
}

/// A new test, or one that is there and covers the spec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedTest {
    pub path: String,
    pub proves: String,
}

/// What a builder's tool reported in the step `design`. As JSON it is the `result.json` of the
/// attempt: the fields of [`BuilderResult`] and the design.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DesignResult {
    /// [`BuilderEnd::Done`] without a design is an answer in no form that hStack can read. The
    /// `reason` says why, and another try can do better.
    #[serde(flatten)]
    pub worker: BuilderResult,
    /// Only from a worker that is done. It holds no secret.
    pub design: Option<Design>,
}

/// How a verifier ended. Only a verifier that is done has a verdict, and then it always has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifierEnd {
    Judged(Verdict),
    /// The account has no quota left, or the brief is too long for the tool.
    Blocked,
    /// The login needs a renewal.
    LoginRefused,
    /// The driver refused a tool call, so the review is not complete.
    Denied,
    Failed,
    TimedOut,
}

impl VerifierEnd {
    pub fn status(self) -> EndStatus {
        match self {
            Self::Judged(_) => EndStatus::Done,
            Self::Blocked | Self::LoginRefused => EndStatus::Blocked,
            Self::Denied => EndStatus::Denied,
            Self::Failed => EndStatus::Failed,
            Self::TimedOut => EndStatus::Timeout,
        }
    }

    pub fn verdict(self) -> Option<Verdict> {
        match self {
            Self::Judged(verdict) => Some(verdict),
            _ => None,
        }
    }
}

/// Something that a verifier wants changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifierFinding {
    pub severity: Severity,
    pub path: String,
    pub message: String,
    pub line: Option<i64>,
    /// The name of the hStack rule that the change breaks, if it is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// A rule of the spec that the verifier could not decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UncheckedRule {
    pub rule: String,
    pub reason: String,
    pub concerns: Concern,
}

/// What a verifier's tool reported. As JSON it is the `result.json` of the attempt.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifierResult {
    pub end: VerifierEnd,
    pub findings: Vec<VerifierFinding>,
    pub reason: String,
    pub duration_s: f64,
    /// The tool calls that the driver refused.
    pub denials: Vec<String>,
    pub session_id: Option<String>,
    pub artifact_dir: PathBuf,
    pub cost_usd: Option<f64>,
    pub unchecked: Vec<UncheckedRule>,
}

impl Serialize for VerifierResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct File<'a> {
            status: EndStatus,
            verdict: Option<Verdict>,
            findings: &'a [VerifierFinding],
            reason: &'a str,
            duration_s: f64,
            denials: &'a [String],
            session_id: Option<&'a str>,
            artifact_dir: &'a PathBuf,
            cost_usd: Option<f64>,
            login_refused: bool,
            unchecked: &'a [UncheckedRule],
        }
        File {
            status: self.end.status(),
            verdict: self.end.verdict(),
            findings: &self.findings,
            reason: &self.reason,
            duration_s: self.duration_s,
            denials: &self.denials,
            session_id: self.session_id.as_deref(),
            artifact_dir: &self.artifact_dir,
            cost_usd: self.cost_usd,
            login_refused: self.end == VerifierEnd::LoginRefused,
            unchecked: &self.unchecked,
        }
        .serialize(serializer)
    }
}

/// The title and the text of a pull request that hStack may open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrDraft {
    title: String,
    body: String,
}

impl PrDraft {
    /// # Errors
    ///
    /// Refuses an empty part, a title of more than one line and a NUL byte. The message is the end
    /// of a sentence, such as `PR draft for run <id> ...`.
    pub fn new(title: String, body: String) -> Result<Self, TypesError> {
        let problem = if pystr::strip(&title).is_empty() || pystr::strip(&body).is_empty() {
            "needs a non-empty title and body"
        } else if title.contains(['\r', '\n', '\0']) {
            "title must be one line with no NUL byte"
        } else if body.contains('\0') {
            "body must not contain a NUL byte"
        } else {
            return Ok(Self { title, body });
        };
        Err(TypesError::PrDraft(problem))
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn body(&self) -> &str {
        &self.body
    }
}

/// A pull request of a run and the commit it has: what `publish` opened or `merge` merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    pub head_sha: CommitId,
    pub branch_name: String,
}

/// What GitHub says about a pull request now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrInfo {
    pub number: u64,
    pub url: String,
    /// The repository in `url`. After a rename it has the new name.
    pub repo: GithubRepo,
    pub state: PrState,
    pub head_ref_oid: CommitId,
    /// The branch that it goes into.
    pub base_ref_name: String,
    /// Its branch is in a fork and not in `repo`.
    pub is_from_fork: bool,
}

/// An issue as GitHub gives it. Nothing here is checked yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubIssue {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub author_login: String,
    pub state: String,
    pub html_url: String,
    pub updated_at: String,
    pub is_pull_request: bool,
}

/// One line of `hstack doctor`, and one result of the cage's own test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

impl DoctorCheck {
    pub fn pass(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            passed: true,
            detail: detail.into(),
        }
    }

    pub fn fail(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            passed: false,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|check| check.passed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_builder_result_becomes_the_result_file_of_0_3_1() {
        let result = BuilderResult {
            end: BuilderEnd::LoginRefused,
            reason: "claude login refused: expired".to_owned(),
            cost_usd: None,
            turns: Some(4),
            duration_s: 1.5,
            denials: vec!["Bash".to_owned()],
            session_id: Some("s".to_owned()),
            artifact_dir: "/runs/r/attempts/builder-1".into(),
        };
        assert_eq!(
            serde_json::to_string(&result).unwrap(),
            concat!(
                r#"{"status":"blocked","reason":"claude login refused: expired","cost_usd":null,"#,
                r#""turns":4,"duration_s":1.5,"denials":["Bash"],"session_id":"s","#,
                r#""budget_exceeded":false,"quota_exhausted":false,"#,
                r#""artifact_dir":"/runs/r/attempts/builder-1","login_refused":true}"#
            )
        );
    }

    #[test]
    fn a_verifier_result_becomes_the_result_file_of_0_3_1() {
        let result = VerifierResult {
            end: VerifierEnd::Judged(Verdict::Fail),
            findings: vec![VerifierFinding {
                severity: Severity::Blocking,
                path: "src/app.txt".to_owned(),
                message: "wrong".to_owned(),
                line: None,
                rule: None,
            }],
            reason: "claude verdict FAIL".to_owned(),
            duration_s: 2.0,
            denials: vec![],
            session_id: None,
            artifact_dir: "/a".into(),
            cost_usd: Some(0.25),
            unchecked: vec![UncheckedRule {
                rule: "r".to_owned(),
                reason: "why".to_owned(),
                concerns: Concern::Other,
            }],
        };
        assert_eq!(
            serde_json::to_string(&result).unwrap(),
            concat!(
                r#"{"status":"done","verdict":"FAIL","findings":[{"severity":"blocking","#,
                r#""path":"src/app.txt","message":"wrong","line":null}],"#,
                r#""reason":"claude verdict FAIL","duration_s":2.0,"denials":[],"#,
                r#""session_id":null,"artifact_dir":"/a","cost_usd":0.25,"login_refused":false,"#,
                r#""unchecked":[{"rule":"r","reason":"why","concerns":"other"}]}"#
            )
        );
    }

    #[test]
    fn each_end_has_its_status() {
        for (end, status) in [
            (BuilderEnd::Done, "done"),
            (BuilderEnd::QuotaExhausted, "blocked"),
            (BuilderEnd::LoginRefused, "blocked"),
            (BuilderEnd::BudgetExceeded, "failed"),
            (BuilderEnd::Failed, "failed"),
            (BuilderEnd::TimedOut, "timeout"),
        ] {
            assert_eq!(end.status().as_str(), status);
        }
        for (end, status, verdict) in [
            (
                VerifierEnd::Judged(Verdict::Pass),
                "done",
                Some(Verdict::Pass),
            ),
            (VerifierEnd::Blocked, "blocked", None),
            (VerifierEnd::LoginRefused, "blocked", None),
            (VerifierEnd::Denied, "denied", None),
            (VerifierEnd::Failed, "failed", None),
            (VerifierEnd::TimedOut, "timeout", None),
        ] {
            assert_eq!((end.status().as_str(), end.verdict()), (status, verdict));
        }
    }

    #[test]
    fn a_pr_draft_is_a_title_line_and_a_text() {
        let draft = PrDraft::new("Title".to_owned(), "## Why\n".to_owned()).unwrap();
        assert_eq!((draft.title(), draft.body()), ("Title", "## Why\n"));
        for (title, body, problem) in [
            (" ", "body", "needs a non-empty title and body"),
            ("title", "\n", "needs a non-empty title and body"),
            (
                "one\ntwo",
                "body",
                "title must be one line with no NUL byte",
            ),
            ("title\0", "body", "title must be one line with no NUL byte"),
            ("title", "bo\0dy", "body must not contain a NUL byte"),
        ] {
            let refused = PrDraft::new(title.to_owned(), body.to_owned()).unwrap_err();
            assert_eq!(refused.to_string(), problem);
        }
    }

    #[test]
    fn a_result_passes_when_nothing_in_it_failed() {
        let check = |passed| DoctorCheck {
            name: "claude".to_owned(),
            passed,
            detail: "2.1.348".to_owned(),
        };
        assert!(
            DoctorReport {
                checks: vec![check(true)]
            }
            .passed()
        );
        assert!(
            !DoctorReport {
                checks: vec![check(true), check(false)]
            }
            .passed()
        );
        assert!(Ended::Exited(0).is_success());
        assert!(!Ended::Exited(-9).is_success());
        assert!(!Ended::TimedOut.is_success());
    }
}
