//! Hidden test sets.

use std::fs;

use anyhow::{Result, ensure};
use factory_scenarios::{Run, Scenario, Spec, World};
use serde_json::json;

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "hidden_sets_pass",
        play: sets_pass,
    },
    Scenario {
        name: "hidden_set_costs_a_fix_round",
        play: set_costs_a_fix_round,
    },
    Scenario {
        name: "hidden_set_stays_red",
        play: set_stays_red,
    },
    Scenario {
        name: "hidden_set_is_shadowed",
        play: set_is_shadowed,
    },
    Scenario {
        name: "hidden_set_fails_its_own_check",
        play: set_fails_its_own_check,
    },
    Scenario {
        name: "hidden_set_changes_during_a_run",
        play: set_changes,
    },
    Scenario {
        name: "check_holdout",
        play: check_holdout,
    },
];

const WANTS: &str = "hello world\n";

fn patch(text: &str) -> String {
    format!("--- a/src/app.txt\n+++ b/src/app.txt\n@@ -1 +1 @@\n-hello\n+{text}\n")
}

fn spec() -> Spec {
    Spec::with("holdouts: [greets]")
}

fn sets_pass(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", WANTS, &[&patch("hello world")])?;
    world.add_hidden_set("unproven", WANTS, &[])?;
    // This one passes only in the cage of Tier 1.
    world.add_hidden_set("caged", WANTS, &[&patch("hello world")])?;
    let file = "tests/hidden/greeting.txt";
    let manifest = format!(
        "files = [\"{file}\"]\n\
         commands = [[\"widget\", \"expect\", \"{file}\"], [\"widget\", \"cannot-read\", \"../../repos/widgets.toml\"]]\n"
    );
    world.write_file(
        "home/.hstack/holdouts/widgets/caged/holdout.toml",
        &manifest,
    )?;
    let all = Spec::with("holdouts: [greets, unproven, caged]");
    let run = world.run_spec_to(&all, "VERIFIED")?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    // The second run does not check the patch again.
    world.run_spec_to(&all, "VERIFIED")?;
    fs::remove_dir_all(world.home().join("holdouts"))?;
    world.expect(0, &["status", &run.id])?;
    Ok(())
}

fn set_costs_a_fix_round(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", WANTS, &[])?;
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "hello there\n"}}}))?;
    let run = world.run_spec_to(&spec(), "VERIFIED")?;
    let brief = fs::read_to_string(world.attempt(&run, "builder-2").join("brief.md"))?;
    for word in ["greets", "HIDDEN-TEST-OUTPUT", "tests/hidden"] {
        ensure!(
            !brief.contains(word),
            "the brief tells the builder about {word}"
        );
    }
    Ok(())
}

fn set_stays_red(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", "hello moon\n", &[])?;
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.claude(json!({"builder-2": {"edits": {"src/app.txt": "hello there\n"}}}))?;
    world.run_spec_to(&spec(), "BLOCKED_CIRCUIT_BREAKER")?;
    Ok(())
}

fn set_is_shadowed(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", WANTS, &[])?;
    let edits = json!({"src/app.txt": "hello world\n", "tests/Hidden/mine.txt": "mine\n"});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    world.run_spec_to(&spec(), "BLOCKED_CIRCUIT_BREAKER")?;
    Ok(())
}

fn set_fails_its_own_check(world: &mut World) -> Result<()> {
    world.full_text = true;
    world.add_hidden_set("greets", WANTS, &[&patch("hello world")])?;
    world.add_hidden_set(
        "wrong",
        WANTS,
        &[&patch("hello world"), &patch("hello moon")],
    )?;
    world.add_hidden_set("always-green", "hello\n", &[&patch("hello world")])?;
    // The advice names the base branch, because it is not the usual one here.
    world.config["default_base_branch"] = json!("release");
    for sets in ["greets, wrong", "always-green"] {
        let spec = Spec::with(&format!("holdouts: [{sets}]"));
        world.run_spec_to(&spec, "BLOCKED_BASELINE")?;
    }
    Ok(())
}

/// Start a run and change the set after the run read it and before the run is recorded.
fn changed_at_intake(world: &mut World) -> Result<Run> {
    world.write_config()?;
    let spec = world.write_spec(&spec())?;
    world.arm("git-fetch")?;
    let mut started = world.start(&["run", &spec])?;
    world.wait_held(&mut started)?;
    world.disarm("git-fetch")?;
    world.add_hidden_set("greets", "hello moon\n", &[])?;
    world.release("git-fetch")?;
    let done = world.finish(started)?;
    ensure!(done.exit == 1, "a changed set did not stop the run");
    let run = world.newest_run()?;
    ensure!(run.state == "INTAKE", "the run is {}", run.state);
    world.add_hidden_set("greets", WANTS, &[])?;
    Ok(run)
}

