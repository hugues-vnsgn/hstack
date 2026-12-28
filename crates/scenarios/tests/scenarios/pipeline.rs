//! A run from its spec to `MERGED`, and what stops it on the way to the review.

use anyhow::{Result, ensure};
use factory_scenarios::{Scenario, Spec, World};
use serde_json::json;

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "verified_published_merged",
        play: verified_published_merged,
    },
    Scenario {
        name: "usual_base_branch_and_ssh_origin",
        play: usual_base_branch,
    },
    Scenario {
        name: "builder_fails",
        play: builder_fails,
    },
    Scenario {
        name: "builder_hits_a_limit",
        play: builder_hits_a_limit,
    },
    Scenario {
        name: "builder_is_denied_a_tool",
        play: builder_is_denied,
    },
    Scenario {
        name: "fix_round_after_red_tier1",
        play: fix_round_after_red_tier1,
    },
    Scenario {
        name: "fix_rounds_run_out",
        play: fix_rounds_run_out,
    },
    Scenario {
        name: "fix_round_without_a_change",
        play: fix_round_without_a_change,
    },
    Scenario {
        name: "red_base",
        play: red_base,
    },
    Scenario {
        name: "red_base_that_the_spec_allows",
        play: allowed_red_base,
    },
    Scenario {
        name: "base_checked_for_a_later_command",
        play: base_checked_again,
    },
    Scenario {
        name: "red_base_found_in_a_later_round",
        play: base_red_later,
    },
    Scenario {
        name: "flaky_test",
        play: flaky_test,
    },
    Scenario {
        name: "format_commands",
        play: format_commands,
    },
    Scenario {
        name: "format_commands_with_faults",
        play: format_faults,
    },
    Scenario {
        name: "tool_cache_and_environment",
        play: cache_and_environment,
    },
    Scenario {
        name: "tier1_cage",
        play: tier1_cage,
    },
    Scenario {
        name: "tier1_hangs",
        play: tier1_hangs,
    },
    Scenario {
        name: "secrets_stay_out",
        play: secrets_stay_out,
    },
];

fn verified_published_merged(world: &mut World) -> Result<()> {
    world.full_text = true;
    let run = world.run_to("VERIFIED")?;
    let canary = world.root().join("hook-ran");
    let hook = format!("#!/bin/sh\ntouch '{}'\n", canary.display());
    world.write_program("home/.hstack/mirrors/widgets.git/hooks/pre-push", &hook)?;
    let run = world.then(0, "publish", &run, "PR_OPENED")?;
    ensure!(!canary.exists(), "the push ran a hook of the mirror");
    world.then(0, "merge", &run, "MERGED")?;
    world.expect(0, &["status"])?;
    world.expect(0, &["status", &run.id])?;
    // The Python factory refuses a ledger whose schema has another text.
    let query = "SELECT type, name, tbl_name, sql, user_version, journal_mode FROM sqlite_schema, \
                 pragma_user_version, pragma_journal_mode ORDER BY name";
    let schema = world.query(&world.ledger(), query)?;
    world.notes.insert("schema".into(), schema);
    Ok(())
}

fn usual_base_branch(world: &mut World) -> Result<()> {
    let main = world.git(&world.origin(), &["rev-parse", "refs/heads/main"])?;
    let release = world.push_upstream("VERSION", "2.0\n")?;
    world.git(
        &world.origin(),
        &["update-ref", "refs/heads/release", &release],
    )?;
    world.git(&world.origin(), &["update-ref", "refs/heads/main", &main])?;
    let ssh = "git@github.com:acme/widgets.git";
    world.git(&world.owner(), &["remote", "set-url", "origin", ssh])?;
    world.config["default_base_branch"] = json!("release");
    let spec = Spec {
        front: Vec::new(),
        ..Spec::default()
    };
    let run = world.run_spec_to(&spec, "VERIFIED")?;
    ensure!(
        run.base == release,
        "the run does not start from the release branch"
    );
    Ok(())
}

fn builder_fails(world: &mut World) -> Result<()> {
    for step in [
        json!({"edits": {}}),
        json!({"edits": {"src/app.txt": "hello\n"}}),
        json!({"stdout": "Segmentation fault\n", "stderr": "core dumped\n", "exit": 139}),
        json!({"exit": 1, "result": {"is_error": true, "result": "The model stopped."}}),
    ] {
        world.claude(json!({"builder-1": step}))?;
        world.run_to("FAILED_WORKER")?;
    }
    let run = world.newest_run()?;
    world.then(1, "resume", &run, "FAILED_WORKER")?;
    Ok(())
}

fn builder_hits_a_limit(world: &mut World) -> Result<()> {
    let result = json!({"subtype": "error_max_turns", "is_error": true, "result": ""});
    world.claude(json!({"builder-1": {"exit": 1, "result": result}}))?;
    world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    world.config["budgets"]["max_worker_timeout_s"] = json!(4);
    world.claude(json!({"builder-1": {"hold": true}}))?;
    world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    Ok(())
}

