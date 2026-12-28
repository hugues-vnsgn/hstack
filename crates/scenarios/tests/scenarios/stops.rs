//! A usage limit and a refused login, and the edits that a stopped builder leaves.

use anyhow::Result;
use factory_scenarios::{Scenario, World};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "builder_quota_and_unfinished_edits",
        play: unfinished_edits,
    },
    Scenario {
        name: "unfinished_edits_break_the_diff_gate",
        play: refused_edits,
    },
    Scenario {
        name: "quota_stop_then_close",
        play: quota_stop_then_close,
    },
    Scenario {
        name: "quota_of_agy",
        play: quota_of_agy,
    },
    Scenario {
        name: "login_renewed",
        play: login_renewed,
    },
    Scenario {
        name: "login_lost",
        play: login_lost,
    },
];

fn quota(edits: Value) -> Value {
    let result = json!({"is_error": true, "api_error_status": 429, "result": "usage limit"});
    json!({"edits": edits, "exit": 1, "result": result})
}

fn unfinished_edits(world: &mut World) -> Result<()> {
    let first = json!({"src/app.txt": "hello w\n", "src/half.txt": "half\n", "README.md": null});
    world.claude(json!({
        "builder-1": quota(first),
        "builder-2": quota(json!({"src/half.txt": null, "src/other half.txt": "half\n"})),
        "builder-3": {"edits": {"src/app.txt": "hello world\n"}},
    }))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    let run = world.then(1, "resume", &run, "BLOCKED_BUILDER_QUOTA")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn refused_edits(world: &mut World) -> Result<()> {
    let edits = json!({"src/half.txt": "half\n", "config/settings.yml": "level: 9\n"});
    world.claude(json!({"builder-1": quota(edits)}))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn quota_stop_then_close(world: &mut World) -> Result<()> {
    world.claude(json!({"builder-1": quota(json!({}))}))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    world.then(0, "close", &run, "ABORTED")?;
    Ok(())
}

fn quota_of_agy(world: &mut World) -> Result<()> {
    world.use_agy_only();
    world.agy(json!({
        "builder-1": {"quota": 0.0},
        "builder-2": {"exit": 1, "stdout": "", "stderr": "RESOURCE_EXHAUSTED: quota exceeded\n"},
        // A quota that cannot be read does not stop a worker.
        "builder-3": {"quota": -1.0},
    }))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    let run = world.then(1, "resume", &run, "BLOCKED_BUILDER_QUOTA")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn keep_renewals(world: &mut World) -> Result<()> {
    let log = std::fs::read_to_string(world.user_home().join("renewals.jsonl"))?;
    let calls = log
        .lines()
        .map(serde_json::from_str)
        .collect::<serde_json::Result<Vec<Value>>>()?;
    world.notes.insert("renewals".into(), json!(calls));
    Ok(())
}

fn login_renewed(world: &mut World) -> Result<()> {
    world.use_claude_only();
    world.set_claude(&json!({"login": "ended", "attempts": {
        "builder-1": {"edits": {"src/half.txt": "half\n"}},
        "verifier-1": {"login": "ended"},
    }}))?;
    world.run_to("VERIFIED")?;
    keep_renewals(world)
}

fn login_lost(world: &mut World) -> Result<()> {
    world.use_claude_only();
    world.set_claude(&json!({"login": "ended", "renewal": "fails"}))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    // The second refusal comes right after a renewal that seemed to work.
    world.claude(json!({"builder-2": {"login": "ended"}, "builder-3": {"login": "ended"}}))?;
    let run = world.then(1, "resume", &run, "BLOCKED_BUILDER_QUOTA")?;
    world
        .set_claude(&json!({"renewal": "fails", "attempts": {"verifier-1": {"login": "ended"}}}))?;
    let run = world.then(1, "resume", &run, "BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    keep_renewals(world)
}
