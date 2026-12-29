use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::drivers::answer::{
    Judgement, Object, Output, denial, denials, field, is_true, names_quota, repr, tail,
    text_if_true,
};
use crate::drivers::attempt::{Attempt, Sight, Start};
use crate::drivers::design::{self, design_in, design_schema, no_design};
use crate::drivers::{
    BuilderDriver, BuilderRequest, DriverError, VerifierDriver, VerifierRequest, WorkerDriver,
    WorkerTools, check_builder_request, check_common, check_model, verdict_schema,
};
use crate::os::cage::Access;
use crate::os::fs::{
    FsError, create_private_folder, read_beneath, remove_folder, resolve, write_atomic,
};
use crate::os::process::{Command, Env, Exit, ProcessError, run, run_caged};
use crate::os::stop::Stopped;
use crate::pystr;
use crate::text::json::{self, python_text};
use crate::text::redact::redact_secrets;
use crate::types::{
    BuilderEnd, BuilderResult, DesignResult, DriverName, EffortLevel, Ended, ModelName, Vendor,
    VerifierEnd, VerifierResult,
};

/// The home folder of `agy`, in the folder of an attempt.
pub(super) const HOME: &str = "home";

/// Where `agy` keeps its login, in the home folder.
const LOGIN: [&str; 3] = [".gemini", "antigravity-cli", "antigravity-oauth-token"];
const LOGIN_LIMIT: usize = 65_536;

/// `agy` gets the brief as an argument, which can hold only so many bytes.
pub const AGY_BRIEF_LIMIT: usize = 128_000;

/// How long `agy` may take to tell its quota.
const QUOTA_LIMIT: Duration = Duration::from_secs(30);

const NO_COMMANDS: &str = r#"{"permissions":{"deny":["command(*)"]}}"#;

/// Google Antigravity. It gets a home folder of its own with a copy of the login. If it renews the
/// login, the driver copies the new one back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyDriver {
    vendor: Vendor,
    tools: WorkerTools,
}

/// The work for one start of `agy`.
struct Job<'a> {
    brief: &'a str,
    model_id: &'a str,
    /// What `agy` gets behind the brief and the model.
    more_args: Vec<String>,
    cwd: &'a Path,
    timeout: Duration,
    on_beat: Option<super::OnBeat<'a>>,
    /// The form of the answer, if it has one.
    form: Option<Form>,
}

/// The form of an answer, and the file in the folder of the attempt that tells `agy`.
struct Form {
    path: PathBuf,
    schema: Value,
}

impl<'a> Job<'a> {
    /// Work in plan mode, where `agy` changes nothing.
    fn planning(
        brief: &'a str,
        model_id: &'a str,
        cwd: &'a Path,
        timeout: Duration,
        form: Form,
    ) -> Self {
        Self {
            brief,
            model_id,
            more_args: [
                "--mode",
                "plan",
                "--output-format",
                "stream-json",
                "--json-schema",
                &form.path.to_string_lossy(),
                "--print-timeout",
                &print_timeout(timeout),
            ]
            .map(str::to_owned)
            .to_vec(),
            cwd,
            timeout,
            on_beat: None,
            form: Some(form),
        }
    }
}

/// Why there is no output of `agy`.
enum NoOutput {
    NoQuota(String),
    Failed(String),
}

impl AgyDriver {
    /// # Errors
    ///
    /// [`DriverError::Vendor`] if `agy` runs no model of that vendor.
    pub fn new(vendor: Vendor, tools: WorkerTools) -> Result<Self, DriverError> {
        if DriverName::Agy.supports(vendor) {
            Ok(Self { vendor, tools })
        } else {
            Err(DriverError::Vendor {
                driver: DriverName::Agy,
                vendor,
            })
        }
    }