fn builder_is_denied(world: &mut World) -> Result<()> {
    let denied = json!({"edits": {}, "result": {"permission_denials": [
        {"tool_name": "Bash", "tool_input": {"command": "make"}},
        {"tool_name": "Write", "tool_input": {"file_path": "docs/plan.md"}},
    ]}});
    world.claude(json!({"builder-1": denied}))?;
    world.run_to("VERIFIED")?;
    world.claude(json!({"builder-1": denied, "builder-2": denied}))?;
    world.run_to("FAILED_WORKER")?;
    Ok(())
}

fn fix_round_after_red_tier1(world: &mut World) -> Result<()> {
    let edits = json!({"src/app.txt": "hello BROKEN world \n", "src/new.txt": "new\n"});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    let run = world.run_to("VERIFIED")?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn fix_rounds_run_out(world: &mut World) -> Result<()> {
    let broken = |text: &str| json!({"edits": {"src/app.txt": format!("BROKEN {text}\n")}});
    world.claude(
        json!({"builder-1": broken("once"), "builder-2": broken("twice"),
        "builder-3": broken("three times")}),
    )?;
    world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    Ok(())
}

fn fix_round_without_a_change(world: &mut World) -> Result<()> {
    let broken = json!({"edits": {"src/app.txt": "BROKEN\n"}});
    world.claude(json!({"builder-1": broken, "builder-2": {"edits": {}}}))?;
    world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    Ok(())
}

fn red_base(world: &mut World) -> Result<()> {
    world.push_upstream("src/app.txt", "BROKEN on main\n")?;
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "still BROKEN\n"}}}))?;
    world.run_to("BLOCKED_BASELINE")?;
    world.push_upstream("install-fails", "yes\n")?;
    world.push_upstream("package-lock.json", "{\"lockfileVersion\": 4}\n")?;
    world.run_to("BLOCKED_BASELINE")?;
    Ok(())
}

fn allowed_red_base(world: &mut World) -> Result<()> {
    let secret = "ghp_Heron0123456789abcdefABCDEF012345";
    world.push_upstream("src/app.txt", &format!("BROKEN on main {secret}\n"))?;
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "still BROKEN\n"}}}))?;
    let allows = |command| Spec::with(&format!("allowed_failing_base_commands: [{command}]"));
    let run = world.run_spec_to(&allows("widget check"), "VERIFIED")?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    // The whole base is checked, so the command after the allowed one is seen too.
    world.push_upstream("src/app.txt", "BROKEN on main \n")?;
    world.run_spec_to(&allows("widget check"), "BLOCKED_BASELINE")?;
    world.push_upstream("src/app.txt", "hello\n")?;
    world.claude(json!({}))?;
    world.run_spec_to(&allows("widget check"), "VERIFIED")?;
    let unknown = world.write_spec(&allows("make all"))?;
    world.expect(1, &["run", &unknown])?;
    Ok(())
}

fn app(text: &str) -> serde_json::Value {
    json!({"edits": {"src/app.txt": text}})
}

/// The base runs the commands up to the last one that failed on the head, and only when that one
/// comes after all that ran there before.
fn base_checked_again(world: &mut World) -> Result<()> {
    world.config["verification"]["tier1_commands"] = json!([
        ["widget", "build"],
        ["widget", "check-built"],
        ["widget", "lint"]
    ]);
    world.config["budgets"]["max_fix_rounds"] = json!(4);
    world.claude(json!({
        "builder-1": app("BROKEN\n"),
        "builder-2": app("hello there \n"),
        "builder-3": app("BROKEN again\n"),
        "builder-4": app("BROKEN again \n"),
    }))?;
    world.run_to("VERIFIED")?;
    Ok(())
}

fn base_red_later(world: &mut World) -> Result<()> {
    world.push_upstream("src/app.txt", "hello \n")?;
    world.claude(json!({"builder-1": app("BROKEN\n"), "builder-2": app("hello there \n")}))?;
    let run = world.run_to("BLOCKED_BASELINE")?;
    // Killed after the red base was written down. Another builder would make the head green.
    world.rewind(&run, "TIER1_CHECKING")?;
    world.then(1, "resume", &run, "BLOCKED_BASELINE")?;
    // The command that is red on the base is not the one that is red on the head.
    world.push_upstream("src/app.txt", "BROKEN\n")?;
    world.claude(json!({"builder-1": app("hello there \n")}))?;
    world.run_to("BLOCKED_BASELINE")?;
    Ok(())
}

fn flaky_test(world: &mut World) -> Result<()> {
    world.config["verification"]["tier1_commands"] = json!([["npm", "test"], ["widget", "check"]]);
    world.push_upstream("tests/flaky.test.txt", "flaky\n")?;
    world.run_to("VERIFIED")?;
    world.push_upstream("tests/flaky.test.txt", "red\n")?;
    world.run_to("BLOCKED_BASELINE")?;
    Ok(())
}

