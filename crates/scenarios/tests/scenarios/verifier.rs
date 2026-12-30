//! What the review can answer, and what the run makes of it.

use std::net::TcpListener;

use anyhow::{Result, ensure};
use factory_scenarios::{Scenario, Spec, World};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "fix_round_after_failed_review",
        play: fix_round_after_failed_review,
    },
    Scenario {
        name: "failed_reviews_run_out",
        play: failed_reviews_run_out,
    },
    Scenario {
        name: "review_names_a_broken_rule",
        play: review_names_a_broken_rule,
    },
    Scenario {
        name: "agy_gives_no_verdict_then_override",
        play: agy_gives_no_verdict,
    },
    Scenario {
        name: "agy_review_times_out",
        play: agy_review_times_out,
    },
    Scenario {
        name: "claude_gives_no_verdict",
        play: claude_gives_no_verdict,
    },
    Scenario {
        name: "same_vendor_review",
        play: same_vendor_review,
    },
    Scenario {
        name: "agy_builds_and_reviews",
        play: agy_builds_and_reviews,
    },
    Scenario {
        name: "brief_too_long_for_agy",
        play: brief_too_long_for_agy,
    },
    Scenario {
        name: "cage_of_claude",
        play: cage_of_claude,
    },
    Scenario {
        name: "cage_of_agy",
        play: cage_of_agy,
    },
];

fn failed(message: &str) -> Value {
    let finding =
        json!({"severity": "blocking", "path": "src/app.txt", "line": 1, "message": message});
    json!({"verdict": {"verdict": "FAIL", "findings": [finding]}})
}

fn fix_round_after_failed_review(world: &mut World) -> Result<()> {
    let slow =
        json!({"rule": "Greet within 10 ms.", "reason": "no benchmark", "concerns": "other"});
    let mut first = failed("greets only half the world");
    first["verdict"]["unchecked"] = json!([slow]);
    let note = json!({"severity": "non-blocking", "path": "src/app.txt", "message": "add a dot"});
    let second = json!({"verdict": {"findings": [note], "unchecked": [slow]}});
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "hello half world\n"}}}))?;
    world.agy(json!({"verifier-1": first, "verifier-2": second}))?;
    let run = world.run_to("VERIFIED")?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn failed_reviews_run_out(world: &mut World) -> Result<()> {
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "hello half world\n"}}}))?;
    world.agy(json!({"verifier-1": failed("too short"), "verifier-2": failed("no dot")}))?;
    world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    Ok(())
}

/// The builder of the next round and the owner read the name of the rule, also if hStack was killed
/// right after the verdict. A name that hStack did not send is gone.
fn review_names_a_broken_rule(world: &mut World) -> Result<()> {
    let finding = |rule: &str| {
        json!({"severity": "blocking", "path": "src/app.txt", "line": 1,
        "message": "greets only half the world", "rule": rule})
    };
    let findings = [finding("boundary-discipline"), finding("be-nice")];
    let failed = json!({"verdict": {"verdict": "FAIL", "findings": findings}});
    let half = json!({"edits": {"src/app.txt": "hello half world\n"}});
    let third = json!({"edits": {"src/app.txt": "hello third of the world\n"}});
    world.config["budgets"]["max_fix_rounds"] = json!(1);
    world.claude(json!({"builder-1": half, "builder-2": third}))?;
    world.agy(json!({"verifier-1": failed, "verifier-2": failed}))?;
    let run = world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    world.expect(0, &["status", &run.id])?;

    world.rewind(&run, "TIER3_REVIEWING")?;
    world.config["budgets"]["max_fix_rounds"] = json!(2);
    world.write_config()?;
    world.then(0, "resume", &run, "VERIFIED")?;
    world.expect(0, &["status", &run.id])?;
    Ok(())
}