    /// Hands the brief to a caged `agy` with a copy of the login, if there is quota left.
    fn work(
        &self,
        attempt: &mut Attempt<'_>,
        job: Job<'_>,
    ) -> Result<Result<Output, NoOutput>, DriverError> {
        // Dropping it takes the copy away, however this ends.
        let login = LoginCopy::make(attempt)?;
        let home = login.home.clone().into_os_string();
        attempt.env.insert("HOME".to_owned(), home);
        let on = "true".into();
        attempt
            .env
            .insert("AGY_CLI_DISABLE_AUTO_UPDATE".to_owned(), on);
        let sight = Sight {
            cwd: job.cwd,
            cwd_access: Access::ReadWrite,
            read_files: match &job.form {
                Some(form) => vec![form.path.clone(), attempt.folder.join("brief.md")],
                None => Vec::new(),
            },
            read_dirs: &[],
        };
        let tool = match attempt.or_reason(attempt.confine(sight))? {
            Ok(tool) => tool,
            Err(reason) => return Ok(Err(NoOutput::Failed(reason))),
        };
        let quota = ask_quota(
            job.model_id,
            &tool.program,
            &attempt.env,
            job.cwd,
            |command| run_caged(command, &tool.cage, None),
        )
        .map_err(ProcessError::from)?;
        attempt.write("quota.json", &(json::dump(&quota.as_json()) + "\n"))?;
        if let AgyQuota::Exhausted(limits) = quota {
            let reason = format!("agy quota exhausted: {limits}");
            return Ok(Err(NoOutput::NoQuota(reason)));
        }
        if let Some(form) = &job.form {
            write_atomic(
                &form.path,
                (json::dump_pretty(&form.schema) + "\n").as_bytes(),
            )?;
        }
        let mut args = ["-p", job.brief, "--model", job.model_id]
            .map(str::to_owned)
            .to_vec();
        args.extend(job.more_args);
        let start = Start {
            args,
            cwd: job.cwd,
            timeout: job.timeout,
            stdin: None,
            on_beat: job.on_beat,
        };
        let ran = attempt.or_reason(attempt.run(&tool, start))?;
        Ok(ran.map_err(NoOutput::Failed))
    }
}

impl WorkerDriver for AgyDriver {
    fn driver_name(&self) -> DriverName {
        DriverName::Agy
    }

    fn vendor(&self) -> Vendor {
        self.vendor
    }
}

impl BuilderDriver for AgyDriver {
    /// Asks for the quota first, and does not start a builder without any.
    fn run_builder(&self, request: &BuilderRequest<'_>) -> Result<BuilderResult, DriverError> {
        check_builder_request(request)?;
        check_model(self, request.model)?;
        let model_id = agy_model_id(request.model, request.effort)?;
        let folder = request.artifact_dir;
        let mut attempt = Attempt::open(DriverName::Agy, folder, request.brief, &self.tools)?;
        let limit = print_timeout(request.timeout);
        let job = Job {
            brief: request.brief,
            model_id: &model_id,
            more_args: [
                "--mode",
                "accept-edits",
                "--settings",
                NO_COMMANDS,
                "--disable-slash-commands",
                "--output-format",
                "stream-json",
                "--print-timeout",
                &limit,
            ]
            .map(str::to_owned)
            .to_vec(),
            cwd: request.cwd,
            timeout: request.timeout,
            on_beat: request.on_beat,
            form: None,
        };
        let done = match unfit("builder brief", request.brief) {
            Some(reason) => Err(NoOutput::Failed(reason)),
            None => self.work(&mut attempt, job)?,
        };
        let result = match done {
            Ok(output) => read_builder(&output, folder),
            Err(NoOutput::NoQuota(reason)) => {
                attempt.builder_result(BuilderEnd::QuotaExhausted, &reason)
            }
            Err(NoOutput::Failed(reason)) => attempt.builder_result(BuilderEnd::Failed, &reason),
        };
        attempt.save(&result)?;
        Ok(result)
    }

