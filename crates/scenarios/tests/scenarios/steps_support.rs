//! What the step scenarios check through `hstack`, the disk and `mcp`.

use std::fs;

use anyhow::{Context, Result, ensure};
use factory_scenarios::{Run, Spec, World};
use serde_json::{Value, json};

pub(crate) fn playbook_spec(playbook: &str) -> Spec {
    Spec::with(&format!("playbook: {playbook}"))
}

pub(crate) fn feature_design_spec() -> Spec {
    let mut spec = playbook_spec("feature");
    spec.front.push("design: true".into());
    spec
}

pub(crate) fn app_edit(text: &str) -> Value {
    json!({"edits": {"src/app.txt": text}})
}

pub(crate) fn test_edit(text: &str) -> Value {
    json!({"edits": {"tests/new.test.txt": text}})
}

/// A Tier 1 command that passes on the base without `tests/new.test.txt`, and then checks that
/// `src/app.txt` contains the text of that test.
pub(crate) fn install_test_repo(world: &mut World, upstream_app: Option<&str>) -> Result<()> {
    if let Some(text) = upstream_app {
        world.push_upstream("src/app.txt", text)?;
    }
    let script = "#!/bin/sh\n\
                  if [ -f tests/new.test.txt ]; then\n\
                  \x20 want=$(cat tests/new.test.txt)\n\
                  \x20 grep -Fq -- \"$want\" src/app.txt\n\
                  fi\n";
    world.push_upstream("tests/run_test.sh", script)?;
    world.config["verification"]["tier1_commands"] =
        json!([["sh", "tests/run_test.sh"], ["widget", "check"]]);
    world.write_config()
}

pub(crate) fn attempt_names(world: &World, run: &Run, prefix: &str) -> Result<Vec<String>> {
    let folder = world.home().join("runs").join(&run.id).join("attempts");
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let lead = format!("{prefix}-");
    let mut found = Vec::new();
    for entry in fs::read_dir(&folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(number) = name
            .strip_prefix(&lead)
            .and_then(|tail| tail.parse::<u32>().ok())
        {
            found.push((number, name));
        }
    }
    found.sort_by_key(|(number, _)| *number);
    Ok(found.into_iter().map(|(_, name)| name).collect())
}

pub(crate) fn ensure_attempts(
    world: &World,
    run: &Run,
    prefix: &str,
    expected: usize,
) -> Result<Vec<String>> {
    let names = attempt_names(world, run, prefix)?;
    ensure!(
        names.len() == expected,
        "the run has {} {prefix}-<n> attempts, expected {expected}: {names:?}",
        names.len()
    );
    Ok(names)
}

pub(crate) fn brief(world: &World, run: &Run, attempt: &str) -> Result<String> {
    let path = world
        .home()
        .join("runs")
        .join(&run.id)
        .join("attempts")
        .join(attempt)
        .join("brief.md");
    fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))
}

pub(crate) fn status_json(world: &mut World, run: &Run) -> Result<Value> {
    let done = world.expect(0, &["status", &run.id, "--json"])?;
    serde_json::from_str(&done.stdout).context("status --json did not print JSON")
}

pub(crate) fn status_text(world: &mut World, run: &Run) -> Result<String> {
    Ok(world.expect(0, &["status", &run.id])?.stdout)
}

pub(crate) fn block_reason(status: &Value) -> String {
    status["block_reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

pub(crate) fn head_files(world: &World, run: &Run) -> Result<Vec<String>> {
    let tree = world.git(
        &world.mirror(),
        &["ls-tree", "-r", "--name-only", run.head()],
    )?;
    Ok(tree.lines().map(str::to_owned).collect())
}

pub(crate) fn draft_body(world: &World, run: &Run) -> Result<String> {
    let path = world
        .home()
        .join("runs")
        .join(&run.id)
        .join("pr-draft.json");
    let draft: Value = serde_json::from_str(&fs::read_to_string(&path)?)?;
    Ok(draft["body"].as_str().unwrap_or_default().to_owned())
}

pub(crate) fn mcp_call(world: &mut World, tool: &str, arguments: Value) -> Result<Value> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": tool, "arguments": arguments},
    })
    .to_string();
    let answers = world.converse(&["mcp"], &[(&request, true)])?;
    let answer: Value = serde_json::from_str(&answers[0])?;
    let structured = answer["result"]["structuredContent"].clone();
    if !structured.is_null() {
        return Ok(structured);
    }
    let text = answer["result"]["content"][0]["text"]
        .as_str()
        .context("mcp answer has no structured content or text")?;
    serde_json::from_str(text).context("mcp answer text is not JSON")
}

pub(crate) fn mcp_board(world: &mut World) -> Result<Value> {
    mcp_call(world, "board", json!({}))
}

pub(crate) fn mcp_detail(world: &mut World, run_id: &str) -> Result<Value> {
    mcp_call(world, "run_detail", json!({"run_id": run_id}))
}

pub(crate) fn design_with_file(path: &str, change: &str) -> Value {
    json!({
        "files": [{
            "path": path,
            "change": change,
            "why": "Change the planned file."
        }],
        "data": "No new types.",
        "tests": [{
            "path": "tests/design.test.txt",
            "proves": "Checks the planned behavior."
        }],
        "risks": "none"
    })
}
