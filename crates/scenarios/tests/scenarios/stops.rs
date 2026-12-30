//! A usage limit and a refused login, and the edits that a stopped builder leaves.

use anyhow::Result;
use factory_scenarios::{Scenario, Spec, World};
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
        name: "login_renewed_for_all_workers",
        play: login_renewed_for_all,
    },
    Scenario {
        name: "login_lost",
        play: login_lost,
    },
    Scenario {
        name: "stopped_in_a_fix_round",
        play: stopped_in_a_fix_round,
    },
    Scenario {
        name: "killed_after_a_quota_stop",
        play: killed_after_a_quota_stop,
    },
    Scenario {
        name: "killed_in_the_login_renewal",
        play: killed_in_the_renewal,
    },
    Scenario {
        name: "mirror_deleted_after_a_quota_stop",
        play: mirror_deleted,
    },
];

fn quota(edits: Value) -> Value {
    let result = json!({"is_error": true, "api_error_status": 429, "result": "usage limit"});
    json!({"edits": edits, "exit": 1, "result": result})
}

fn unfinished_edits(world: &mut World) -> Result<()> {
    let secret = "src/ghp_Stop00123456789abcdefABCDEF012345.txt";
    let first = json!({"src/app.txt": "hello w\n", "src/half.txt": "half\n", "README.md": null,
        "config/settings.yml": "level: 2\n", "node_modules/ignored.txt": "x", secret: "token\n"});
    let second = json!({"src/half.txt": null, "src/other half.txt": "half\n", secret: null,
        "src/app.txt": "hello world\n"});
    world.claude(json!({
        "builder-1": quota(first),
        "builder-2": quota(second),
        "builder-3": {"edits": {}},
    }))?;
    let spec = Spec::with("allowed_protected_paths: ['config/**']");
    let run = world.run_spec_to(&spec, "BLOCKED_BUILDER_QUOTA")?;
    let run = world.then(1, "resume", &run, "BLOCKED_BUILDER_QUOTA")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn refused_edits(world: &mut World) -> Result<()> {
    let secret = "config/ghp_Stop00123456789abcdefABCDEF012345.yml";
    let edits = json!({"src/half.txt": "half\n", "config/settings.yml": "level: 9\n",
        secret: "level: 9\n"});
    world.full_text = true;
    world.claude(json!({"builder-1": quota(edits.clone())}))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    // After the edits that stayed away, only the newer ones come back.
    let later = json!({"src/app.txt": "hello w\n", "src/later.txt": "later\n"});
    world.claude(json!({"builder-1": quota(edits), "builder-2": quota(later)}))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    let run = world.then(1, "resume", &run, "BLOCKED_BUILDER_QUOTA")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

/// The edits of a finished round are in its commit and never come back, and the edits of two
/// stops add up on that commit.
fn stopped_in_a_fix_round(world: &mut World) -> Result<()> {
    let revoked = json!({"is_error": true, "api_error": "token_revoked", "api_error_status": 403,
        "result": "Failed to authenticate."});
    let finish = json!({"src/app.txt": "BROKEN\n", "src/half.txt": null, "src/new.txt": "new\n"});
    let more = json!({"src/app.txt": "BROKEN\n", "src/more.txt": "more\n"});
    let last = json!({"src/app.txt": "BROKEN\n", "src/last.txt": "last\n"});
    let half = json!({"src/app.txt": "hello w\n", "src/half.txt": "half\n"});
    world.set_claude(&json!({"renewal": "fails", "attempts": {
        "builder-1": quota(half),
        "builder-2": {"edits": finish},
        "builder-3": {"edits": more, "exit": 1, "result": revoked},
        "builder-4": quota(last),
        "builder-5": {"edits": {"src/app.txt": "still BROKEN\n"}},
    }}))?;
    let mut run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    for _ in 0..2 {
        run = world.then(1, "resume", &run, "BLOCKED_BUILDER_QUOTA")?;
    }
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn killed_after_a_quota_stop(world: &mut World) -> Result<()> {
    let half = json!({"src/app.txt": "hello w\n", "src/half.txt": "half\n"});
    let dead = json!({"src/app.txt": "hell\n", "src/dead.txt": "dead\n"});
    world.claude(json!({"builder-1": quota(half), "builder-2": {"edits": dead, "hold": true}}))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    let held = world.kill_in_step_after_beat(&["resume", &run.id])?;
    world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()
}

/// The edits are saved before the renewal, so a kill in it loses nothing.
fn killed_in_the_renewal(world: &mut World) -> Result<()> {
    let half = json!({"src/app.txt": "hello w\n", "src/half.txt": "half\n"});
    world.set_claude(&json!({"renewal": "waits", "attempts": {
        "builder-1": {"edits": half, "login": "ended"},
    }}))?;
    world.write_config()?;
    let spec = world.write_spec(&Spec::default())?;
    let held = world.kill_in_step(&["run", &spec])?;
    held.release()?;
    held.check_stopped()?;
    let run = world.newest_run()?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn mirror_deleted(world: &mut World) -> Result<()> {
    world.claude(json!({"builder-1": quota(json!({"src/half.txt": "half\n"}))}))?;
    let run = world.run_to("BLOCKED_BUILDER_QUOTA")?;
    std::fs::remove_dir_all(world.mirror())?;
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
    world.set_claude(&json!({"attempts": {
        "builder-1": {"edits": {"src/half.txt": "half\n"}, "login": "ended"},
        "verifier-1": {"login": "ended"},
    }}))?;
    world.run_to("VERIFIED")?;
    keep_renewals(world)
}

/// Every worker is refused until the user's login is new. So the ones after the renewal must have got
/// the new one.
fn login_renewed_for_all(world: &mut World) -> Result<()> {
    world.use_claude_only();
    world.set_claude(&json!({"login": "ended"}))?;
    world.run_to("VERIFIED")?;
    keep_renewals(world)
}

fn login_lost(world: &mut World) -> Result<()> {
    world.use_claude_only();
    world
        .set_claude(&json!({"renewal": "fails", "attempts": {"builder-1": {"login": "ended"}}}))?;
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