    /// Asks for the quota first, and does not start a worker without any.
    fn run_design(&self, request: &BuilderRequest<'_>) -> Result<DesignResult, DriverError> {
        check_builder_request(request)?;
        check_model(self, request.model)?;
        let model_id = agy_model_id(request.model, request.effort)?;
        let folder = request.artifact_dir;
        let mut attempt = Attempt::open(DriverName::Agy, folder, request.brief, &self.tools)?;
        let job = Job {
            on_beat: request.on_beat,
            ..Job::planning(
                request.brief,
                &model_id,
                request.cwd,
                request.timeout,
                Form {
                    path: folder.join("design.schema.json"),
                    schema: design_schema(),
                },
            )
        };
        design_in(request.cwd, &mut attempt, |attempt| {
            let refused = unfit("design brief", request.brief)
                .or_else(|| own_command("design brief", request.brief));
            let done = match refused {
                Some(reason) => Err(NoOutput::Failed(reason)),
                None => self.work(attempt, job)?,
            };
            Ok(match done {
                Ok(output) => read_design(&output, folder),
                Err(NoOutput::NoQuota(reason)) => {
                    no_design(attempt.builder_result(BuilderEnd::QuotaExhausted, &reason))
                }
                Err(NoOutput::Failed(reason)) => {
                    no_design(attempt.builder_result(BuilderEnd::Failed, &reason))
                }
            })
        })
    }
}

impl VerifierDriver for AgyDriver {
    /// Asks for the quota first, and does not start a verifier without any.
    fn run_verifier(&self, request: &VerifierRequest<'_>) -> Result<VerifierResult, DriverError> {
        check_common(request.brief, request.timeout)?;
        check_model(self, request.model)?;
        let model_id = agy_model_id(request.model, request.effort)?;
        let folder = request.artifact_dir;
        let mut attempt = Attempt::open(DriverName::Agy, folder, request.brief, &self.tools)?;
        let job = Job {
            on_beat: request.on_beat,
            ..Job::planning(
                request.brief,
                &model_id,
                request.cwd,
                request.timeout,
                Form {
                    path: folder.join("verdict.schema.json"),
                    schema: verdict_schema(),
                },
            )
        };
        let result = if let Some(reason) = unfit("review brief", request.brief) {
            attempt.verifier_result(VerifierEnd::Blocked, &reason)
        } else if let Some(reason) = own_command("verifier brief", request.brief) {
            attempt.verifier_result(VerifierEnd::Failed, &reason)
        } else {
            match self.work(&mut attempt, job)? {
                Ok(output) => read_verifier(&output, folder),
                Err(NoOutput::NoQuota(reason)) => {
                    attempt.verifier_result(VerifierEnd::Blocked, &reason)
                }
                Err(NoOutput::Failed(reason)) => {
                    attempt.verifier_result(VerifierEnd::Failed, &reason)
                }
            }
        };
        attempt.save(&result)?;
        Ok(result)
    }
}

fn print_timeout(timeout: Duration) -> String {
    format!("{}s", timeout.as_secs())
}

/// Why `agy` cannot take such a brief as an argument.
fn unfit(what: &str, brief: &str) -> Option<String> {
    let size = brief.len();
    if size > AGY_BRIEF_LIMIT {
        Some(format!(
            "{what} is {size} bytes, over the {AGY_BRIEF_LIMIT}-byte agy argv cap"
        ))
    } else if brief.contains('\0') {
        Some(format!(
            "{what} holds a NUL byte, which agy argv cannot carry"
        ))
    } else {
        None
    }
}

/// Why `agy` in plan mode would take a brief for one of its own commands.
fn own_command(what: &str, brief: &str) -> Option<String> {
    let is_command = pystr::strip(brief).starts_with('/');
    is_command.then(|| format!("{what} must not start with '/'"))
}

/// A home folder for one start of `agy`, with nothing in it but a copy of the user's login.
///
/// Dropping it gives a renewed login back to the user and deletes the folder.
struct LoginCopy {
    home: PathBuf,
    /// The login of the user, and what it held when it was copied.
    owner: PathBuf,
    copied: Vec<u8>,
}

impl LoginCopy {
    fn make(attempt: &Attempt<'_>) -> Result<Self, DriverError> {
        let login: PathBuf = LOGIN.iter().collect();
        let owner = Path::new(&attempt.env["HOME"]).join(&login);
        let copied = std::fs::read(&owner).map_err(|source| {
            let reason = FsError::new(&owner, source).reason();
            let owner = owner.display();
            DriverError::Refused(format!("agy login token unreadable ({reason}) at {owner}"))
        })?;
        if copied.is_empty() {
            let owner = owner.display();
            return Err(DriverError::Refused(format!(
                "agy login token is empty at {owner}"
            )));
        }
        let home = resolve(attempt.folder).join(HOME);
        // A killed hStack can have left one.
        let is_free = remove_home(&home);
        // Until the copy is there, nothing may be given back. A login in the old home is not one
        // that this start has renewed.
        if let Err(error) = fill_home(&home, &login, &copied) {
            if is_free {
                remove_home(&home);
            }
            return Err(error.into());
        }
        Ok(Self {
            home,
            owner,
            copied,
        })
    }