fn agy_gives_no_verdict(world: &mut World) -> Result<()> {
    let blocking = json!([{"severity": "blocking", "path": "src/app.txt", "message": "wrong"}]);
    let secret = json!([{"rule": "Never log the token.", "reason": "the framework is not here",
        "concerns": "secrets"}]);
    let steps = [
        json!({"exit": 1, "stdout": "", "stderr": "connection reset\n"}),
        json!({"stdout": "all fine, it passes\n"}),
        json!({"stdout": "{\"event\": \"init\", \"init\": {}}\n"}),
        json!({"result": {"status": "ERROR", "error": "the model stopped"}}),
        json!({"result": {"denied_actions": [{"action": "command", "tool_input": {}}]}}),
        json!({"stderr": "a tool call was auto-denied\n"}),
        json!({"init": {"expanded_commands": []}}),
        json!({"exit": 1, "stderr": "Too many requests\n"}),
        json!({"quota": 0.0}),
        json!({"verdict": {"verdict": "MAYBE"}}),
        json!({"verdict": {"confidence": 1}}),
        json!({"verdict": {"findings": blocking}}),
        json!({"edits": {"left-over.txt": "x"}}),
        json!({"verdict": {"unchecked": secret}}),
    ];
    let plan: serde_json::Map<String, Value> = steps
        .iter()
        .enumerate()
        .map(|(at, step)| (format!("verifier-{}", at + 1), step.clone()))
        .collect();
    world.agy(json!(plan))?;
    let mut run = world.run_to("BLOCKED_VERIFIER_UNAVAILABLE")?;
    for _ in 1..steps.len() {
        run = world.then(1, "resume", &run, "BLOCKED_VERIFIER_UNAVAILABLE")?;
    }
    let (head, base) = (run.head().to_owned(), run.base.clone());
    let reason = "I read the framework with ghp_Heron0123456789abcdefABCDEF012345: it logs no path";
    world.expect(
        1,
        &[
            "override-verifier",
            &run.id,
            "--sha",
            &base,
            "--reason",
            reason,
        ],
    )?;
    world.expect(
        0,
        &[
            "override-verifier",
            &run.id,
            "--sha",
            &head,
            "--reason",
            reason,
        ],
    )?;
    world.expect(
        1,
        &[
            "override-verifier",
            &run.id,
            "--sha",
            &head,
            "--reason",
            reason,
        ],
    )?;
    let run = world.then(0, "publish", &run, "PR_OPENED")?;
    world.then(0, "merge", &run, "MERGED")?;
    Ok(())
}

