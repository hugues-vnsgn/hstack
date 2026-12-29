use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::drivers::answer::{
    Judgement, Object, Output, denials, field, is_true, names_budget, names_quota, tail,
    text_if_true,
};
use crate::drivers::attempt::{Attempt, Sight, Start, cannot_start, find_tool, tool_env};
use crate::drivers::design::{self, design_in, design_schema, no_design};
use crate::drivers::home::OwnHome;
use crate::drivers::{
    BuilderDriver, BuilderRequest, DriverError, VerifierDriver, VerifierRequest, WorkerDriver,
    WorkerTools, check_builder_request, check_common, check_model, verdict_schema,
};
use crate::os::cage::{Access, Login, LoginStore};
use crate::os::process::{Command, ProcessError, run};
use crate::pystr;
use crate::scratch::Scratch;
use crate::text::json::{self, python_text};
use crate::text::redact::redact_secrets;
use crate::types::{
    BuilderEnd, BuilderResult, DesignResult, DriverName, EffortLevel, Ended, ModelName, Vendor,
    VerifierEnd, VerifierResult,
};

const BUILDER_TOOLS: &str = "Read,Edit,Write,Glob,Grep";
const READER_TOOLS: &str = "Read,Glob,Grep";
const VERIFIER_TURNS: &str = "200";
const NO_MCP_SERVERS: &str = r#"{"mcpServers":{}}"#;

/// How long `claude` may take to save a new login.
pub(super) const RENEWAL_LIMIT: Duration = Duration::from_secs(120);

/// What `claude` calls the end of a worker whose answer never got the asked form.
const NO_FORM: &str = "error_max_structured_output_retries";

/// What `claude` calls an error that a new login can solve.
const LOGIN_ERRORS: [&str; 3] = [
    "oauth_refresh_store_refused",
    "no_credential",
    "token_revoked",
];

/// Where `claude` keeps its login if it does so in a file, in the home folder.
const LOGIN_FILE: &str = ".claude/.credentials.json";

/// The login of the user in that file. What else it holds are logins of MCP servers.
const USER_LOGIN: &str = "claudeAiOauth";

/// Claude Code.
///
/// Its login in the password store of the system is the user's own, so its `HOME` is the user's too.
/// From a file it gets a copy that it cannot renew, in a home folder of its own. Nothing is given
/// back. The engine calls [`renew_claude_login`] when that login has run out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeDriver {
    tools: WorkerTools,
}

impl ClaudeDriver {
    /// # Errors
    ///
    /// [`DriverError::Vendor`] for any vendor but Anthropic.
    pub fn new(vendor: Vendor, tools: WorkerTools) -> Result<Self, DriverError> {
        if DriverName::Claude.supports(vendor) {
            Ok(Self { tools })
        } else {
            Err(DriverError::Vendor {
                driver: DriverName::Claude,
                vendor,
            })
        }
    }

    /// Hands the brief to a caged `claude`. If it cannot start, this gives the reason.
    fn work(
        &self,
        attempt: &mut Attempt<'_>,
        sight: Sight<'_>,
        start: Start<'_>,
    ) -> Result<Result<Output, String>, DriverError> {
        let home = attempt.path_in_env("HOME");
        // Dropping it takes the copy away, however this ends.
        let (_own_home, login) = match self.tools.claude_login {
            LoginStore::Passwords => (None, in_home_of_user(&home)),
            LoginStore::File => {
                // Without a login `claude` says so itself, and that counts as a refused one.
                let copy = fs::read(home.join(LOGIN_FILE)).ok();
                let copy = copy.and_then(|file| without_renewal(&file));
                let copy = copy.as_deref().map(|copy| (Path::new(LOGIN_FILE), copy));
                (Some(OwnHome::make(attempt, copy)?), Login::OwnHome)
            }
        };
        let tried = attempt
            .confine(login, sight)
            .and_then(|tool| attempt.run(&tool, start));
        attempt.or_reason(tried)
    }
}