    /// Gives a renewed login to the user, unless the user's own has changed since the copy.
    ///
    /// The worker could have put anything in its place. So only a plain file with a JSON object
    /// counts, and no link is followed.
    fn give_back(&self) {
        let login: PathBuf = LOGIN.iter().collect();
        let Some(renewed) = read_beneath(&self.home, &login, LOGIN_LIMIT) else {
            return;
        };
        let is_login = matches!(json::parse(&renewed), Ok(Value::Object(_)));
        let is_unchanged = || std::fs::read(&self.owner).is_ok_and(|now| now == self.copied);
        if renewed != self.copied && is_login && is_unchanged() {
            let _ = write_atomic(&self.owner, &renewed);
        }
    }
}

fn fill_home(home: &Path, login: &Path, copied: &[u8]) -> Result<(), FsError> {
    let mut folder = home.to_owned();
    create_private_folder(&folder)?;
    for name in &LOGIN[..LOGIN.len() - 1] {
        folder.push(name);
        create_private_folder(&folder)?;
    }
    write_atomic(&home.join(login), copied)
}

impl Drop for LoginCopy {
    fn drop(&mut self) {
        self.give_back();
        remove_home(&self.home);
    }
}

/// Says whether it is gone.
pub(super) fn remove_home(home: &Path) -> bool {
    let is_gone = remove_folder(home);
    if !is_gone {
        let home = home.display();
        log::warn!("cannot remove the copy of the agy login in {home}");
    }
    is_gone
}

/// What `agy usage` says about the models of one vendor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyQuota {
    Left,
    /// Which limits are used up, and when each one resets.
    Exhausted(String),
    /// Why nobody can tell.
    Unreadable(String),
}

impl AgyQuota {
    /// As the evidence of an attempt holds it.
    fn as_json(&self) -> Value {
        let (check, reason) = match self {
            Self::Left => ("ok", ""),
            Self::Exhausted(limits) => ("exhausted", limits.as_str()),
            Self::Unreadable(reason) => ("unreadable", reason.as_str()),
        };
        json!({"check": check, "reason": reason})
    }
}

/// Asks `agy` for the quota of a model, without a cage. For `hstack doctor`.
///
/// `agy` is the path of the program, `env` that of [`super::worker_env`]. `cwd` is an empty folder.
///
/// # Errors
///
/// [`Stopped`]. An `agy` that fails or answers something else is [`AgyQuota::Unreadable`].
pub fn check_agy_quota(
    model_id: &str,
    agy: &Path,
    env: &Env,
    cwd: &Path,
) -> Result<AgyQuota, Stopped> {
    ask_quota(model_id, agy, env, cwd, run)
}

fn ask_quota(
    model_id: &str,
    agy: &Path,
    env: &Env,
    cwd: &Path,
    start: impl FnOnce(&Command<'_>) -> Result<Exit, ProcessError>,
) -> Result<AgyQuota, Stopped> {
    if let Err(unknown) = quota_group(model_id) {
        return Ok(unknown);
    }
    let command = Command::new(agy, env, QUOTA_LIMIT)
        .args(["usage", "--output-format", "json"])
        .cwd(cwd);
    match start(&command) {
        Ok(exit) => {
            let output = Output::from(exit);
            Ok(read_quota(model_id, output.end, &output.stdout))
        }
        Err(ProcessError::Stopped(stopped)) => Err(stopped),
        Err(ProcessError::Start(error) | ProcessError::Lost(error)) => {
            Ok(unreadable(match error.source.kind() {
                io::ErrorKind::NotFound => "FileNotFoundError",
                io::ErrorKind::PermissionDenied => "PermissionError",
                io::ErrorKind::NotADirectory => "NotADirectoryError",
                _ => "OSError",
            }))
        }
    }
}

/// `kind` is the class that 0.3.1 names for this kind of error.
fn unreadable(kind: &str) -> AgyQuota {
    AgyQuota::Unreadable(format!("agy usage unreadable: {kind}"))
}

/// What `agy` calls the models that share a quota.
fn quota_group(model_id: &str) -> Result<&'static str, AgyQuota> {
    match model_id.parse::<ModelName>().map(|model| model.vendor()) {
        Ok(Vendor::Google) => Ok("Gemini Models"),
        Ok(Vendor::Anthropic) => Ok("Claude and GPT models"),
        Err(_) => Err(AgyQuota::Unreadable(format!(
            "no agy quota group for {model_id}"
        ))),
    }
}

