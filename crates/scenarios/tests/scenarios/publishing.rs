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
        name: "pending_push_with_a_private_path",
        play: private_path_in_a_pending_push,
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

#[derive(Clone, Copy)]
enum Head {
    OfTheRun,
    Another,
}

impl Head {
    fn of(self, run: &Run) -> &str {
        match self {
            Self::OfTheRun => run.head(),
            Self::Another => &run.base,
        }
    }
}

/// What people do to a pull request on GitHub, and the state that the run gets.
const PR_CHANGES: [(&str, Head, &str); 3] = [
    ("CLOSED", Head::OfTheRun, "ABORTED"),
    ("MERGED", Head::OfTheRun, "MERGED"),
    ("MERGED", Head::Another, "BLOCKED_PR_DRIFTED"),
];

fn code_of(state: &str) -> i32 {
    i32::from(state != "MERGED")
}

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
    world.full_text = true;
    // A token without a known form is masked because hStack knows it.
    let token = "opaque-Value-9f3c2a7d5b1e8064";
    world.forge(|forge| forge["token"] = json!(token))?;
    let denied =
        format!("remote: Permission denied for {token} beside ghp_Heron0123456789abcdef\n");
    world.plan(json!({"git push": {"exit": 1, "stderr": denied}}))?;
    world.then(1, "publish", &run, "VERIFIED")?;
    for verb in ["publish", "close"] {
        world.then(1, verb, &run, "VERIFIED")?;
    }
    world.then(1, "resume", &run, "VERIFIED")?;
    let refused = format!("HTTP 502 for {token} beside ghp_Heron0123456789abcdef\n");
    world.plan(json!({"gh pr create": {"exit": 1, "stderr": refused}}))?;
    world.then(1, "resume", &run, "VERIFIED")?;
    world.plan(json!({"gh pr create": {"stdout": "created\n"}}))?;
    world.then(1, "resume", &run, "VERIFIED")?;
    world.plan(json!({}))?;
    world.then(0, "resume", &run, "PR_OPENED")?;

    // `gh` cannot start, so hStack knows that nothing was written and forgets the action.
    let run = world.run_to("VERIFIED")?;
    world.write_program("broken-program", "#!/no/such/program\n")?;
    world.plan(json!({"git push": {"breaks": "gh"}}))?;
    world.then(1, "publish", &run, "VERIFIED")?;
    let gh = world.toolchain().join("gh");
    fs::rename(world.toolchain().join("gh.whole"), gh)?;
    world.plan(json!({}))?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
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
    let run = world.run_to("VERIFIED")?;
    killed(world, "publish", &run, "gh pr create", "after")?;
    for pending in ["pr_create", "push"] {
        let change = format!(", pending_action = '{pending}'");
        for (state, head, after) in PR_CHANGES {
            let copy = world.copy_run(&run, &change)?;
            show_pr(world, state, head.of(&run))?;
            world.then(code_of(after), "resume", &copy, after)?;
        }
        let copy = world.copy_run(&run, &change)?;
        show_pr(world, "OPEN", run.head())?;
        world.then(0, "resume", &copy, "PR_OPENED")?;
    }
    // GitHub answers with something that is no list of pull requests.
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

/// hStack looks at the draft again before a resume pushes. The refusal takes the pending action
/// back, so the owner can close the run or mend the draft.
fn private_path_in_a_pending_push(world: &mut World) -> Result<()> {
    world.full_text = true;
    let run = world.run_to("VERIFIED")?;
    killed(world, "publish", &run, "git push", "before")?;
    let path = world
        .home()
        .join("runs")
        .join(&run.id)
        .join("pr-draft.json");
    let draft = fs::read_to_string(&path)?;
    let mut private: Value = serde_json::from_str(&draft)?;
    private["title"] = json!("Move /Users/someone/private/spec.md");
    fs::write(&path, private.to_string())?;
    world.then(1, "resume", &run, "VERIFIED")?;
    let copy = world.copy_run(&run, "")?;
    world.then(0, "close", &copy, "ABORTED")?;
    fs::write(&path, &draft)?;
    world.then(0, "publish", &run, "PR_OPENED")?;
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
    world.expect(0, &["status", &run.id])?;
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

fn show_pr(world: &World, state: &str, head: &str) -> Result<()> {
    world.forge(|forge| {
        forge["prs"][0]["state"] = json!(state);
        forge["prs"][0]["head"] = json!(head);
    })
}

/// Try `verb` on a copy of the run for each thing that can happen to its pull request.
fn changed_on_github(world: &mut World, run: &Run, verb: &str) -> Result<()> {
    for (state, head, after) in PR_CHANGES {
        let copy = world.copy_run(run, "")?;
        show_pr(world, state, head.of(run))?;
        world.then(code_of(after), verb, &copy, after)?;
    }
    let copy = world.copy_run(run, "")?;
    show_pr(world, "OPEN", run.head())?;
    move_branch(world, run)?;
    world.then(1, verb, &copy, "BLOCKED_PR_DRIFTED")?;
    let branch = format!("refs/heads/{}", run.branch);
    world.git(&world.origin(), &["update-ref", &branch, run.head()])?;
    Ok(())
}

fn move_branch(world: &World, run: &Run) -> Result<()> {
    let branch = format!("refs/heads/{}", run.branch);
    world.git(&world.origin(), &["update-ref", &branch, &run.base])?;
    Ok(())
}

fn pending_merge_overtaken(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    killed(world, "merge", &run, "gh pr merge", "before")?;
    changed_on_github(world, &run, "resume")?;
    world.then(0, "resume", &run, "PR_OPENED")?;
    Ok(())
}

fn merge_checks(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let verdict =
        |verdict: &str| format!("UPDATE attempts SET verdict = '{verdict}' WHERE attempt_id = 2");
    world.change_ledger(&verdict("FAIL"))?;
    world.then(1, "merge", &run, "PR_OPENED")?;
    world.change_ledger(&verdict("PASS"))?;

    let check = |name: &str, bucket: &str| json!({"name": name, "bucket": bucket});
    for checks in [
        json!([check("test", "cancel"), check("test", "pass")]),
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
    // Skipped checks are enough, so this gets as far as the merge.
    world.forge(|forge| forge["checks"] = json!([check("docs", "skipping")]))?;
    world.plan(json!({"gh pr merge": {"exit": 1, "stderr": "HTTP 502\n"}}))?;
    world.then(1, "merge", &run, "PR_OPENED")?;
    world.plan(json!({}))?;
    world.then(0, "resume", &run, "PR_OPENED")?;
    // The next merge removes what a killed one left.
    killed(world, "merge", &run, "gh pr view", "before")?;
    let good = json!([check("test", "pass"), check("docs", "skipping")]);
    world.forge(|forge| forge["checks"] = good)?;
    world.then(0, "merge", &run, "MERGED")?;
    Ok(())
}

fn pr_drifted(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let copy = world.copy_run(&run, "")?;
    move_branch(world, &run)?;
    world.then(1, "merge", &run, "BLOCKED_PR_DRIFTED")?;
    world.then(1, "resume", &run, "BLOCKED_PR_DRIFTED")?;
    world.then(1, "resume", &copy, "BLOCKED_PR_DRIFTED")?;
    Ok(())
}

fn pr_closed_or_merged(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    changed_on_github(world, &run, "merge")?;
    changed_on_github(world, &run, "resume")
}
