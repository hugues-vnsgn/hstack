//! Collects everything that a scenario left for others to see.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};

use crate::ledger::rows;
use crate::names::Names;
use crate::world::{Done, Run, World};

const SHORT_FILE: usize = 200;

/// The start of a checksum that nobody worked out.
const NO_CHECKSUM: &str = "000000000000";

/// Each long file of the runs, and the first place that held it.
type Seen = HashMap<String, String>;

pub(crate) fn take(world: &mut World) -> Result<Value> {
    let steps = world.steps.clone();
    let runs = world.runs()?;
    let mut names = Names::new(world, &runs)?;
    // The order of these sections gives the commits their numbers.
    let steps: Vec<Value> = steps.iter().map(|done| step(done, &mut names)).collect();
    let mut seen = Seen::new();
    let shown = runs
        .iter()
        .map(|run| one_run(world, run, &mut names, &mut seen))
        .collect::<Result<Vec<_>>>()?;
    let mut all = Map::new();
    all.insert("steps".into(), json!(steps));
    all.insert("runs".into(), json!(shown));
    if !runs.is_empty() {
        all.insert("board".into(), board(world, &runs, &mut names)?);
    }
    all.insert("forge".into(), forge(world, &mut names)?);
    all.insert("branches".into(), branches(world, &mut names)?);
    all.insert("left".into(), left(world, &mut names)?);
    all.insert("notes".into(), names.value(&json!(world.notes)));
    all.insert("commits".into(), json!(names.commits()));
    let all = Value::Object(all);
    // Else a new recording would make them right.
    ensure!(
        !all.to_string().contains(NO_CHECKSUM),
        "an attempt or a status shows zeroes as the checksum of the rules"
    );
    Ok(all)
}

pub(crate) fn step(done: &Done, names: &mut Names) -> Value {
    let json_answer = done.args.iter().any(|arg| arg == "--json");
    let stdout = match serde_json::from_str::<Value>(&done.stdout) {
        Ok(value) if json_answer => names.value(&value),
        _ => names.lines(&done.stdout),
    };
    // The wording of usage errors may differ between two programs.
    let stderr = if done.exit == 2 {
        json!("<usage>")
    } else {
        names.lines(&done.stderr)
    };
    json!({"args": names.value(&json!(done.args)), "exit": done.exit, "stdout": stdout,
        "stderr": stderr})
}

fn table(world: &World, query: &str, names: &mut Names) -> Result<Vec<Value>> {
    rows(&world.home().join("ledger.db"), query)?
        .into_iter()
        .map(|mut row| {
            row.remove("run_id");
            if let Some(detail) = row.remove("detail_json") {
                let detail = serde_json::from_str(detail.as_str().unwrap_or_default())?;
                row.insert("detail".into(), detail);
            }
            let mut row = names.value(&Value::Object(row));
            // An event is made at some time. Only a missing or strange time says something.
            if row["created_at"] == "<time>"
                && let Some(fields) = row.as_object_mut()
            {
                fields.remove("created_at");
            }
            Ok(row)
        })
        .collect()
}

fn one_run(world: &World, run: &Run, names: &mut Names, seen: &mut Seen) -> Result<Value> {
    let of_run = |table: &str| format!("SELECT * FROM {table} WHERE run_id = '{}'", run.id);
    let events = table(
        world,
        &format!("{} ORDER BY event_id", of_run("events")),
        names,
    )?;
    let record = table(world, &of_run("runs"), names)?;
    let attempts = table(
        world,
        &format!("{} ORDER BY attempt_id", of_run("attempts")),
        names,
    )?;
    let mut files = Map::new();
    let folder = world.home().join("runs").join(&run.id);
    if folder.is_dir() {
        collect(world, &folder, &folder, names, &mut files)?;
    }
    for (name, file) in &mut files {
        let text = file.to_string();
        if text.len() < SHORT_FILE {
            continue;
        }
        let place = format!("<same as {name} of {}>", names.text(&run.id));
        if let Some(first) = seen.get(&text) {
            *file = json!(first);
        } else {
            seen.insert(text, place);
        }
    }
    let clone = world.home().join("work").join(&run.id);
    let clone = if clone.is_dir() {
        let status = world.git(&clone, &["status", "--porcelain", "-uall"])?;
        json!({"head": names.text(&world.git(&clone, &["rev-parse", "HEAD"])?),
            "edits": status.lines().collect::<Vec<_>>()})
    } else {
        Value::Null
    };
    Ok(
        json!({"record": record, "attempts": attempts, "events": events, "files": files,
        "clone": clone}),
    )
}

fn collect(
    world: &World,
    root: &Path,
    folder: &Path,
    names: &mut Names,
    files: &mut Map<String, Value>,
) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(folder)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            // A killed hStack leaves the folder of its door socket until resume or close.
            let in_attempt = path
                .parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .is_some_and(|name| name == "attempts");
            if in_attempt && entry.file_name() == "door" {
                continue;
            }
            collect(world, &root, &path, names, files)?;
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if ["held", "door.log"].contains(&name.as_str()) {
            continue;
        }
        let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
        let renamed = match name.as_str() {
            "worker.bwrap" => Some("worker.sb"),
            "profile.bwrap" => Some("profile.sb"),
            _ => None,
        };
        let shown = match name.as_str() {
            // How a cage is written down differs per system. The `cage` scenario tries what it does.
            "worker.sb" | "worker.bwrap" | "profile.sb" | "profile.bwrap" => json!("<cage>"),
            "verdict.schema.json" if !world.full_text => json!(names.hash(&text)),
            "call.json" => call(world, &path, &text, names)?,
            "brief.md" => names.lines(&with_headings_of_rules(&text)),
            name if [".json", ".child"].iter().any(|end| name.ends_with(end)) => names.json(&text),
            _ => names.lines(&text),
        };
        let relative = path.strip_prefix(root)?;
        let relative = match renamed {
            Some(name) => relative.with_file_name(name),
            None => relative.to_path_buf(),
        };
        files.insert(names.text(&relative.to_string_lossy()), shown);
    }
    Ok(())
}