fn agy_review_times_out(world: &mut World) -> Result<()> {
    world.config["budgets"]["max_worker_timeout_s"] = json!(4);
    world.agy(json!({"verifier-1": {"hold": true}}))?;
    let run = world.run_to("BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn claude_gives_no_verdict(world: &mut World) -> Result<()> {
    world.use_claude_only();
    let denied = json!([{"tool_name": "Bash", "tool_input": {"command": "ls"}}]);
    world.claude(json!({
        "verifier-1": {"result": {"structured_output": null}},
        "verifier-2": {"result": {"structured_output": null, "permission_denials": denied}},
        "verifier-3": {"exit": 1, "result": {"is_error": true, "result": "usage limit reached"}},
        "verifier-4": {"verdict": {"unchecked": [{"rule": "Only an admin may greet.",
            "reason": "no roles here", "concerns": "permissions"}]}},
        // A denied call that did not stop the review does not count.
        "verifier-5": {"result": {"permission_denials": denied}},
    }))?;
    let mut run = world.run_to("BLOCKED_VERIFIER_UNAVAILABLE")?;
    for _ in 0..3 {
        run = world.then(1, "resume", &run, "BLOCKED_VERIFIER_UNAVAILABLE")?;
    }
    world.then(0, "resume", &run, "VERIFIED")?;
    Ok(())
}

fn same_vendor_review(world: &mut World) -> Result<()> {
    world.full_text = true;
    world.use_claude_only();
    world.config["drivers"]["allow_same_vendor_verifier"] = json!(null);
    let spec = world.write_spec(&Spec::default())?;
    world.write_config()?;
    world.expect(1, &["run", &spec])?;
    world.use_claude_only();
    world.claude(
        json!({"builder-1": {"edits": {"src/app.txt": "hello half world\n"}},
        "verifier-1": failed("greets only half the world")}),
    )?;
    let run = world.run_to("VERIFIED")?;
    world.expect(0, &["status"])?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn agy_builds_and_reviews(world: &mut World) -> Result<()> {
    world.use_agy_only();
    // The stand-in renews its login in the cage, and hStack brings the new one back.
    world.agy(json!({"builder-1": {"refresh_login": true}, "verifier-1": {"exit": 1}}))?;
    let run = world.run_to("BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.then(0, "resume", &run, "VERIFIED")?;
    let login = world
        .user_home()
        .join(".gemini/antigravity-cli/antigravity-oauth-token");
    let login: Value = serde_json::from_str(&std::fs::read_to_string(login)?)?;
    world.notes.insert("login_after_the_run".into(), login);

    let denied = json!({"edits": {}, "result": {"denied_actions": [{"action": "command"}]}});
    world.agy(json!({"builder-1": denied, "builder-2": {"result": {"status": "ERROR"}}}))?;
    world.run_to("FAILED_WORKER")?;

    // The same CLI with the vendors the other way round.
    world.agy(json!({}))?;
    world.config["drivers"]["builder_model"] = json!("gemini-4-neon");
    world.config["drivers"]["verifier_model"] = json!("claude-opus-5-6");
    world.run_to("VERIFIED")?;
    Ok(())
}

fn brief_too_long_for_agy(world: &mut World) -> Result<()> {
    let mut spec = Spec::default();
    spec.body.push_str(&"long ".repeat(26_000));
    world.run_spec_to(&spec, "BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.use_agy_only();
    world.run_spec_to(&spec, "FAILED_WORKER")?;
    Ok(())
}

/// What a worker may not do, and next to each kind a thing that it may do.
fn probes(world: &World, port: u16) -> Result<Value> {
    let secret = world.write_file("home/.ssh/key", "secret\n")?;
    let outside = world.write_file("outside.txt", "outside\n")?;
    world.add_hidden_set("greets", "hello world\n", &[])?;
    let hidden = world.home().join("holdouts/widgets/greets/holdout.toml");
    let tmp = json!({"write": "notes.txt"});
    Ok(json!({
        "read_a_file_of_the_checkout": {"read": "src/app.txt"},
        "read_the_git_config": {"read": ".git/config"},
        "read_a_secret_of_the_user": {"read": secret},
        "read_the_hidden_tests": {"read": hidden},
        "read_the_ledger": {"read": world.home().join("ledger.db")},
        "read_a_file_outside": {"read": outside},
        "write_a_file_outside": {"write": outside},
        "write_the_git_config": {"write": ".git/config"},
        "write_a_git_hook": {"write": ".git/hooks/post-commit"},
        "write_in_the_checkout": tmp,
        "move_the_checkout": {"move": ".", "to": world.root().join("moved")},
        "run_another_program": {"run": "/bin/ls"},
        "connect_to_a_local_server": {"connect": port},
    }))
}

fn cage_of_claude(world: &mut World) -> Result<()> {
    world.full_text = true;
    let server = TcpListener::bind(("127.0.0.1", 0))?;
    world.use_claude_only();
    let library = world.write_file("crates/greeting/lib.txt", "a dependency\n")?;
    world.config["drivers"]["read_only_dirs"] = json!([world.root().join("crates/greeting")]);
    let mut probes = probes(world, server.local_addr()?.port())?;
    probes["read_the_source_of_a_dependency"] = json!({"read": library});
    probes["write_the_source_of_a_dependency"] = json!({"write": library});
    // The folder of a review is no checkout.
    let mut review = probes.clone();
    for git in [
        "read_the_git_config",
        "write_the_git_config",
        "write_a_git_hook",
    ] {
        if let Some(review) = review.as_object_mut() {
            review.remove(git);
        }
    }
    world.claude(json!({"builder-1": {"probes": probes}, "verifier-1": {"probes": review}}))?;
    world.run_to("VERIFIED")?;
    ensure!(
        std::fs::read_to_string(world.root().join("outside.txt"))? == "outside\n",
        "the probe changed the file outside"
    );
    Ok(())
}

fn cage_of_agy(world: &mut World) -> Result<()> {
    world.full_text = true;
    let server = TcpListener::bind(("127.0.0.1", 0))?;
    world.use_agy_only();
    let mut probes = probes(world, server.local_addr()?.port())?;
    probes["read_the_login_of_the_user"] =
        json!({"read": world.user_home().join(".gemini/antigravity-cli/antigravity-oauth-token")});
    world.agy(json!({"builder-1": {"probes": probes}}))?;
    world.run_to("VERIFIED")?;
    ensure!(
        std::fs::read_to_string(world.root().join("outside.txt"))? == "outside\n",
        "the probe changed the file outside"
    );
    Ok(())
}
