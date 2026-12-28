//! `kill -9` in each long step, then `resume` or `close`.

use anyhow::{Result, ensure};
use factory_scenarios::{Run, Scenario, Spec, World};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "killed_in_setup",
        play: in_setup,
    },
    Scenario {
        name: "killed_in_tier1",
        play: in_tier1,
    },
    Scenario {
        name: "killed_in_the_base_check",
        play: in_the_base_check,
    },
    Scenario {
        name: "killed_in_the_formatter",
        play: in_the_formatter,
    },
    Scenario {
        name: "killed_in_a_hidden_set",
        play: in_a_hidden_set,
    },
    Scenario {
        name: "killed_in_the_build",
        play: in_the_build,
    },
    Scenario {
        name: "killed_in_the_review_of_claude",
        play: in_the_review_of_claude,
    },
    Scenario {
        name: "killed_in_the_review_of_agy",
        play: in_the_review_of_agy,
    },
    Scenario {
        name: "killed_in_check_holdout",
        play: in_check_holdout,
    },
    Scenario {
        name: "stopped_by_a_signal",
        play: by_a_signal,
    },
];

/// Kill a run while `widget <step>` works, and check that `verb` stops what it left.
fn killed_in(
    world: &mut World,
    spec: &Spec,
    step: &str,
    (state, verb, after): (&str, &str, &str),
) -> Result<Run> {
    world.write_config()?;
    let spec = world.write_spec(spec)?;
    world.arm(step)?;
    let held = world.kill_in_step(&["run", &spec])?;
    world.disarm(step)?;
    let run = world.newest_run()?;
    ensure!(
        run.state == state,
        "killed in {} and not in {state}",
        run.state
    );
    let run = world.then(0, verb, &run, after)?;
    held.check_stopped()?;
    world.release(step)?;
    Ok(run)
}

fn twice(world: &mut World, spec: &Spec, step: &str, state: &str) -> Result<()> {
    killed_in(world, spec, step, (state, "resume", "VERIFIED"))?;
    killed_in(world, spec, step, (state, "close", "ABORTED"))?;
    Ok(())
}

fn in_setup(world: &mut World) -> Result<()> {
    let spec = Spec::default();
    killed_in(
        world,
        &spec,
        "install",
        ("BASELINE_CHECKING", "resume", "VERIFIED"),
    )?;
    // A new lockfile makes the next run install again.
    world.push_upstream("package-lock.json", "{\"lockfileVersion\": 4}\n")?;
    killed_in(
        world,
        &spec,
        "install",
        ("BASELINE_CHECKING", "close", "ABORTED"),
    )?;
    Ok(())
}

fn in_tier1(world: &mut World) -> Result<()> {
    twice(world, &Spec::default(), "check", "TIER1_CHECKING")
}

fn in_the_base_check(world: &mut World) -> Result<()> {
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "BROKEN\n"}}}))?;
    twice(world, &Spec::default(), "check-base", "TIER1_CHECKING")
}

fn in_the_formatter(world: &mut World) -> Result<()> {
    world.config["verification"]["format_commands"] = json!([["widget", "format"]]);
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "hello world  \n"}}}))?;
    twice(world, &Spec::default(), "format", "DIFF_GATE")
}

fn in_a_hidden_set(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", "hello world\n", &[])?;
    twice(
        world,
        &Spec::with("holdouts: [greets]"),
        "expect",
        "TIER1_CHECKING",
    )
}

/// Kill a run while a worker works. The plan holds only the first attempt.
fn killed_in_worker(world: &mut World, state: &str) -> Result<()> {
    world.write_config()?;
    let spec = world.write_spec(&Spec::default())?;
    for (verb, after) in [("resume", "VERIFIED"), ("close", "ABORTED")] {
        let held = world.kill_in_step(&["run", &spec])?;
        let run = world.newest_run()?;
        ensure!(
            run.state == state,
            "killed in {} and not in {state}",
            run.state
        );
        world.expect(0, &["status", &run.id])?;
        world.then(0, verb, &run, after)?;
        held.check_stopped()?;
    }
    Ok(())
}

fn in_the_build(world: &mut World) -> Result<()> {
    let edits = json!({"src/app.txt": "hell", "src/app.txt.tmp": "partial"});
    world.claude(json!({"builder-1": {"edits": edits, "hold": true}}))?;
    killed_in_worker(world, "EXECUTING")
}

fn in_the_review_of_claude(world: &mut World) -> Result<()> {
    world.use_claude_only();
    world.claude(json!({"verifier-1": {"hold": true}}))?;
    killed_in_worker(world, "TIER3_REVIEWING")
}

fn in_the_review_of_agy(world: &mut World) -> Result<()> {
    // The copy of the login goes away, and what the killed worker wrote into it is not used.
    world.agy(json!({"verifier-1": {"hold": true}}))?;
    killed_in_worker(world, "TIER3_REVIEWING")
}

fn in_check_holdout(world: &mut World) -> Result<()> {
    let patch = "--- a/src/app.txt\n+++ b/src/app.txt\n@@ -1 +1 @@\n-hello\n+hello world\n";
    world.add_hidden_set("greets", "hello world\n", &[patch])?;
    world.arm("expect")?;
    let check = ["check-holdout", "widgets", "greets"];
    let held = world.kill_in_step(&check)?;
    world.disarm("expect")?;
    world.expect(0, &check)?;
    held.check_stopped()
}

fn by_a_signal(world: &mut World) -> Result<()> {
    const HANGUP: i32 = 1;
    const TERMINATE: i32 = 15;
    const INTERRUPT: i32 = 2;
    let spec = world.write_spec(&Spec::default())?;
    world.arm("check")?;
    let mut codes: Vec<Value> = Vec::new();
    for signal in [TERMINATE, HANGUP] {
        let mut started = world.start(&["run", &spec])?;
        let held = world.wait_held(&mut started)?;
        started.signal(signal)?;
        codes.push(world.finish(started)?.exit);
        held.check_stopped()?;
        let left = std::fs::read_dir(world.tmp())?.count();
        ensure!(
            left == 0,
            "{left} temporary folders are left after signal {signal}"
        );
    }
    ensure!(
        codes == [json!(143), json!(129)],
        "the exit codes are {codes:?}"
    );
    world.disarm("check")?;
    let run = world.newest_run()?;
    world.then(0, "resume", &run, "VERIFIED")?;

    world.claude(json!({"builder-1": {"hold": true}}))?;
    let mut started = world.start(&["run", &spec])?;
    let held = world.wait_held(&mut started)?;
    started.signal(TERMINATE)?;
    world.finish(started)?;
    held.check_stopped()?;
    let run = world.newest_run()?;
    world.then(0, "resume", &run, "VERIFIED")?;

    // Ctrl-C. A program may end with a code or by the signal itself.
    let mut started = world.start(&["run", &spec])?;
    let held = world.wait_held(&mut started)?;
    started.signal(INTERRUPT)?;
    let done = started.finish()?;
    ensure!(done.exit != 0, "Ctrl-C ended a run with exit 0");
    held.check_stopped()?;
    let run = world.newest_run()?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}
