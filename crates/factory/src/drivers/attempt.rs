use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::drivers::activity::Beats;
use crate::drivers::answer::Output;
use crate::drivers::{DriverError, OnBeat, WorkerTools, worker_env};
use crate::os::cage::{Access, Cage, Login, ReadyCage, WorkerCage};
use crate::os::fs::{FsError, write_atomic};
use crate::os::process::{ChildRecord, Command, Env, Watch, find_program, run_caged};
use crate::os::stop::Stopped;
use crate::text::json;
use crate::text::redact::redact_secrets;
use crate::types::{BuilderEnd, BuilderResult, DriverName, VerifierEnd, VerifierResult};

/// The folder of one attempt, and the variables that its tool gets.
pub(super) struct Attempt<'a> {
    driver: DriverName,
    pub(super) folder: &'a Path,
    pub(super) env: Env,
    started: Instant,
}

/// What a tool may see besides its own folders.
pub(super) struct Sight<'a> {
    pub(super) cwd: &'a Path,
    pub(super) cwd_access: Access,
    pub(super) read_files: Vec<PathBuf>,
    pub(super) read_dirs: &'a [PathBuf],
}

/// A tool in its cage, ready to start.
pub(super) struct CagedTool {
    pub(super) program: PathBuf,
    pub(super) cage: ReadyCage,
}

/// One start of a tool for its work.
pub(super) struct Start<'a> {
    pub(super) args: Vec<String>,
    pub(super) cwd: &'a Path,
    pub(super) timeout: Duration,
    pub(super) stdin: Option<&'a [u8]>,
    pub(super) on_beat: Option<OnBeat<'a>>,
}

impl<'a> Attempt<'a> {
    /// Makes the folder and keeps the brief there, without secrets.
    pub(super) fn open(
        driver: DriverName,
        folder: &'a Path,
        brief: &str,
        tools: &WorkerTools,
    ) -> Result<Self, DriverError> {
        let started = Instant::now();
        let tmp = folder.join("tmp");
        fs::create_dir_all(&tmp).map_err(|source| FsError::new(&tmp, source))?;
        let mut attempt = Self {
            driver,
            folder,
            env: Env::new(),
            started,
        };
        attempt.write("brief.md", &redact_secrets(brief))?;
        attempt.env = tool_env(driver, &tmp, tools)?;
        Ok(attempt)
    }

    /// Writes a file of the evidence. Whoever calls this has hidden the secrets.
    pub(super) fn write(&self, name: &str, text: &str) -> Result<(), DriverError> {
        Ok(write_atomic(&self.folder.join(name), text.as_bytes())?)
    }

    /// Finds the tool and writes the rules of its cage to the folder.
    pub(super) fn confine(&self, sight: Sight<'_>) -> Result<CagedTool, DriverError> {
        let program = find_tool(self.driver, &self.env)?;
        let home = self.path_in_env("HOME");
        let cage = WorkerCage {
            workspace: sight.cwd.to_owned(),
            workspace_access: sight.cwd_access,
            tmp: self.path_in_env("TMPDIR"),
            login: match self.driver {
                DriverName::Claude => Login::UserHome {
                    read: vec![home.join(".claude.json")],
                    locks: [".oauth_refresh.lock", ".storage-write.lock"]
                        .map(|name| home.join(".claude").join(name))
                        .to_vec(),
                },
                DriverName::Agy => Login::OwnHome,
            },
            home,
            programs: vec![program.clone()],
            read_files: sight.read_files,
            read_dirs: sight.read_dirs.to_vec(),
        };
        let cage = Cage::Worker(cage).ready(&self.folder.join("worker"))?;
        Ok(CagedTool { program, cage })
    }

    fn path_in_env(&self, name: &str) -> PathBuf {
        self.env.get(name).map(PathBuf::from).unwrap_or_default()
    }

