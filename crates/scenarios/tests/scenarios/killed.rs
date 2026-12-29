//! `kill -9` in each long step, then `resume` or `close`.

use anyhow::{Result, ensure};
use factory_scenarios::{Run, Scenario, Spec, World, alive, claude_login};
use serde_json::{Value, json};

const HANGUP: i32 = 1;
const TERMINATE: i32 = 15;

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
        name: "killed_in_the_check_of_a_hidden_set",
        play: in_the_check_of_a_hidden_set,
    },
    Scenario {
        name: "killed_beside_a_working_run",
        play: beside_a_working_run,
    },
    Scenario {
        name: "killed_after_the_verdict",
        play: after_the_verdict,
    },
    Scenario {
        name: "stopped_by_a_signal",
        play: by_a_signal,
    },
    Scenario {
        name: "hangup_under_nohup",
        play: hangup_under_nohup,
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
    if step == "expect" {
        let below_home = held.folder().starts_with(world.home());
        ensure!(below_home, "hidden tests ran in {:?}", held.folder());
    }
    // From now on a step fails if it starts beside one that waits.
    let alone = world.write_file("keep/alone", "")?;
    let hidden = world.write_file("toolchain/keep/alone", "")?;
    let run = world.then(i32::from(after == "BLOCKED_BASELINE"), verb, &run, after)?;
    std::fs::remove_file(alone)?;
    std::fs::remove_file(hidden)?;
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
    twice(world, &Spec::default(), "check", "TIER1_CHECKING")?;
    // The command has ended, and a process that it started still runs in its group.
    let commands = json!([["widget", "check"], ["widget", "behind"]]);
    world.config["verification"]["tier1_commands"] = commands;
    let killed = ("TIER1_CHECKING", "resume", "VERIFIED");
    killed_in(world, &Spec::default(), "wait", killed)?;
    Ok(())
}

fn in_the_base_check(world: &mut World) -> Result<()> {
    // The ledger holds this command without the secret, and a resume still finds it.
    let commands = json!([
        ["widget", "check", "--token=ghp_Heron0123456789abcdef"],
        ["widget", "lint"]
    ]);
    world.config["verification"]["tier1_commands"] = commands;
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "BROKEN\n"}}}))?;
    twice(world, &Spec::default(), "check-base", "TIER1_CHECKING")?;
    // The second check of the base repeats all its commands.
    world.claude(json!({
        "builder-1": {"edits": {"src/app.txt": "BROKEN\n"}},
        "builder-2": {"edits": {"src/app.txt": "hello there \n"}},
    }))?;
    let killed = ("TIER1_CHECKING", "resume", "VERIFIED");
    killed_in(world, &Spec::default(), "lint-base", killed)?;
    world.push_upstream("src/app.txt", "BROKEN base\n")?;
    let killed = ("TIER1_CHECKING", "resume", "BLOCKED_BASELINE");
    killed_in(world, &Spec::default(), "check-base", killed)?;
    Ok(())
}

fn in_the_formatter(world: &mut World) -> Result<()> {
    world.config["verification"]["format_commands"] = json!([["widget", "format"]]);
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "hello world  \n"}}}))?;
    twice(world, &Spec::default(), "format", "DIFF_GATE")?;

    // The branch has the formatted commit, and the ledger does not know it. The next commit still
    // follows the one of the builder.
    world.arm("format")?;
    let spec = world.write_spec(&Spec::default())?;
    let held = world.kill_in_step(&["run", &spec])?;
    world.disarm("format")?;
    let run = world.newest_run()?;
    let clone = world.home().join("work").join(&run.id);
    std::fs::write(clone.join("src/app.txt"), "hello world\n")?;
    world.git(&clone, &["commit", "-q", "-a", "-m", "Format the change"])?;
    let branch = format!("+HEAD:refs/heads/{}", run.branch);
    world.git(
        &world.mirror(),
        &["fetch", "-q", &clone.to_string_lossy(), &branch],
    )?;
    world.config["verification"]["format_commands"] = json!([["widget", "format-fails"]]);
    world.write_config()?;
    world.then(0, "resume", &run, "VERIFIED")?;
    held.check_stopped()
}

fn in_a_hidden_set(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", "hello world\n", &[])?;
    // hStack removes only the folders of the run.
    std::fs::create_dir(world.home().join("hstack-holdout-0123abcd"))?;
    twice(
        world,
        &Spec::with("holdouts: [greets]"),
        "expect",
        "TIER1_CHECKING",
    )
}