/// Reads what `agy usage --output-format json` wrote about the models that share a quota with this
/// one.
pub fn read_quota(model_id: &str, end: Ended, stdout: &str) -> AgyQuota {
    let group = match quota_group(model_id) {
        Ok(group) => group,
        Err(unknown) => return unknown,
    };
    match end {
        Ended::Exited(0) => {}
        Ended::Exited(code) => {
            return AgyQuota::Unreadable(format!("agy usage exited {code}"));
        }
        Ended::TimedOut => return AgyQuota::Unreadable("agy usage exited None".to_owned()),
    }
    let Some(usage) = json::parse_objects(stdout).pop() else {
        return unreadable("IndexError");
    };
    let Value::Array(groups) = &field(Some(&usage), "command")["data"]["groups"] else {
        return unreadable("TypeError");
    };
    let group_there = groups.iter().find(|item| item["name"] == group);
    let Some(Value::Array(buckets)) = group_there.map(|item| &item["buckets"]) else {
        return AgyQuota::Unreadable(format!("agy usage lists no {group} group"));
    };
    let mut used_up = Vec::new();
    for bucket in buckets {
        let Some(left) = bucket["remaining_fraction"].as_f64() else {
            return unreadable("TypeError");
        };
        if left <= 0.0 {
            let id = python_text(&bucket["id"]);
            let reset = text_if_true(&bucket["reset_time"]);
            let reset = if reset.is_empty() { "?" } else { &reset };
            used_up.push(format!("{id} at 0%, resets {reset}"));
        }
    }
    if used_up.is_empty() {
        AgyQuota::Left
    } else {
        AgyQuota::Exhausted(redact_secrets(&used_up.join("; ")))
    }
}

/// The name of a model as `agy` wants it, with the effort at its end.
///
/// # Errors
///
/// If the name ends with another effort, and if it is nothing but a vendor and an effort.
pub fn agy_model_id(model: &ModelName, effort: EffortLevel) -> Result<String, DriverError> {
    let name = model.as_str();
    let quoted = pystr::repr(name);
    let efforts = EffortLevel::ALL.iter();
    if efforts.clone().any(|effort| {
        let rest = name.strip_suffix(effort.as_str());
        matches!(rest, Some("gemini-" | "claude-"))
    }) {
        return Err(DriverError::Refused(format!(
            "model {quoted} names an effort but no model family"
        )));
    }
    let ends_with = |effort: &EffortLevel| {
        let rest = name.strip_suffix(effort.as_str());
        rest.is_some_and(|rest| rest.ends_with('-'))
    };
    if ends_with(&effort) {
        return Ok(name.to_owned());
    }
    match efforts.copied().find(ends_with) {
        Some(other) => Err(DriverError::Refused(format!(
            "model {quoted} carries effort '{other}', not '{effort}'"
        ))),
        None => Ok(format!("{name}-{effort}")),
    }
}

/// The events of `agy`, and the parts that count.
struct Stream {
    events: Vec<Object>,
    /// Whether there is an event with a result, even if it holds none.
    has_ended: bool,
    /// What the last event with a result holds.
    result: Option<Object>,
    session_id: Option<String>,
}

impl Stream {
    fn read(stdout: &str) -> Self {
        let events = json::parse_objects(stdout);
        let last = events.iter().rfind(|event| is_event(event, "result"));
        let result = last.and_then(|event| field(Some(event), "result").as_object().cloned());
        let session_id = result
            .iter()
            .chain(events.iter().rev())
            .find_map(session_id);
        Self {
            has_ended: last.is_some(),
            result,
            session_id,
            events,
        }
    }