    /// Runs the tool to its end and keeps what it wrote, without secrets.
    pub(super) fn run(&self, tool: &CagedTool, start: Start<'_>) -> Result<Output, DriverError> {
        let record = self.folder.join(child_record(self.driver));
        let mut command = Command::new(&tool.program, &self.env, start.timeout)
            .args(start.args)
            .cwd(start.cwd)
            .record(ChildRecord {
                path: &record,
                name: self.driver.as_str(),
            });
        command.stdin = start.stdin;
        let mut beats = start.on_beat.map(Beats::new);
        let watch = beats.as_mut().map(|beats| beats as &mut dyn Watch);
        let output = Output::from(run_caged(&command, &tool.cage, watch)?);
        self.write("raw.json", &redact_secrets(&output.stdout))?;
        self.write("stderr.txt", &redact_secrets(&output.stderr))?;
        Ok(output)
    }

    /// Turns an error into the reason of a failed attempt. Only a stop of hStack stays an error.
    pub(super) fn or_reason<T>(
        &self,
        tried: Result<T, DriverError>,
    ) -> Result<Result<T, String>, DriverError> {
        match tried {
            Err(error) if Stopped::cause_of(&error).is_none() => {
                Ok(Err(cannot_start(self.driver, &error)))
            }
            other => other.map(Ok),
        }
    }

    /// The result of a builder whose tool did not start.
    pub(super) fn builder_result(&self, end: BuilderEnd, reason: &str) -> BuilderResult {
        BuilderResult {
            end,
            reason: redact_secrets(reason),
            cost_usd: None,
            turns: None,
            duration_s: self.started.elapsed().as_secs_f64(),
            denials: Vec::new(),
            session_id: None,
            artifact_dir: self.folder.to_owned(),
        }
    }

    /// The result of a verifier whose tool did not start.
    pub(super) fn verifier_result(&self, end: VerifierEnd, reason: &str) -> VerifierResult {
        VerifierResult {
            end,
            findings: Vec::new(),
            reason: redact_secrets(reason),
            duration_s: self.started.elapsed().as_secs_f64(),
            denials: Vec::new(),
            session_id: None,
            artifact_dir: self.folder.to_owned(),
            cost_usd: None,
            unchecked: Vec::new(),
        }
    }

    /// Writes `result.json`, without secrets.
    pub(super) fn save(&self, result: &impl Serialize) -> Result<(), DriverError> {
        let mut result = serde_json::to_value(result)
            .map_err(|error| DriverError::Refused(format!("cannot save the result: {error}")))?;
        if let Value::Object(fields) = &mut result {
            hide_secrets(fields);
        }
        self.write("result.json", &(json::dump_pretty(&result) + "\n"))
    }
}

/// The name of the file that names the running tool, in the folder of its attempt.
pub(super) fn child_record(driver: DriverName) -> String {
    format!("{driver}.child")
}

pub(super) fn cannot_start(driver: DriverName, error: &DriverError) -> String {
    format!("could not start {driver}: {error}")
}

/// All variables that a tool gets for its work.
pub(super) fn tool_env(
    driver: DriverName,
    tmp: &Path,
    tools: &WorkerTools,
) -> Result<Env, DriverError> {
    let mut env = worker_env(tmp, &[&tools.toolchain], &tools.user_home)?;
    if driver == DriverName::Claude {
        let tmp = env["TMPDIR"].clone();
        env.insert("CLAUDE_CODE_TMPDIR".to_owned(), tmp);
    }
    Ok(env)
}

pub(super) fn find_tool(driver: DriverName, env: &Env) -> Result<PathBuf, DriverError> {
    find_program(driver.as_str(), env).ok_or_else(|| {
        let path = env["PATH"].to_string_lossy();
        DriverError::Refused(format!("{driver} not found on PATH {path}"))
    })
}

/// Hides the secrets in the texts of a result, and in those of each finding and rule in it. The
/// path of the folder must stay, and the refused tool calls have none.
fn hide_secrets(fields: &mut Map<String, Value>) {
    for (name, value) in fields {
        match value {
            Value::String(text) if name != "artifact_dir" => *text = redact_secrets(text),
            Value::Array(items) => {
                let items = items.iter_mut().filter_map(Value::as_object_mut);
                items.for_each(hide_secrets);
            }
            _ => {}
        }
    }
}