fn greeting_patch(text: &str) -> String {
    format!("--- a/src/app.txt\n+++ b/src/app.txt\n@@ -1 +1 @@\n-hello\n+{text}\n")
}

fn in_the_check_of_a_hidden_set(world: &mut World) -> Result<()> {
    let (right, wrong) = (greeting_patch("hello world"), greeting_patch("hello moon"));
    world.add_hidden_set("greets", "hello world\n", &[&right])?;
    world.add_hidden_set("wrong", "hello world\n", &[&right, &wrong])?;
    for (set, after) in [("greets", "VERIFIED"), ("wrong", "BLOCKED_BASELINE")] {
        let spec = Spec::with(&format!("holdouts: [{set}]"));
        killed_in(
            world,
            &spec,
            "expect",
            ("BASELINE_CHECKING", "resume", after),
        )?;
    }
    Ok(())
}

/// A second run works in the same home and in the same temporary folder.
fn beside_a_working_run(world: &mut World) -> Result<()> {
    world.write_config()?;
    world.add_repo("gadgets")?;
    let mut spec = Spec {
        repo: "gadgets".into(),
        ..Spec::default()
    };
    let other = world.write_spec(&spec)?;
    world.arm("check")?;
    let mut working = world.start(&["run", &other])?;
    let held = world.wait_held(&mut working)?;
    world.disarm("check")?;

    spec = Spec {
        id: "wi-2".into(),
        ..Spec::default()
    };
    let spec = world.write_spec(&spec)?;
    world.push_upstream("package-lock.json", "{\"lockfileVersion\": 4}\n")?;
    for (step, verb) in [
        ("install", "resume"),
        ("lint", "resume"),
        ("review", "close"),
    ] {
        let killed = if step == "review" {
            world.agy(json!({"verifier-1": {"hold": true}}))?;
            world.kill_in_step_after_beat(&["run", &spec])?
        } else {
            world.arm(step)?;
            world.kill_in_step(&["run", &spec])?
        };
        if step != "review" {
            world.disarm(step)?;
        }
        let run = world.newest_run()?;
        world.then(
            0,
            verb,
            &run,
            if verb == "close" {
                "ABORTED"
            } else {
                "VERIFIED"
            },
        )?;
        killed.check_stopped()?;
        ensure!(alive(held.pid), "{verb} stopped the command of another run");
        ensure!(
            held.folder().join("held").exists(),
            "{verb} removed a folder of another run"
        );
    }
    world.agy(json!({}))?;
    world.release("check")?;
    let done = world.finish(working)?;
    ensure!(done.exit == 0, "the other run ended with {}", done.exit);
    Ok(())
}

/// The verdict is in the ledger, and hStack was killed before it moved the run on.
fn after_the_verdict(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    std::fs::remove_file(
        world
            .home()
            .join("runs")
            .join(&run.id)
            .join("pr-draft.json"),
    )?;
    world.rewind(&run, "TIER3_REVIEWING")?;
    // A second review would stop the run.
    world.agy(json!({"verifier-2": {"exit": 1}}))?;
    world.then(0, "resume", &run, "VERIFIED")?;

    let finding = json!({"severity": "blocking", "path": "src/app.txt", "line": 1,
        "message": "greets only half the world"});
    let failed = json!({"verdict": {"verdict": "FAIL", "findings": [finding]}});
    world.agy(json!({"verifier-1": failed}))?;
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "hello half world\n"}}}))?;
    world.config["budgets"]["max_fix_rounds"] = json!(0);
    let run = world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    world.rewind(&run, "TIER3_REVIEWING")?;
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.write_config()?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

/// Kill a run while a worker works. The plan holds only the first attempt.
///
/// `has_copy` says whether that attempt holds a copy of a login. The next command deletes it.
fn killed_in_worker(world: &mut World, state: &str, attempt: &str, has_copy: bool) -> Result<()> {
    world.write_config()?;
    let spec = world.write_spec(&Spec::default())?;
    for (verb, after) in [("resume", "VERIFIED"), ("close", "ABORTED")] {
        let held = world.kill_in_step_after_beat(&["run", &spec])?;
        let run = world.newest_run()?;
        ensure!(
            run.state == state,
            "killed in {} and not in {state}",
            run.state
        );
        let copy = world.attempt(&run, attempt).join("home");
        ensure!(copy.exists() == has_copy, "{} is wrong", copy.display());
        world.expect(0, &["status", &run.id])?;
        world.then(0, verb, &run, after)?;
        held.check_stopped()?;
        ensure!(!copy.exists(), "{verb} left {}", copy.display());
    }
    Ok(())
}