/// A brief in which the hStack rules show only their headings. Their texts are the skills, and the
/// answers would change with each edit of one.
fn with_headings_of_rules(brief: &str) -> String {
    let mut is_rule = false;
    let mut shown = String::new();
    for line in brief.split_inclusive('\n') {
        if line.starts_with("## ") {
            is_rule = line == "## hStack rules\n";
        }
        if !is_rule || line.starts_with("## ") || line.starts_with("### ") {
            shown.push_str(line);
        }
    }
    shown
}

/// What a worker was started with. Its brief is in `brief.md` already.
fn call(world: &World, path: &Path, text: &str, names: &mut Names) -> Result<Value> {
    let brief = path
        .ancestors()
        .nth(2)
        .context("a call lies in an attempt")?
        .join("brief.md");
    let brief = fs::read_to_string(brief)?;
    let mut call: Value = serde_json::from_str(text)?;
    if call["stdin"] == brief {
        call["stdin"] = json!("<brief.md>");
    }
    for arg in call["args"].as_array_mut().into_iter().flatten() {
        if *arg == brief {
            *arg = json!("<brief.md>");
        } else if let Some(text) = arg.as_str() {
            // `brief.md` hides a secret that the worker got.
            *arg = json!(with_headings_of_rules(text));
        }
    }
    // On the Mac the password store keeps the worker in the user's home. With a login file the
    // worker gets a home of its own in the attempt; its start is recorded under the user's home.
    let own = path
        .parent()
        .and_then(Path::parent)
        .map(|at| at.join("home"));
    if crate::claude_login::IN_A_FILE
        && call["env"].get("CLAUDE_CODE_TMPDIR").is_some()
        && own
            .as_deref()
            .is_some_and(|own| call["env"]["HOME"] == own.to_string_lossy().as_ref())
    {
        call["env"]["HOME"] = json!(world.user_home().to_string_lossy());
    }
    let mut call = names.value(&call);
    if !world.full_text {
        call["env"] = json!(names.hash(&call["env"].to_string()));
    }
    Ok(call)
}

fn board(world: &World, runs: &[Run], names: &mut Names) -> Result<Value> {
    let mut show = |args: &[&str]| -> Result<Value> {
        let mut args = args.to_vec();
        args.push("--json");
        let done = world.start(&args)?.finish()?;
        Ok(step(&done, names))
    };
    let all = show(&["status"])?;
    let each = runs
        .iter()
        .map(|run| show(&["status", &run.id]))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({"all": all, "each": each}))
}

fn forge(world: &World, names: &mut Names) -> Result<Value> {
    let folder = world.root().join("forge");
    let log = fs::read_to_string(folder.join("calls.jsonl")).unwrap_or_default();
    let calls: Vec<Value> = log
        .lines()
        .map(serde_json::from_str)
        .collect::<serde_json::Result<_>>()?;
    let state: Value = serde_json::from_slice(&fs::read(folder.join("state.json"))?)?;
    Ok(json!({"calls": names.value(&json!(calls)), "prs": names.value(&state["prs"])}))
}

fn branches(world: &World, names: &mut Names) -> Result<Value> {
    let mut list = |repository: &Path| -> Result<Value> {
        if !repository.is_dir() {
            return Ok(Value::Null);
        }
        let format = "--format=%(refname) %(objectname)";
        let list = world.git(repository, &["for-each-ref", format, "refs/heads"])?;
        // git sorts them by name, and a name holds the random id of its run.
        let mut list: Vec<String> = list.lines().map(|line| names.text(line)).collect();
        list.sort();
        Ok(json!(list))
    };
    Ok(json!({"github": list(&world.origin())?, "mirror": list(&world.mirror())?}))
}

/// The folders that hStack did not clean up, and what its home holds.
fn left(world: &World, names: &mut Names) -> Result<Value> {
    let mut list = |folder: &Path| -> Result<Vec<String>> {
        let Ok(entries) = fs::read_dir(folder) else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for entry in entries {
            let name = entry?.file_name().to_string_lossy().into_owned();
            // SQLite makes the first two, and Apple's own `git` makes the third.
            if ["-wal", "-shm"].iter().any(|end| name.ends_with(end)) || name.starts_with("xcrun") {
                continue;
            }
            // A cache folder is named after a hash that covers a path of the scenario. The folder
            // that a killed run leaves has a random name.
            found.push(if name.len() == 64 {
                "<cache>".into()
            } else if name.starts_with("hst-") {
                "hst-...".into()
            } else {
                names.text(&name)
            });
        }
        found.sort();
        Ok(found)
    };
    let home = world.home();
    Ok(
        json!({"tmp": list(&world.tmp())?, "home": list(&home)?, "runs": list(&home.join("runs"))?,
        "cache": list(&home.join("deps-cache/widgets"))?}),
    )
}
