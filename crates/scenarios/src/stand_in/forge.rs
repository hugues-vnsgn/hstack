//! `gh` and `git`. Both write to one log, so a scenario sees their order.
//!
//! `forge/state.json` is the state of GitHub, and `forge/plan.json` says which call goes wrong.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::hold::hold_if_armed;

const GITHUB: &str = "https://github.com/";
const FIRST_PR: usize = 42;

struct Forge {
    root: PathBuf,
    folder: PathBuf,
    state: Value,
}

impl Forge {
    fn open(root: &Path) -> Result<Self> {
        let folder = root.join("forge");
        let state = serde_json::from_slice(&fs::read(folder.join("state.json"))?)?;
        Ok(Self {
            root: root.to_path_buf(),
            folder,
            state,
        })
    }

    fn save(&self) -> Result<()> {
        fs::write(
            self.folder.join("state.json"),
            serde_json::to_vec(&self.state)?,
        )?;
        Ok(())
    }

    fn reload(&mut self) -> Result<()> {
        self.state = serde_json::from_slice(&fs::read(self.folder.join("state.json"))?)?;
        Ok(())
    }

    fn step(&self, call: &str) -> Result<Value> {
        let plan: Value = serde_json::from_slice(&fs::read(self.folder.join("plan.json"))?)?;
        Ok(plan[call].clone())
    }

    fn log(&self, entry: &Value) -> Result<()> {
        let path = self.folder.join("calls.jsonl");
        let mut log = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        writeln!(log, "{entry}")?;
        Ok(())
    }

    /// Which token the call got. The token itself is never written.
    fn token(&self) -> &'static str {
        match std::env::var("GH_TOKEN") {
            Err(_) => "none",
            Ok(token) if self.state["token"] == token => "forge",
            Ok(_) => "other",
        }
    }

    /// Say in the log what no call may do. Other programs can read the arguments of a process, and
    /// the settings of the owner's checkout must not reach a call.
    fn note_faults(&self, entry: &mut Value, args: &[String]) -> Result<()> {
        let token = self.text("token")?;
        if args.iter().any(|arg| arg.contains(token)) {
            entry["fault"] = json!("the token is in the arguments");
        }
        if std::env::current_dir()?.starts_with(self.root.join("owner").canonicalize()?) {
            entry["fault"] = json!("the call ran in the checkout of the owner");
        }
        Ok(())
    }

    fn head(&self, branch: &str) -> Result<Option<String>> {
        let done = Command::new(self.text("git")?)
            .arg(format!("--git-dir={}", self.text("origin")?))
            .args([
                "rev-parse",
                "--verify",
                "-q",
                &format!("refs/heads/{branch}"),
            ])
            .output()?;
        let sha = String::from_utf8(done.stdout)?.trim().to_owned();
        Ok((!sha.is_empty()).then_some(sha))
    }

    fn text(&self, key: &str) -> Result<&str> {
        self.state[key]
            .as_str()
            .with_context(|| format!("the state has no {key}"))
    }

    fn kill_control_plane(&self) -> Result<()> {
        #[cfg(unix)]
        {
            let parent = std::os::unix::process::parent_id();
            // Only a process that the scenario started and recorded here may be killed.
            if self
                .folder
                .join("control-planes")
                .join(parent.to_string())
                .exists()
            {
                let pid = i32::try_from(parent)
                    .ok()
                    .and_then(rustix::process::Pid::from_raw);
                let pid = pid.context("the control plane has no usable pid")?;
                rustix::process::kill_process(pid, rustix::process::Signal::KILL)?;
                return Ok(());
            }
        }
        anyhow::bail!("the parent is not a control plane of this scenario")
    }
}

fn subcommand(args: &[String]) -> usize {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        match arg.as_str() {
            "-c" | "-C" => at += 2,
            option if option.starts_with('-') => at += 1,
            _ => break,
        }
    }
    at
}

