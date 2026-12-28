//! `publish` and `merge`: stopped at each pending action, refused, and overtaken by GitHub.

use std::fs;

use anyhow::{Result, ensure};
use factory_scenarios::{Run, Scenario, World};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "publish_killed_around_the_push",
        play: killed_around_the_push,
    },
    Scenario {
        name: "publish_killed_around_the_pr",
        play: killed_around_the_pr,
    },
    Scenario {
        name: "publish_calls_fail",
        play: publish_calls_fail,
    },
    Scenario {
        name: "answers_of_github_get_lost",
        play: answers_get_lost,
    },
    Scenario {
        name: "publish_finds_another_branch",
        play: finds_another_branch,
    },
    Scenario {
        name: "publish_finds_a_pr",
        play: finds_a_pr,
    },
    Scenario {
        name: "publish_refused",
        play: publish_refused,
    },
    Scenario {
        name: "merge_killed",
        play: merge_killed,
    },
    Scenario {
        name: "merge_call_fails",
        play: merge_call_fails,
    },
    Scenario {
        name: "merge_pending_while_the_pr_changes",
        play: pending_merge_overtaken,
    },
    Scenario {
        name: "merge_checks",
        play: merge_checks,
    },
    Scenario {
        name: "pr_drifted",
        play: pr_drifted,
    },
    Scenario {
        name: "pr_closed_or_merged_on_github",
        play: pr_closed_or_merged,
    },
];

fn opened(world: &mut World) -> Result<Run> {
    let run = world.run_to("VERIFIED")?;
    world.then(0, "publish", &run, "PR_OPENED")
}

/// Run `verb` with a plan that kills hStack in the middle of a call.
fn killed(world: &mut World, verb: &str, run: &Run, call: &str, when: &str) -> Result<()> {
    world.plan(json!({call: {"kill": when}}))?;
    let done = world.hstack(&[verb, &run.id, "--sha", run.head()])?;
    ensure!(done.exit == "signal 9", "{verb} ended with {}", done.exit);
    world.plan(json!({}))
}

fn pending(world: &mut World, run: &Run) -> Result<()> {
    world.expect(0, &["status", &run.id])?;
    Ok(())
}

fn killed_around_the_push(world: &mut World) -> Result<()> {
    for when in ["before", "after"] {
        let run = world.run_to("VERIFIED")?;
        killed(world, "publish", &run, "git push", when)?;
        pending(world, &run)?;
        world.then(0, "resume", &run, "PR_OPENED")?;
    }
    Ok(())
}

fn killed_around_the_pr(world: &mut World) -> Result<()> {
    for when in ["before", "after"] {
        let run = world.run_to("VERIFIED")?;
        killed(world, "publish", &run, "gh pr create", when)?;
        pending(world, &run)?;
        world.then(0, "resume", &run, "PR_OPENED")?;
    }
    Ok(())
}

fn publish_calls_fail(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    world.plan(json!({"git push": {"exit": 1, "stderr": "remote: Permission denied\n"}}))?;
    world.then(1, "publish", &run, "VERIFIED")?;
    for verb in ["publish", "close"] {
        world.then(1, verb, &run, "VERIFIED")?;
    }
    world.then(1, "resume", &run, "VERIFIED")?;
    world.plan(json!({"gh pr create": {"exit": 1, "stderr": "HTTP 502\n"}}))?;
    world.then(1, "resume", &run, "VERIFIED")?;
    world.plan(json!({"gh pr create": {"stdout": "created\n"}}))?;
    world.then(1, "resume", &run, "VERIFIED")?;
    world.plan(json!({}))?;
    world.then(0, "resume", &run, "PR_OPENED")?;

    // `gh` cannot start, so hStack knows that nothing was written and forgets the action.
    let run = world.run_to("VERIFIED")?;
    let broken = world.write_file("broken-program", "#!/no/such/program\n")?;
    executable(&broken)?;
    world.plan(json!({"git push": {"breaks": "gh"}}))?;
    world.then(1, "publish", &run, "VERIFIED")?;
    let gh = world.toolchain().join("gh");
    fs::rename(world.toolchain().join("gh.whole"), gh)?;
    world.plan(json!({}))?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

#[cfg(unix)]
fn executable(path: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::set_permissions(
        path,
        fs::Permissions::from_mode(0o755),
    )?)
}