    /// The refused tool calls, or `None` if they are no list.
    fn denials(&self) -> Option<Vec<String>> {
        let items = field(self.result.as_ref(), "denied_actions");
        denials(items, &["action", "tool_name"])
    }

    fn status(&self) -> &Value {
        field(self.result.as_ref(), "status")
    }
}

fn is_event(event: &Object, kind: &str) -> bool {
    field(Some(event), "event") == kind
}

fn session_id(event: &Object) -> Option<String> {
    let conversation = field(Some(event), "conversation_id");
    let id = if is_true(conversation) {
        conversation
    } else {
        field(Some(event), "session_id")
    };
    id.as_str().map(str::to_owned)
}

/// Why an `agy` without a good answer failed, and whether its quota is used up.
fn failure(code: i32, output: &Output, stream: &Stream) -> (bool, String) {
    let status = stream.status();
    let error = text_if_true(field(stream.result.as_ref(), "error"));
    let mut said = format!("{}\n{}\n{error}", output.stderr, text_if_true(status));
    if stream.events.is_empty() {
        said = format!("{said}\n{}", output.stdout);
    }
    if names_quota(&said) {
        return (true, format!("agy quota: {}", tail(&said)));
    }
    let reason = if stream.events.is_empty() {
        let said = tail(&format!("{}{}", output.stdout, output.stderr));
        format!("agy exited {code} without JSON: {said}")
    } else if code != 0 {
        let said = if output.stderr.is_empty() {
            &error
        } else {
            &output.stderr
        };
        format!("agy exited {code}: {}", tail(said))
    } else if !stream.has_ended {
        "agy stream ended without a result event".to_owned()
    } else if stream.result.is_none() {
        "agy result event holds no result object".to_owned()
    } else {
        format!("agy reported status {}", repr(status))
    };
    (false, reason)
}

fn out_of_time(output: &Output) -> String {
    format!("agy did not exit within {:.1}s", output.duration_s)
}

pub(super) fn read_builder(output: &Output, artifact_dir: &Path) -> BuilderResult {
    let stream = Stream::read(&output.stdout);
    let denials = stream.denials();
    let (end, reason) = match output.end {
        Ended::TimedOut => (BuilderEnd::TimedOut, out_of_time(output)),
        Ended::Exited(0) if stream.status() == "SUCCESS" => match denials.as_deref() {
            None => {
                let reason = "agy denied_actions is not a list".to_owned();
                (BuilderEnd::Failed, reason)
            }
            Some([]) => (BuilderEnd::Done, "agy finished".to_owned()),
            Some(denials) => {
                let reason = format!("agy finished with {} denied actions", denials.len());
                (BuilderEnd::Done, reason)
            }
        },
        Ended::Exited(code) => match failure(code, output, &stream) {
            (true, reason) => (BuilderEnd::QuotaExhausted, reason),
            (false, reason) => (BuilderEnd::Failed, reason),
        },
    };
    BuilderResult {
        end,
        reason: redact_secrets(&reason),
        cost_usd: None,
        turns: field(stream.result.as_ref(), "num_turns").as_u64(),
        duration_s: output.duration_s,
        denials: denials.unwrap_or_default(),
        session_id: stream.session_id,
        artifact_dir: artifact_dir.to_owned(),
    }
}

/// What came of a start of `agy` in plan mode.
struct Planned {
    end: PlanEnd,
    denials: Vec<String>,
    stream: Stream,
}

/// How it ended, and why there is no answer.
enum PlanEnd {
    /// `null` if there is none.
    Answered(Value),
    /// `agy` refused a tool call or ran another command of its own, so its answer does not count.
    Denied,
    NoQuota(String),
    TimedOut(String),
    Failed(String),
}