pub fn git(root: &Path, args: &[String]) -> Result<u8> {
    let mut forge = Forge::open(root)?;
    let mut command = Command::new(forge.text("git")?);
    let given = args.get(subcommand(args)..).unwrap_or_default();
    let verb = given.first().map_or("", String::as_str);
    let calls_github = matches!(verb, "fetch" | "push" | "ls-remote")
        && given.iter().any(|arg| arg.starts_with(GITHUB));
    if !calls_github {
        return run(command.args(args));
    }
    let name = format!("git {verb}");
    let step = forge.step(&name)?;
    let mut entry = json!({"program": "git", "args": given, "token": forge.token()});
    forge.note_faults(&mut entry, args)?;
    forge.log(&entry)?;
    hold_if_armed(&forge.root, &name.replace(' ', "-"), &forge.folder)?;
    forge.reload()?;
    if step["kill"] == "before" {
        forge.kill_control_plane()?;
        return Ok(1);
    }
    if let Some(code) = fail(&step)? {
        return Ok(code);
    }
    let github = format!("{GITHUB}{}.git", forge.text("repo")?);
    let redirect = format!("url.{}.insteadOf={github}", forge.text("origin")?);
    let code = run(command.args(["-c", &redirect]).args(args))?;
    if let Some(name) = step["breaks"].as_str() {
        // A file that the system can find but not start.
        let path = root.join("toolchain").join(name);
        fs::rename(&path, root.join("toolchain").join(format!("{name}.whole")))?;
        let temporary = path.with_extension("new");
        fs::copy(root.join("broken-program"), &temporary)?;
        fs::rename(&temporary, &path)?;
    }
    if step["kill"] == "after" {
        forge.kill_control_plane()?;
    }
    Ok(if step["lost"] == true {
        lose_answer()
    } else {
        code
    })
}

/// The write happened, and the connection ended before the answer came.
fn lose_answer() -> u8 {
    eprintln!("unexpected EOF");
    1
}

fn run(command: &mut Command) -> Result<u8> {
    Ok(u8::try_from(command.status()?.code().unwrap_or(1))?)
}

/// Answer with the planned text instead of doing the call.
fn fail(step: &Value) -> Result<Option<u8>> {
    if ["stdout", "stderr", "exit"]
        .iter()
        .all(|key| step[key].is_null())
    {
        return Ok(None);
    }
    print!("{}", step["stdout"].as_str().unwrap_or_default());
    eprint!("{}", step["stderr"].as_str().unwrap_or_default());
    Ok(Some(u8::try_from(step["exit"].as_u64().unwrap_or(0))?))
}

fn option<'a>(args: &'a [String], name: &str) -> &'a str {
    let prefix = format!("--{name}=");
    args.iter()
        .find_map(|arg| arg.strip_prefix(&prefix))
        .unwrap_or_default()
}

fn pr_number_from_url(url: &str) -> Option<u64> {
    let after = url.strip_prefix(GITHUB)?;
    let (_, number) = after.rsplit_once("/pull/")?;
    number.parse::<u64>().ok().filter(|number| *number >= 1)
}

pub fn gh(root: &Path, args: &[String]) -> Result<u8> {
    let mut forge = Forge::open(root)?;
    let name = args
        .iter()
        .take(2)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let mut entry = json!({"program": "gh", "args": args, "token": forge.token()});
    entry["config_folders"] =
        json!(["GH_CONFIG_DIR", "XDG_CONFIG_HOME"].map(|key| std::env::var_os(key).is_some()));
    let body = option(args, "body-file");
    if !body.is_empty() {
        entry["body"] = json!(fs::read_to_string(body)?);
        #[cfg(unix)]
        if std::os::unix::fs::PermissionsExt::mode(&fs::metadata(body)?.permissions()) & 0o77 != 0 {
            entry["fault"] = json!("others can read the body");
        }
    }
    forge.note_faults(&mut entry, args)?;
    forge.log(&entry)?;
    let step = forge.step(&format!("gh {name}"))?;
    hold_if_armed(
        root,
        &format!("gh-{}", name.replace(' ', "-")),
        &forge.folder,
    )?;
    forge.reload()?;
    if step["kill"] == "before" {
        forge.kill_control_plane()?;
        return Ok(1);
    }
    if let Some(code) = fail(&step)? {
        return Ok(code);
    }
    let code = match forge.act(&name, args, step["queue"] == true)? {
        Ok(answer) => {
            print!("{answer}");
            0
        }
        Err(problem) => {
            eprintln!("{problem}");
            1
        }
    };
    forge.save()?;
    if step["kill"] == "after" {
        forge.kill_control_plane()?;
    }
    Ok(if step["lost"] == true {
        lose_answer()
    } else {
        code
    })
}