/// GitHub did what it was asked, and hStack hears only of an error.
fn answers_get_lost(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    for (call, verb, state, after) in [
        ("git push", "publish", "VERIFIED", None),
        ("gh pr create", "resume", "VERIFIED", Some("PR_OPENED")),
        ("gh pr merge", "merge", "PR_OPENED", Some("MERGED")),
    ] {
        world.plan(json!({call: {"lost": true}}))?;
        world.then(1, verb, &run, state)?;
        world.plan(json!({}))?;
        if let Some(after) = after {
            world.then(0, "resume", &run, after)?;
        }
    }
    Ok(())
}

fn finds_another_branch(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    let branch = format!("refs/heads/{}", run.branch);
    killed(world, "publish", &run, "git push", "before")?;
    world.git(&world.origin(), &["update-ref", &branch, &run.base])?;
    world.then(1, "resume", &run, "VERIFIED")?;
    world.git(&world.origin(), &["update-ref", "-d", &branch])?;

    killed(world, "publish", &run, "gh pr create", "before")?;
    world.git(&world.origin(), &["update-ref", "-d", &branch])?;
    world.then(1, "resume", &run, "VERIFIED")?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn finds_a_pr(world: &mut World) -> Result<()> {
    for (number, state, after) in [(7, "OPEN", "PR_OPENED"), (8, "CLOSED", "ABORTED")] {
        let run = world.run_to("VERIFIED")?;
        killed(world, "publish", &run, "git push", "after")?;
        let pr = json!({"number": number, "state": state, "branch": run.branch,
            "head": run.head(), "url": format!("https://github.com/acme/widgets/pull/{number}")});
        world.forge(|forge| forge["prs"] = json!([pr]))?;
        world.then(i32::from(after == "ABORTED"), "resume", &run, after)?;
    }
    // GitHub answers with something that is no list of pull requests.
    let run = world.run_to("VERIFIED")?;
    killed(world, "publish", &run, "gh pr create", "after")?;
    let pr = json!({"number": 9, "url": "https://github.com/acme/other/pull/9", "state": "OPEN",
        "headRefOid": run.head()});
    for answer in [
        "<html>".to_owned(),
        "{}".to_owned(),
        json!([pr]).to_string(),
    ] {
        world.plan(json!({"gh pr list": {"stdout": answer}}))?;
        world.then(1, "resume", &run, "VERIFIED")?;
    }
    Ok(())
}

fn publish_refused(world: &mut World) -> Result<()> {
    world.agy(json!({"verifier-1": {"exit": 1}}))?;
    let blocked = world.run_to("BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.then(1, "publish", &blocked, "BLOCKED_VERIFIER_UNAVAILABLE")?;
    world.agy(json!({}))?;
    let run = world.run_to("VERIFIED")?;
    world.then(1, "merge", &run, "VERIFIED")?;
    world.expect(1, &["publish", &run.id, "--sha", &run.base])?;

    let path = world
        .home()
        .join("runs")
        .join(&run.id)
        .join("pr-draft.json");
    let draft = fs::read_to_string(&path)?;
    let change = |edit: fn(&mut Value)| -> Result<String> {
        let mut changed: Value = serde_json::from_str(&draft)?;
        edit(&mut changed);
        Ok(changed.to_string())
    };
    for text in [
        change(|draft| draft["body"] = json!("See /Users/somebody/notes.txt for more."))?,
        change(|draft| draft["title"] = json!("Fix ~/secret/plan.txt"))?,
        change(|draft| draft["title"] = json!(" "))?,
        "{\"title\": \"no body\"}".to_owned(),
        "not JSON".to_owned(),
    ] {
        fs::write(&path, text)?;
        world.then(1, "publish", &run, "VERIFIED")?;
    }
    fs::remove_file(&path)?;
    world.then(1, "publish", &run, "VERIFIED")?;
    fs::write(&path, &draft)?;

    let branch = format!("refs/heads/{}", run.branch);
    world.git(&world.mirror(), &["update-ref", &branch, &run.base])?;
    world.then(1, "publish", &run, "VERIFIED")?;
    world.git(&world.mirror(), &["update-ref", &branch, run.head()])?;
    world.plan(json!({"gh auth token": {"exit": 1, "stderr": "no oauth token for octo\n"}}))?;
    world.then(1, "publish", &run, "VERIFIED")?;
    world.plan(json!({}))?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn merge_killed(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    killed(world, "merge", &run, "gh pr merge", "before")?;
    pending(world, &run)?;
    let run = world.then(0, "resume", &run, "PR_OPENED")?;
    killed(world, "merge", &run, "gh pr merge", "after")?;
    world.then(0, "resume", &run, "MERGED")?;
    Ok(())
}

fn merge_call_fails(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    world.expect(1, &["merge", &run.id, "--sha", &run.base])?;
    world.then(1, "close", &run, "PR_OPENED")?;
    world.plan(json!({"gh pr merge": {"exit": 1, "stderr": "HTTP 502\n"}}))?;
    world.then(1, "merge", &run, "PR_OPENED")?;
    world.then(1, "merge", &run, "PR_OPENED")?;
    world.plan(json!({}))?;
    world.then(0, "resume", &run, "PR_OPENED")?;
    world.then(0, "merge", &run, "MERGED")?;
    world.then(0, "resume", &run, "MERGED")?;
    world.then(1, "close", &run, "MERGED")?;
    Ok(())
}

fn move_pr(world: &World, change: impl Fn(&mut Value)) -> Result<()> {
    world.forge(|forge| {
        for pr in forge["prs"].as_array_mut().into_iter().flatten() {
            if pr["state"] == "OPEN" {
                change(pr);
            }
        }
    })
}

fn close_pr(world: &World) -> Result<()> {
    move_pr(world, |pr| pr["state"] = json!("CLOSED"))
}

fn move_branch(world: &World, run: &Run) -> Result<()> {
    let branch = format!("refs/heads/{}", run.branch);
    world.git(&world.origin(), &["update-ref", &branch, &run.base])?;
    Ok(())
}

fn pending_merge_overtaken(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    killed(world, "merge", &run, "gh pr merge", "before")?;
    close_pr(world)?;
    world.then(1, "resume", &run, "ABORTED")?;
    let run = opened(world)?;
    killed(world, "merge", &run, "gh pr merge", "before")?;
    move_branch(world, &run)?;
    world.then(1, "resume", &run, "BLOCKED_PR_DRIFTED")?;
    Ok(())
}

fn merge_checks(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let check = |name: &str, bucket: &str| json!({"name": name, "bucket": bucket});
    for checks in [
        json!([check("lint", "pass"), check("test", "fail")]),
        json!([check("test", "pending")]),
        json!([
            check("test", "cancel"),
            check("lint", "fail"),
            check("build", "pending")
        ]),
        json!([]),
        json!([check("test", "unheard-of")]),
        json!([{"name": "test"}]),
        json!({"message": "Not Found"}),
    ] {
        world.forge(|forge| forge["checks"] = checks)?;
        world.then(1, "merge", &run, "PR_OPENED")?;
    }
    for answer in [
        json!({"exit": 1, "stderr": "no checks reported\n"}),
        json!({"stdout": "ci\n"}),
    ] {
        world.plan(json!({"gh pr checks": answer}))?;
        world.then(1, "merge", &run, "PR_OPENED")?;
    }
    world.plan(json!({}))?;
    let good = json!([check("test", "pass"), check("docs", "skipping")]);
    world.forge(|forge| forge["checks"] = good)?;
    world.then(0, "merge", &run, "MERGED")?;
    Ok(())
}

fn pr_drifted(world: &mut World) -> Result<()> {
    for verb in ["merge", "resume"] {
        let run = opened(world)?;
        move_branch(world, &run)?;
        world.then(1, verb, &run, "BLOCKED_PR_DRIFTED")?;
        world.then(1, "resume", &run, "BLOCKED_PR_DRIFTED")?;
    }
    Ok(())
}

fn pr_closed_or_merged(world: &mut World) -> Result<()> {
    for verb in ["merge", "resume"] {
        let run = opened(world)?;
        close_pr(world)?;
        world.then(1, verb, &run, "ABORTED")?;
        let run = opened(world)?;
        move_pr(world, |pr| pr["state"] = json!("MERGED"))?;
        world.then(0, verb, &run, "MERGED")?;
    }
    Ok(())
}