fn read_plan(output: &Output) -> Planned {
    let stream = Stream::read(&output.stdout);
    let listed = stream.denials();
    let is_list = listed.is_some();
    let mut denials = listed.unwrap_or_default();
    let stderr = output.stderr.to_lowercase();
    if stderr.contains("auto-denied") {
        denials.push("stderr: auto-denied".to_owned());
    }
    let (others, is_planning) = own_commands(&stream.events);
    denials.extend(others);
    let failed = |reason: &str| PlanEnd::Failed(reason.to_owned());
    let end = match output.end {
        Ended::TimedOut => PlanEnd::TimedOut(out_of_time(output)),
        _ if stderr.contains("--mode plan has no effect") => failed("agy ignored --mode plan"),
        _ if !is_planning => failed("agy did not activate plan mode"),
        _ if !denials.is_empty() => PlanEnd::Denied,
        _ if !is_list => failed("agy denied_actions is not a list"),
        Ended::Exited(0) if stream.status() == "SUCCESS" => {
            PlanEnd::Answered(field(stream.result.as_ref(), "structured_output").clone())
        }
        Ended::Exited(code) => match failure(code, output, &stream) {
            (true, reason) => PlanEnd::NoQuota(reason),
            (false, reason) => PlanEnd::Failed(reason),
        },
    };
    Planned {
        end,
        denials,
        stream,
    }
}

fn read_design(output: &Output, artifact_dir: &Path) -> DesignResult {
    let planned = read_plan(output);
    let worker = |end, reason: &str| BuilderResult {
        end,
        reason: redact_secrets(reason),
        cost_usd: None,
        turns: field(planned.stream.result.as_ref(), "num_turns").as_u64(),
        duration_s: output.duration_s,
        denials: planned.denials.clone(),
        session_id: planned.stream.session_id.clone(),
        artifact_dir: artifact_dir.to_owned(),
    };
    let done = |answer| design::done(DriverName::Agy, worker(BuilderEnd::Done, ""), answer);
    match &planned.end {
        PlanEnd::Answered(answer) => done(answer),
        PlanEnd::Denied => done(&Value::Null),
        PlanEnd::NoQuota(reason) => no_design(worker(BuilderEnd::QuotaExhausted, reason)),
        PlanEnd::TimedOut(reason) => no_design(worker(BuilderEnd::TimedOut, reason)),
        PlanEnd::Failed(reason) => no_design(worker(BuilderEnd::Failed, reason)),
    }
}

pub(super) fn read_verifier(output: &Output, artifact_dir: &Path) -> VerifierResult {
    let planned = read_plan(output);
    let (mut findings, mut unchecked) = (Vec::new(), Vec::new());
    let (end, reason) = match planned.end {
        PlanEnd::Answered(answer) => match Judgement::read(&answer) {
            Ok(said) => {
                (findings, unchecked) = (said.findings, said.unchecked);
                let reason = format!("agy verdict {}", said.verdict);
                (VerifierEnd::Judged(said.verdict), reason)
            }
            Err(problem) => (VerifierEnd::Failed, format!("malformed verdict: {problem}")),
        },
        PlanEnd::Denied => {
            let denied = planned.denials.join(", ");
            let reason = format!("agy plan mode denied: {denied}");
            (VerifierEnd::Denied, reason)
        }
        PlanEnd::NoQuota(reason) => (VerifierEnd::Blocked, reason),
        PlanEnd::TimedOut(reason) => (VerifierEnd::TimedOut, reason),
        PlanEnd::Failed(reason) => (VerifierEnd::Failed, reason),
    };
    VerifierResult {
        end,
        findings,
        reason: redact_secrets(&reason),
        duration_s: output.duration_s,
        denials: planned.denials,
        session_id: planned.stream.session_id,
        artifact_dir: artifact_dir.to_owned(),
        cost_usd: None,
        unchecked,
    }
}

/// The commands of its own that `agy` ran beside `plan`, and whether each start ran `plan`. Without
/// that `agy` could change files.
fn own_commands(events: &[Object]) -> (Vec<String>, bool) {
    let plan = json!({"name": "plan", "type": "system"});
    let mut others = Vec::new();
    let mut is_planning = true;
    for event in events.iter().filter(|event| is_event(event, "init")) {
        let ran = field(Some(event), "init")["expanded_commands"].as_array();
        let mut ran: Vec<&Value> = ran.into_iter().flatten().collect();
        match ran.iter().position(|command| **command == plan) {
            Some(at) => drop(ran.remove(at)),
            None => is_planning = false,
        }
        let shown = ran.into_iter().map(|command| denial(command, &["name"]));
        others.extend(shown.map(|name| format!("slash-command: {name}")));
    }
    (others, is_planning)
}