impl Forge {
    fn prs(&self) -> Vec<Value> {
        self.state["prs"].as_array().cloned().unwrap_or_default()
    }

    fn shown(&self, pr: &Value, fields: &[&str]) -> Result<Value> {
        let branch = pr["branch"].as_str().unwrap_or_default();
        let live = if pr["state"] == "OPEN" {
            self.head(branch)?
        } else {
            None
        };
        let head = live.map_or_else(|| pr["head"].clone(), Value::from);
        let all = [
            ("number", pr["number"].clone()),
            ("url", pr["url"].clone()),
            ("state", pr["state"].clone()),
            ("headRefOid", head),
            ("baseRefName", pr["base"].clone()),
            ("isCrossRepository", pr["isCrossRepository"].clone()),
        ];
        let chosen = if fields.is_empty() {
            all.iter().collect::<Vec<_>>()
        } else {
            all.iter()
                .filter(|(name, _)| fields.contains(name))
                .collect::<Vec<_>>()
        };
        let mut out = serde_json::Map::new();
        for (name, value) in chosen {
            out.insert((*name).to_owned(), value.clone());
        }
        Ok(Value::Object(out))
    }

    fn act(&mut self, name: &str, args: &[String], queue: bool) -> Result<Result<String, String>> {
        let mut prs = self.prs();
        let viewed = args.get(2).map(String::as_str).unwrap_or_default();
        let number = viewed
            .parse::<u64>()
            .ok()
            .or_else(|| pr_number_from_url(viewed));
        let numbered = prs
            .iter()
            .position(|pr| number.is_some() && pr["number"].as_u64() == number);
        let fields = option(args, "json")
            .split(',')
            .filter(|field| !field.is_empty())
            .collect::<Vec<_>>();
        Ok(match (name, numbered) {
            ("auth token", _) => Ok(format!("{}\n", self.text("token")?)),
            ("pr create", _) => {
                let branch = option(args, "head");
                let Some(head) = self.head(branch)? else {
                    return Ok(Err(format!("no commits on {branch}")));
                };
                let number = FIRST_PR + prs.len();
                let url = format!("{GITHUB}{}/pull/{number}", option(args, "repo"));
                prs.push(json!({"number": number, "url": url, "state": "OPEN",
                    "branch": branch, "base": option(args, "base"),
                    "isCrossRepository": false, "head": head}));
                self.state["prs"] = json!(prs);
                Ok(format!("{url}\n"))
            }
            ("pr list", _) => {
                let branch = option(args, "head");
                // Like `gh`: the newest first, and 30 of them if the call names no limit.
                let limit = option(args, "limit").parse().unwrap_or(30);
                let shown: Vec<Value> = prs
                    .iter()
                    .rev()
                    .filter(|pr| pr["branch"] == branch)
                    .take(limit)
                    .map(|pr| self.shown(pr, &fields))
                    .collect::<Result<_>>()?;
                Ok(json!(shown).to_string())
            }
            ("pr view", Some(at)) => Ok(self.shown(&prs[at], &fields)?.to_string()),
            ("pr checks", Some(_)) => Ok(self.state["checks"].to_string()),
            ("pr merge", Some(at)) => {
                let shown = self.shown(&prs[at], &["state", "headRefOid"])?;
                if shown["state"] != "OPEN" {
                    Err("pull request is not open".to_owned())
                } else if shown["headRefOid"] != option(args, "match-head-commit") {
                    Err("head branch was modified".to_owned())
                } else if queue {
                    Ok(String::new())
                } else {
                    prs[at]["state"] = json!("MERGED");
                    prs[at]["head"] = shown["headRefOid"].clone();
                    self.state["prs"] = json!(prs);
                    Ok(String::new())
                }
            }
            (_, _) if args.first().is_some_and(|arg| arg == "api") => {
                let endpoint = args.get(1).map(String::as_str).unwrap_or_default();
                match &self.state["issues"][endpoint] {
                    Value::Null => Err(format!("HTTP 404: {endpoint} not found")),
                    issue => Ok(issue.to_string()),
                }
            }
            _ => Err(format!("unknown call {name}")),
        })
    }
}