fn format_commands(world: &mut World) -> Result<()> {
    world.config["verification"]["format_commands"] = json!([["widget", "format"]]);
    let edits = json!({"src/app.txt": "hello world  \n", "src/new.txt": "new\n"});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    // The hidden test passes only on the formatted text.
    world.add_hidden_set("greets", "hello world\n", &[])?;
    let run = world.run_spec_to(&Spec::with("holdouts: [greets]"), "VERIFIED")?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    // A fix round hears only of the red test and starts from the formatted commit.
    let edits = json!({"src/app.txt": "hello BROKEN world  \n"});
    world.claude(json!({"builder-1": {"edits": edits}, "builder-2": app("hello world  \n")}))?;
    world.run_to("VERIFIED")?;
    Ok(())
}

fn format_faults(world: &mut World) -> Result<()> {
    let package = "{\"name\": \"widgets\", \"scripts\": {\"test\": \"widget check\"}, \
                   \"version\": \"2.0.0\"}\n";
    let edits = json!({"src/app.txt": "hello world  \n", "src/new.txt": "new\n"});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    world.config["verification"]["format_commands"] = json!([
        ["widget", "format-also", "config/settings.yml"],
        ["widget", "format-also", "src/made.txt"],
        ["widget", "format-link", "src/new.txt"]
    ]);
    let run = world.run_to("VERIFIED")?;
    world.expect(0, &["status", &run.id])?;

    // What the formatter makes of a file must pass the Diff Gate too.
    let edits = json!({"src/app.txt": "hello world\n", "package.json": package});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    world.config["verification"]["format_commands"] =
        json!([["widget", "format-also", "package.json"]]);
    world.run_to("VERIFIED")?;

    world.claude(json!({"builder-1": app("hello world  \n")}))?;
    world.config["verification"]["format_commands"] = json!([["widget", "format-fails"]]);
    world.run_to("VERIFIED")?;

    // The formatter takes the whole change back, so the change of the builder stays.
    world.config["verification"]["format_commands"] = json!([["widget", "format"]]);
    world.config["verification"]["tier1_commands"] = json!([["widget", "check"]]);
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "hello  \n"}}}))?;
    world.run_to("VERIFIED")?;
    Ok(())
}

fn cache_and_environment(world: &mut World) -> Result<()> {
    world.config["setup"]["cache_dirs"] = json!([".tools"]);
    world.config["setup"]["env"] = json!({"TOOL_HOME": "{home}/.tools", "MODE": "tmp={tmp}/x"});
    world.run_to("VERIFIED")?;
    world.run_to("VERIFIED")?;
    // The report of a red command shows the environment that Tier 1 gives.
    world.config["verification"]["tier1_commands"] = json!([["widget", "env"]]);
    world.run_to("BLOCKED_BASELINE")?;
    Ok(())
}

fn tier1_cage(world: &mut World) -> Result<()> {
    let secret = world.write_file("home/secret.txt", "secret\n")?;
    let public = world.write_file("public.txt", "public\n")?;
    let probes = json!([["widget", "probe", secret], ["widget", "probe", public]]);
    world.config["verification"]["tier1_commands"] = probes;
    world.run_to("BLOCKED_BASELINE")?;
    for allow in [
        "localhost",
        "private_tmp_write",
        "bin_ps_no_sandbox",
        "tmpdir_unix_sockets",
    ] {
        world.config["verification"]["sandbox_allow"] = json!([allow]);
        world.run_to("BLOCKED_BASELINE")?;
    }
    Ok(())
}

fn tier1_hangs(world: &mut World) -> Result<()> {
    world.config["budgets"]["max_worker_timeout_s"] = json!(4);
    world.arm("lint")?;
    world.run_to("BLOCKED_BASELINE")?;
    world.disarm("lint")
}

fn secrets_stay_out(world: &mut World) -> Result<()> {
    let secret = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
    world.claude(json!({
        "builder-1": {"edits": {"src/app.txt": format!("BROKEN {secret}\n")}},
        "builder-2": {"edits": {}, "exit": 1, "stderr": format!("token={secret}\n"),
            "result": {"is_error": true, "result": format!("cannot use {secret}")}},
    }))?;
    let run = world.run_to("FAILED_WORKER")?;
    let mut leaks = Vec::new();
    for folder in ["raw.json", "stderr.txt", "result.json", "brief.md"] {
        for attempt in ["builder-1", "builder-2"] {
            let path = world.attempt(&run, attempt).join(folder);
            if std::fs::read_to_string(&path)?.contains(secret) {
                leaks.push(format!("{attempt}/{folder}"));
            }
        }
    }
    world
        .notes
        .insert("files_with_the_secret".into(), json!(leaks));
    Ok(())
}