/// What `claude` needs of the user's home to use the password store.
fn in_home_of_user(home: &Path) -> Login {
    Login::UserHome {
        read: vec![home.join(".claude.json")],
        locks: [".oauth_refresh.lock", ".storage-write.lock"]
            .map(|name| home.join(".claude").join(name))
            .to_vec(),
    }
}

/// The login file for a worker: only the login of the user, and nothing of it that renews it. `None`
/// if there is no such login.
fn without_renewal(file: &[u8]) -> Option<Vec<u8>> {
    let mut file = json::parse(file).ok()?;
    let mut login = file.get_mut(USER_LOGIN)?.take();
    // `refreshToken` and `refreshTokenExpiresAt`.
    login
        .as_object_mut()?
        .retain(|name, _| !name.starts_with("refresh"));
    Some(json::dump(&json!({USER_LOGIN: login})).into_bytes())
}

impl WorkerDriver for ClaudeDriver {
    fn driver_name(&self) -> DriverName {
        DriverName::Claude
    }

    fn vendor(&self) -> Vendor {
        Vendor::Anthropic
    }
}

impl BuilderDriver for ClaudeDriver {
    fn run_builder(&self, request: &BuilderRequest<'_>) -> Result<BuilderResult, DriverError> {
        check_builder_request(request)?;
        check_model(self, request.model)?;
        let folder = request.artifact_dir;
        let mut attempt = Attempt::open(DriverName::Claude, folder, request.brief, &self.tools)?;
        let sight = Sight {
            cwd: request.cwd,
            cwd_access: Access::ReadWrite,
            read_files: Vec::new(),
            read_dirs: request.read_only_dirs,
        };
        let start = Start {
            args: builder_args(request),
            cwd: request.cwd,
            timeout: request.timeout,
            stdin: Some(request.brief.as_bytes()),
            on_beat: request.on_beat,
        };
        let result = match self.work(&mut attempt, sight, start)? {
            Ok(output) => read_builder(&output, folder),
            Err(reason) => attempt.builder_result(BuilderEnd::Failed, &reason),
        };
        attempt.save(&result)?;
        Ok(result)
    }

    fn run_design(&self, request: &BuilderRequest<'_>) -> Result<DesignResult, DriverError> {
        check_builder_request(request)?;
        check_model(self, request.model)?;
        let folder = request.artifact_dir;
        let mut attempt = Attempt::open(DriverName::Claude, folder, request.brief, &self.tools)?;
        design_in(request.cwd, &mut attempt, |attempt| {
            let sight = Sight {
                cwd: request.cwd,
                cwd_access: Access::ReadOnly,
                read_files: Vec::new(),
                read_dirs: request.read_only_dirs,
            };
            let start = Start {
                args: design_args(request),
                cwd: request.cwd,
                timeout: request.timeout,
                stdin: Some(request.brief.as_bytes()),
                on_beat: request.on_beat,
            };
            Ok(match self.work(attempt, sight, start)? {
                Ok(output) => read_design(&output, folder),
                Err(reason) => no_design(attempt.builder_result(BuilderEnd::Failed, &reason)),
            })
        })
    }
}

impl VerifierDriver for ClaudeDriver {
    fn run_verifier(&self, request: &VerifierRequest<'_>) -> Result<VerifierResult, DriverError> {
        check_common(request.brief, request.timeout)?;
        check_model(self, request.model)?;
        let folder = request.artifact_dir;
        let mut attempt = Attempt::open(DriverName::Claude, folder, request.brief, &self.tools)?;
        let sight = Sight {
            cwd: request.cwd,
            cwd_access: Access::ReadOnly,
            read_files: Vec::new(),
            read_dirs: request.read_only_dirs,
        };
        let start = Start {
            args: verifier_args(request),
            cwd: request.cwd,
            timeout: request.timeout,
            stdin: Some(request.brief.as_bytes()),
            on_beat: request.on_beat,
        };
        let result = match self.work(&mut attempt, sight, start)? {
            Ok(output) => read_verifier(&output, folder),
            Err(reason) => attempt.verifier_result(VerifierEnd::Failed, &reason),
        };
        attempt.save(&result)?;
        Ok(result)
    }
}