fn in_the_build(world: &mut World) -> Result<()> {
    let edits = json!({"src/app.txt": "hell", "src/app.txt.tmp": "partial"});
    world.claude(json!({"builder-1": {"edits": edits, "hold": true}}))?;
    killed_in_worker(world, "EXECUTING", "builder-1", claude_login::IN_A_FILE)
}

fn in_the_review_of_claude(world: &mut World) -> Result<()> {
    world.use_claude_only();
    world.claude(json!({"verifier-1": {"hold": true}}))?;
    let has_copy = claude_login::IN_A_FILE;
    killed_in_worker(world, "TIER3_REVIEWING", "verifier-1", has_copy)
}

fn in_the_review_of_agy(world: &mut World) -> Result<()> {
    // The copy of the login goes away, and what the killed worker wrote into it is not used.
    // This worker goes on writing its login until it is stopped.
    world.agy(json!({"verifier-1": {"hold": true, "keeps_login": true}}))?;
    killed_in_worker(world, "TIER3_REVIEWING", "verifier-1", true)
}

fn in_check_holdout(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", "hello world\n", &[&greeting_patch("hello world")])?;
    world.arm("expect")?;
    let check = ["check-holdout", "widgets", "greets"];
    let held = world.kill_in_step(&check)?;
    world.disarm("expect")?;
    world.expect(0, &check)?;
    held.check_stopped()
}

/// `nohup hstack run` goes on after its terminal closes, and still obeys SIGTERM.
fn hangup_under_nohup(world: &mut World) -> Result<()> {
    let spec = world.write_spec(&Spec::default())?;
    world.arm("check")?;
    let mut started = world.start_under_nohup(&["run", &spec])?;
    let held = world.wait_held(&mut started)?;
    started.signal(HANGUP)?;
    std::thread::sleep(std::time::Duration::from_secs(1));
    ensure!(alive(held.pid), "the hangup stopped the run");
    started.signal(TERMINATE)?;
    let done = started.finish()?;
    ensure!(done.exit == 143, "the run ended with {}", done.exit);
    held.check_stopped()
}

fn by_a_signal(world: &mut World) -> Result<()> {
    const INTERRUPT: i32 = 2;
    world.add_hidden_set("greets", "hello world\n", &[])?;
    let spec = world.write_spec(&Spec::with("holdouts: [greets]"))?;
    let mut codes: Vec<Value> = Vec::new();
    for (step, signal) in [
        ("install", HANGUP),
        ("check", TERMINATE),
        ("check", HANGUP),
        ("expect", TERMINATE),
    ] {
        world.arm(step)?;
        let mut started = world.start(&["run", &spec])?;
        let held = world.wait_held(&mut started)?;
        started.signal(signal)?;
        codes.push(world.finish(started)?.exit);
        held.check_stopped()?;
        world.disarm(step)?;
        let left = std::fs::read_dir(world.tmp())?.count();
        ensure!(
            left == 0,
            "{left} temporary folders are left after signal {signal} in {step}"
        );
    }
    ensure!(
        codes == [129, 143, 129, 143].map(|code| json!(code)),
        "the exit codes are {codes:?}"
    );
    let run = world.newest_run()?;
    world.then(0, "resume", &run, "VERIFIED")?;

    world.claude(json!({"builder-1": {"hold": true}}))?;
    let mut started = world.start(&["run", &spec])?;
    let held = world.wait_held(&mut started)?;
    world.wait_for_beat(&held, &mut started)?;
    started.signal(TERMINATE)?;
    world.finish(started)?;
    held.check_stopped()?;
    let run = world.newest_run()?;
    world.then(0, "resume", &run, "VERIFIED")?;

    // Ctrl-C. A program may end with a code or by the signal itself.
    let mut started = world.start(&["run", &spec])?;
    let held = world.wait_held(&mut started)?;
    world.wait_for_beat(&held, &mut started)?;
    started.signal(INTERRUPT)?;
    let done = started.finish()?;
    ensure!(done.exit != 0, "Ctrl-C ended a run with exit 0");
    held.check_stopped()?;
    let run = world.newest_run()?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}