fn set_changes(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", WANTS, &[])?;
    let run = changed_at_intake(world)?;
    world.then(0, "resume", &run, "VERIFIED")?;
    let run = changed_at_intake(world)?;
    world.then(0, "close", &run, "ABORTED")?;

    world.agy(json!({"verifier-1": {"exit": 1}}))?;
    let run = world.run_spec_to(&spec(), "BLOCKED_VERIFIER_UNAVAILABLE")?;
    let sha = run.head().to_owned();
    // The last result of the set at this commit decides.
    let result = |changes: &str| {
        format!(
            "INSERT INTO events SELECT (SELECT MAX(event_id) + 1 FROM events WHERE run_id = '{0}'),
                 run_id, kind, head_sha, from_state, to_state, json_set(detail_json, {changes}),
                 created_at
             FROM events WHERE run_id = '{0}' AND detail_json LIKE '%\"holdout\"%'
             ORDER BY event_id LIMIT 1;",
            run.id
        )
    };
    let words = [
        "override-verifier",
        &run.id,
        "--sha",
        &sha,
        "--reason",
        "read it",
    ];
    for (changes, code) in [
        ("'$.passed', json('false')", 1),
        ("'$.sha256', 'another set'", 1),
        ("'$.passed', json('true')", 0),
    ] {
        world.change_ledger(&result(changes))?;
        world.expect(code, &words)?;
    }

    world.arm("check")?;
    let text = world.write_spec(&spec())?;
    let held = world.kill_in_step(&["run", &text])?;
    world.disarm("check")?;
    world.add_hidden_set("greets", "hello moon\n", &[])?;
    let run = world.newest_run()?;
    world.then(1, "resume", &run, "TIER1_CHECKING")?;
    held.check_stopped()?;
    world.add_hidden_set("greets", WANTS, &[])?;
    world.agy(json!({}))?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn check_holdout(world: &mut World) -> Result<()> {
    let check = |name: &'static str| ["check-holdout", "widgets", name];
    let (right, wrong) = (patch("hello world"), patch("hello moon"));
    world.add_hidden_set("right", WANTS, &[&right])?;
    world.add_hidden_set("half-right", WANTS, &[&right, &wrong, "not a patch\n"])?;
    world.add_hidden_set("unproven", WANTS, &[])?;
    world.add_hidden_set("always-green", "hello\n", &[&right])?;
    world.expect(0, &check("right"))?;
    for name in ["half-right", "unproven", "always-green", "missing"] {
        world.expect(1, &check(name))?;
    }
    // Each way of a patch to stand in the place of a hidden file, or to change it.
    let new_file = |path: &str, mode: &str, text: &str| {
        format!("--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+{text}\n").replace(
            "--- /dev/null",
            &format!("diff --git a/{path} b/{path}\nnew file mode {mode}\n--- /dev/null"),
        )
    };
    let link = |path: &str, target: &str| {
        new_file(path, "120000", target) + "\\ No newline at end of file\n"
    };
    let file = "tests/hidden/greeting.txt";
    for (name, more) in [
        ("adds-the-file", new_file(file, "100644", "hello world")),
        (
            "adds-its-name-in-capitals",
            new_file("tests/hidden/GREETING.txt", "100644", "x"),
        ),
        (
            "adds-its-folder-in-capitals",
            new_file("tests/Hidden/mine.txt", "100644", "x"),
        ),
        ("links-its-folder", link("tests/hidden", "../src")),
        ("links-to-nothing", link(file, "nowhere.txt")),
    ] {
        world.add_hidden_set(name, WANTS, &[&right, &(right.clone() + &more)])?;
        world.expect(1, &check(name))?;
    }

    let on = |branch: &'static str| ["check-holdout", "widgets", "right", "--base-branch", branch];
    let main = world.git(&world.origin(), &["rev-parse", "refs/heads/main"])?;
    let release = world.push_upstream("src/app.txt", WANTS)?;
    world.git(
        &world.origin(),
        &["update-ref", "refs/heads/release", &release],
    )?;
    world.git(&world.origin(), &["update-ref", "refs/heads/main", &main])?;
    world.config["default_base_branch"] = json!("release");
    world.write_config()?;
    world.expect(1, &check("right"))?;
    world.expect(0, &on("main"))?;
    for wrong in ["missing", ""] {
        world.expect(1, &on(wrong))?;
    }
    // The base branch now holds a file of the set, and a patch that removes it makes no room.
    world.push_upstream("src/app.txt", "hello\n")?;
    world.push_upstream(file, WANTS)?;
    let removes = format!("--- a/{file}\n+++ /dev/null\n@@ -1 +0,0 @@\n-hello world\n");
    world.add_hidden_set("right", WANTS, &[&right, &(right.clone() + &removes)])?;
    world.expect(1, &on("main"))?;
    world.expect(1, &["check-holdout", "gadgets", "right"])?;

    let files = |name: &str| format!("home/.hstack/holdouts/widgets/{name}");
    let refused = [
        ("extra-entry", "notes.txt", "x"),
        ("patch-gap", "reference-3.patch", "x"),
        ("extra-file", "files/tests/hidden/more.txt", "x"),
        ("bad-toml", "holdout.toml", "files = ["),
        (
            "no-commands",
            "holdout.toml",
            "files = [\"tests/hidden/greeting.txt\"]\ncommands = []\n",
        ),
        (
            "unknown-key",
            "holdout.toml",
            "files = []\ncommands = []\nshell = true\n",
        ),
        (
            "escape",
            "holdout.toml",
            "files = [\"../tests/hidden/greeting.txt\"]\ncommands = [[\"widget\"]]\n",
        ),
        (
            "git-folder",
            "holdout.toml",
            "files = [\"tests/hidden/greeting.txt\", \".GIT/config\"]\ncommands = [[\"widget\"]]\n",
        ),
    ];
    for (name, file, text) in refused {
        world.add_hidden_set(name, WANTS, &[])?;
        world.write_file(&format!("{}/{file}", files(name)), text)?;
        world.expect(1, &["check-holdout", "widgets", name])?;
    }
    Ok(())
}