fn builder_args(request: &BuilderRequest<'_>) -> Vec<String> {
    let turns = request.max_turns.to_string();
    let budget = format!("{:.2}", request.max_budget_usd);
    let mut args = [
        "-p",
        "--model",
        request.model.as_str(),
        "--effort",
        request.effort.as_str(),
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--max-turns",
        &turns,
        "--max-budget-usd",
        &budget,
        "--tools",
        BUILDER_TOOLS,
        "--permission-mode",
        "acceptEdits",
        "--setting-sources",
        "project",
        "--strict-mcp-config",
        "--mcp-config",
        NO_MCP_SERVERS,
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(folder_setting(request.read_only_dirs));
    args
}

fn verifier_args(request: &VerifierRequest<'_>) -> Vec<String> {
    let model = (request.model, request.effort);
    let limits = ["--max-turns", VERIFIER_TURNS];
    reader_args(model, &limits, &verdict_schema(), request.read_only_dirs)
}

fn design_args(request: &BuilderRequest<'_>) -> Vec<String> {
    let model = (request.model, request.effort);
    let turns = request.max_turns.to_string();
    let budget = format!("{:.2}", request.max_budget_usd);
    let limits = ["--max-turns", &turns, "--max-budget-usd", &budget];
    reader_args(model, &limits, &design_schema(), request.read_only_dirs)
}

/// The arguments of a worker that only reads, and answers in the form of `schema`.
fn reader_args(
    (model, effort): (&ModelName, EffortLevel),
    limits: &[&str],
    schema: &Value,
    read_only_dirs: &[PathBuf],
) -> Vec<String> {
    let schema = json::dump(schema);
    let start = [
        "-p",
        "--model",
        model.as_str(),
        "--effort",
        effort.as_str(),
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
    ];
    let end = [
        "--tools",
        READER_TOOLS,
        "--restricted",
        "--strict-mcp-config",
        "--mcp-config",
        NO_MCP_SERVERS,
        "--disable-slash-commands",
        "--json-schema",
        &schema,
    ];
    let args = start.iter().chain(limits).chain(&end);
    let mut args: Vec<String> = args.map(|arg| (*arg).to_owned()).collect();
    args.extend(folder_setting(read_only_dirs));
    args
}

/// Opens folders for reading. `--add-dir` would also load the skills, subagents and commands in
/// them. This setting does not.
fn folder_setting(folders: &[PathBuf]) -> Vec<String> {
    if folders.is_empty() {
        return Vec::new();
    }
    let folders: Vec<_> = folders.iter().map(|path| path.to_string_lossy()).collect();
    let setting = json!({"permissions": {"additionalDirectories": folders}});
    vec!["--settings".to_owned(), json::dump(&setting)]
}

/// The one event that counts, and all that `claude` wrote around its events.
struct Stream {
    /// `None` unless there is exactly one result and each line is an event.
    result: Option<Object>,
    plain: String,
}

impl Stream {
    fn read(stdout: &str) -> Self {
        let mut results = Vec::new();
        let mut plain = Vec::new();
        let mut is_whole = true;
        for line in stdout.split('\n').filter(|line| !is_blank(line)) {
            match json::parse(line.as_bytes()) {
                Ok(Value::Object(event)) if event.get("type") == Some(&json!("result")) => {
                    results.push(event);
                }
                Ok(Value::Object(_)) => {}
                _ => is_whole = false,
            }
            if !pystr::strip(line).starts_with('{') {
                plain.push(line);
            }
        }
        let is_only = is_whole && results.len() == 1;
        Self {
            result: results.pop().filter(|_| is_only),
            plain: plain.join("\n"),
        }
    }
}

fn is_blank(line: &str) -> bool {
    pystr::strip(line).is_empty()
}

pub(super) fn read_builder(output: &Output, artifact_dir: &Path) -> BuilderResult {
    read(output, artifact_dir).0
}

/// Gives what a builder would have reached, and the event that says so.
fn read(output: &Output, artifact_dir: &Path) -> (BuilderResult, Option<Object>) {
    let mut stream = Stream::read(&output.stdout);
    if output.end == Ended::TimedOut {
        stream.result = None;
    }
    let answer = stream.result.as_ref();
    let denials = denials(field(answer, "permission_denials"), &["tool_name"]);
    let (end, reason) = judge(output, &stream, denials.as_deref());
    let cost = field(answer, "total_cost_usd").as_f64();
    let result = BuilderResult {
        end,
        reason: redact_secrets(&reason),
        cost_usd: cost.filter(|cost| *cost >= 0.0),
        turns: field(answer, "num_turns").as_u64(),
        duration_s: output.duration_s,
        denials: denials.unwrap_or_default(),
        session_id: field(answer, "session_id").as_str().map(str::to_owned),
        artifact_dir: artifact_dir.to_owned(),
    };
    (result, stream.result)
}

fn judge(output: &Output, stream: &Stream, denials: Option<&[String]>) -> (BuilderEnd, String) {
    let Ended::Exited(code) = output.end else {
        let reason = format!("claude did not exit within {:.1}s", output.duration_s);
        return (BuilderEnd::TimedOut, reason);
    };
    let quota = |detail| {
        (
            BuilderEnd::QuotaExhausted,
            format!("claude quota: {detail}"),
        )
    };
    let stopped = |why| (BuilderEnd::BudgetExceeded, format!("claude stopped: {why}"));
    let failed = |reason| (BuilderEnd::Failed, reason);
    let Some(answer) = &stream.result else {
        let said = format!("{}\n{}", stream.plain, output.stderr);
        let detail = tail(&said);
        if code != 0 && names_quota(&said) {
            return quota(detail);
        }
        return failed(format!(
            "claude exited {code} without one result object: {detail}"
        ));
    };
    let field = |name| field(Some(answer), name);
    let subtype = field("subtype");
    if let Some(limit @ ("error_max_budget_usd" | "error_max_turns")) = subtype.as_str() {
        return stopped(limit.to_owned());
    }
    let text = text_if_true(field("result"));
    let detail = tail(if text.is_empty() {
        &output.stderr
    } else {
        &text
    });
    let status = field("api_error_status").as_i64();
    if status == Some(429) {
        return quota(detail);
    }
    let is_success = subtype.is_null() || subtype == "success";
    if code == 0 && is_success && !is_true(field("is_error")) {
        return match denials {
            None => failed("claude permission_denials is not a list".to_owned()),
            Some([]) => (BuilderEnd::Done, "claude finished".to_owned()),
            Some(denials) => {
                let count = denials.len();
                let reason = format!("claude finished with {count} permission denials");
                (BuilderEnd::Done, reason)
            }
        };
    }
    let error = field("api_error").as_str();
    if status == Some(401) || error.is_some_and(|error| LOGIN_ERRORS.contains(&error)) {
        let reason = format!("claude login refused: {detail}");
        return (BuilderEnd::LoginRefused, reason);
    }
    if names_budget(&text) {
        return stopped(detail);
    }
    if names_quota(&format!("{text}\n{}", output.stderr)) {
        return quota(detail);
    }
    failed(format!(
        "claude failed (exit {code}, subtype {}): {detail}",
        python_text(subtype)
    ))
}

fn read_design(output: &Output, artifact_dir: &Path) -> DesignResult {
    let (mut worker, answer) = read(output, artifact_dir);
    let field = |name| field(answer.as_ref(), name);
    if worker.end == BuilderEnd::Failed && field("subtype") == NO_FORM {
        worker.end = BuilderEnd::Done;
    }
    if worker.end == BuilderEnd::Done {
        design::done(DriverName::Claude, worker, field("structured_output"))
    } else {
        no_design(worker)
    }
}

pub(super) fn read_verifier(output: &Output, artifact_dir: &Path) -> VerifierResult {
    let (ended, answer) = read(output, artifact_dir);
    let mut result = VerifierResult {
        end: VerifierEnd::Failed,
        findings: Vec::new(),
        reason: ended.reason,
        duration_s: ended.duration_s,
        denials: ended.denials,
        session_id: ended.session_id,
        artifact_dir: ended.artifact_dir,
        cost_usd: ended.cost_usd,
        unchecked: Vec::new(),
    };
    result.end = match ended.end {
        BuilderEnd::QuotaExhausted => VerifierEnd::Blocked,
        BuilderEnd::LoginRefused => VerifierEnd::LoginRefused,
        BuilderEnd::BudgetExceeded | BuilderEnd::Failed => VerifierEnd::Failed,
        BuilderEnd::TimedOut => VerifierEnd::TimedOut,
        BuilderEnd::Done => {
            let answer = field(answer.as_ref(), "structured_output");
            if answer.is_null() && !result.denials.is_empty() {
                let denied = result.denials.join(", ");
                result.reason = format!("claude gave no verdict, denied: {denied}");
                VerifierEnd::Denied
            } else {
                match Judgement::read(answer) {
                    Ok(said) => {
                        result.reason = format!("claude verdict {}", said.verdict);
                        result.findings = said.findings;
                        result.unchecked = said.unchecked;
                        VerifierEnd::Judged(said.verdict)
                    }
                    Err(problem) => {
                        result.reason = redact_secrets(&format!("malformed verdict: {problem}"));
                        VerifierEnd::Failed
                    }
                }
            }
        }
    };
    result
}

/// Lets `claude` answer one short question without a cage, so that it can save a new login.
///
/// Gives `Some` with the reason if that failed. The engine puts it into a sentence.
///
/// # Errors
///
/// If hStack must end, and if there is no temporary folder for it.
pub fn renew_claude_login(
    tools: &WorkerTools,
    scratch: &Scratch,
) -> Result<Option<String>, DriverError> {
    renew_within(RENEWAL_LIMIT, tools, scratch)
}

pub(super) fn renew_within(
    limit: Duration,
    tools: &WorkerTools,
    scratch: &Scratch,
) -> Result<Option<String>, DriverError> {
    // An empty folder of its own, because `claude` loads settings and hooks from where it starts.
    let folder = scratch.temp_folder("hstack-login-")?;
    let env = tool_env(DriverName::Claude, folder.path(), tools)?;
    let failed = |error| {
        Ok(Some(redact_secrets(&cannot_start(
            DriverName::Claude,
            &error,
        ))))
    };
    let program = match find_tool(DriverName::Claude, &env) {
        Ok(program) => program,
        Err(error) => return failed(error),
    };
    let command = Command::new(program, &env, limit)
        .args([
            "-p",
            "Reply with the word ok.",
            "--no-session-persistence",
            "--tools",
            "",
            "--setting-sources",
            "project",
            "--strict-mcp-config",
            "--mcp-config",
            NO_MCP_SERVERS,
        ])
        .cwd(folder.path());
    let output = match run(&command) {
        Ok(exit) => Output::from(exit),
        Err(error @ ProcessError::Stopped(_)) => return Err(error.into()),
        Err(error) => return failed(error.into()),
    };
    Ok(match output.end {
        Ended::Exited(0) => None,
        Ended::Exited(code) => {
            let said = tail(&(output.stdout + &output.stderr));
            Some(format!("claude exited {code}: {said}"))
        }
        Ended::TimedOut => {
            let limit = limit.as_secs();
            Some(format!("claude did not exit within {limit}s"))
        }
    })
}
