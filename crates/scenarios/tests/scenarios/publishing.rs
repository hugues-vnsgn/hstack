//! `publish` and `merge`: stopped at each pending action, refused, and overtaken by GitHub.

use std::fs;

use anyhow::{Context, Result, ensure};
use factory_scenarios::{Done, Run, Scenario, World};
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
    Scenario {
        name: "base_changed_while_open",
        play: base_changed_while_open,
    },
    Scenario {
        name: "merged_into_another_base",
        play: merged_into_another_base,
    },
    Scenario {
        name: "closed_with_another_base",
        play: closed_with_another_base,
    },
    Scenario {
        name: "head_commit_drift_comes_before_base",
        play: head_commit_drift_comes_before_base,
    },
    Scenario {
        name: "only_fork_request_after_lost_create",
        play: only_fork_request_after_lost_create,
    },
    Scenario {
        name: "fork_and_own_request_pick_own",
        play: fork_and_own_request_pick_own,
    },
    Scenario {
        name: "several_own_requests_refused",
        play: several_own_requests_refused,
    },
    Scenario {
        name: "recorded_fork_request_refused",
        play: recorded_fork_request_refused,
    },
    Scenario {
        name: "merge_reads_the_view_again_after_merge",
        play: merge_reads_the_view_again_after_merge,
    },
    Scenario {
        name: "merge_queue_then_resume",
        play: merge_queue_then_resume,
    },
    Scenario {
        name: "merge_base_changed_during_merge",
        play: merge_base_changed_during_merge,
    },
    Scenario {
        name: "merge_read_after_merge_fails_then_resume",
        play: merge_read_after_merge_fails_then_resume,
    },
    Scenario {
        name: "origin_moved_to_another_repository",
        play: origin_moved_to_another_repository,
    },
    Scenario {
        name: "renamed_repository_with_updated_origin",
        play: renamed_repository_with_updated_origin,
    },
    Scenario {
        name: "repository_case_does_not_count",
        play: repository_case_does_not_count,
    },
    Scenario {
        name: "invalid_pull_request_answer_fields_refused",
        play: invalid_pull_request_answer_fields_refused,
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
        "headRefOid": run.head(), "baseRefName": "main", "isCrossRepository": false});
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
    let verdict = |verdict: &str| {
        format!("UPDATE attempts SET verdict = '{verdict}' WHERE role = 'verifier'")
    };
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

const PR_URL: &str = "https://github.com/acme/widgets/pull/42";
const REPO: &str = "acme/widgets";
const HEAD_FIELDS: [&str; 6] = [
    "number",
    "url",
    "state",
    "headRefOid",
    "baseRefName",
    "isCrossRepository",
];

fn verb_args(verb: &str, run: &Run) -> Vec<String> {
    match verb {
        "publish" | "merge" => vec![
            verb.into(),
            run.id.clone(),
            "--sha".into(),
            run.head().into(),
        ],
        "close" => vec![
            verb.into(),
            run.id.clone(),
            "--reason".into(),
            "not needed".into(),
        ],
        _ => vec![verb.into(), run.id.clone()],
    }
}

fn expect_verb(world: &mut World, code: i32, verb: &str, run: &Run) -> Result<Done> {
    let args = verb_args(verb, run);
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    world.expect(code, &words)
}

fn all_calls(world: &World) -> Result<Vec<Value>> {
    let text = fs::read_to_string(world.root().join("forge/calls.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| Ok(serde_json::from_str(line)?))
        .collect()
}

fn call_mark(world: &World) -> Result<usize> {
    Ok(all_calls(world)?.len())
}

fn gh_args(entry: &Value) -> Option<Vec<String>> {
    if entry["program"] != "gh" {
        return None;
    }
    Some(
        entry["args"]
            .as_array()?
            .iter()
            .map(|arg| arg.as_str().unwrap_or_default().to_owned())
            .collect(),
    )
}

fn pr_calls(world: &World, mark: usize, verb: &str) -> Result<Vec<Vec<String>>> {
    Ok(all_calls(world)?
        .into_iter()
        .skip(mark)
        .filter_map(|entry| gh_args(&entry))
        .filter(|args| {
            args.first().map(String::as_str) == Some("pr")
                && args.get(1).map(String::as_str) == Some(verb)
        })
        .collect())
}

fn views_after_merge(world: &World, mark: usize) -> Result<Vec<Vec<String>>> {
    let calls = all_calls(world)?.into_iter().skip(mark).collect::<Vec<_>>();
    let merge = calls
        .iter()
        .position(|entry| {
            gh_args(entry).is_some_and(|args| {
                args.first().map(String::as_str) == Some("pr")
                    && args.get(1).map(String::as_str) == Some("merge")
            })
        })
        .context("no gh pr merge call")?;
    Ok(calls
        .iter()
        .skip(merge + 1)
        .filter_map(gh_args)
        .filter(|args| {
            args.first().map(String::as_str) == Some("pr")
                && args.get(1).map(String::as_str) == Some("view")
        })
        .collect())
}

fn require_json_fields(args: &[String]) -> Result<()> {
    let json = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--json="))
        .with_context(|| format!("gh pr call has no --json: {args:?}"))?;
    let fields = json.split(',').collect::<Vec<_>>();
    for needed in HEAD_FIELDS {
        ensure!(
            fields.contains(&needed),
            "gh pr call {args:?} does not ask for {needed}"
        );
    }
    Ok(())
}

fn require_view(world: &World, mark: usize, address: &str) -> Result<Vec<Vec<String>>> {
    let views = pr_calls(world, mark, "view")?;
    ensure!(!views.is_empty(), "no gh pr view call was made");
    for args in &views {
        ensure!(
            args.get(2).map(String::as_str) == Some(address),
            "gh pr view took {:?}, expected the recorded address {address}",
            args.get(2)
        );
        ensure!(
            !args.iter().any(|arg| arg.starts_with("--repo=")),
            "gh pr view must not pass --repo: {args:?}"
        );
        require_json_fields(args)?;
    }
    Ok(views)
}

fn require_list(world: &World, mark: usize, branch: &str) -> Result<Vec<Vec<String>>> {
    let lists = pr_calls(world, mark, "list")?;
    ensure!(!lists.is_empty(), "no gh pr list call was made");
    for args in &lists {
        ensure!(
            args.contains(&format!("--repo={REPO}")),
            "gh pr list has no repo {REPO}: {args:?}"
        );
        ensure!(
            args.contains(&format!("--head={branch}")),
            "gh pr list does not list branch {branch}: {args:?}"
        );
        ensure!(
            args.contains(&"--state=all".to_owned()),
            "gh pr list does not ask for all states: {args:?}"
        );
        require_json_fields(args)?;
    }
    Ok(lists)
}

fn require_no_call(world: &World, mark: usize, verb: &str, label: &str) -> Result<()> {
    let found = pr_calls(world, mark, verb)?;
    ensure!(
        found.is_empty(),
        "{label}: gh pr {verb} must not be called, but was: {found:?}"
    );
    Ok(())
}

fn same_args(left: &[String], right: &[String]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(one, other)| {
            match (one.strip_prefix("--repo="), other.strip_prefix("--repo=")) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                _ => one == other,
            }
        })
}

fn require_merge_call(world: &World, mark: usize, head: &str, repo: &str) -> Result<()> {
    let merges = pr_calls(world, mark, "merge")?;
    let expected = vec![
        "pr".to_owned(),
        "merge".to_owned(),
        "42".to_owned(),
        format!("--repo={repo}"),
        "--squash".to_owned(),
        format!("--match-head-commit={head}"),
    ];
    ensure!(
        merges.len() == 1 && same_args(&merges[0], &expected),
        "gh pr merge changed from {expected:?}: {merges:?}"
    );
    Ok(())
}

fn require_checks_call(world: &World, mark: usize, repo: &str) -> Result<()> {
    let checks = pr_calls(world, mark, "checks")?;
    let expected = vec![
        "pr".to_owned(),
        "checks".to_owned(),
        "42".to_owned(),
        format!("--repo={repo}"),
        "--json=name,bucket".to_owned(),
    ];
    ensure!(
        checks.len() == 1 && same_args(&checks[0], &expected),
        "gh pr checks changed from {expected:?}: {checks:?}"
    );
    Ok(())
}

fn run_row(world: &World, run: &Run) -> Result<Value> {
    let query = format!("SELECT * FROM runs WHERE run_id = '{}'", run.id);
    let rows = world.query(&world.ledger(), &query)?;
    rows.get(0)
        .cloned()
        .with_context(|| format!("no run row for {}", run.id))
}

fn pending_action(world: &World, run: &Run) -> Result<Option<String>> {
    Ok(run_row(world, run)?["pending_action"]
        .as_str()
        .map(str::to_owned))
}

fn block_reason(world: &World, run: &Run) -> Result<String> {
    Ok(run_row(world, run)?["block_reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

fn event_count(world: &World, run: &Run) -> Result<u64> {
    let query = format!(
        "SELECT COUNT(*) AS n FROM events WHERE run_id = '{}'",
        run.id
    );
    Ok(world.query(&world.ledger(), &query)?[0]["n"]
        .as_u64()
        .unwrap_or(0))
}

fn set_pr(world: &World, change: impl FnOnce(&mut Value)) -> Result<()> {
    world.forge(|forge| {
        if let Some(pr) = forge["prs"].get_mut(0) {
            change(pr);
        }
    })
}

fn add_pr(
    world: &World,
    number: u64,
    branch: &str,
    head: &str,
    base: &str,
    cross_repository: bool,
) -> Result<()> {
    let url = format!("https://github.com/{REPO}/pull/{number}");
    world.forge(|forge| {
        if let Some(prs) = forge["prs"].as_array_mut() {
            prs.push(json!({
                "number": number, "url": url, "state": "OPEN",
                "branch": branch, "base": base, "head": head,
                "isCrossRepository": cross_repository
            }));
        }
    })?;
    Ok(())
}

fn state_pr(world: &World) -> Result<Value> {
    let state: Value = serde_json::from_slice(&fs::read(world.root().join("forge/state.json"))?)?;
    Ok(state)
}

fn assert_base_refusal(said: &str, label: &str) -> Result<()> {
    let text = said.trim();
    ensure!(!text.is_empty(), "{label}: no refusal text");
    let lower = text.to_ascii_lowercase();
    ensure!(
        lower.contains("main") && lower.contains("release"),
        "{label}: refusal does not name both branches main and release: {text}"
    );
    ensure!(
        lower.contains("base"),
        "{label}: refusal does not mention the base branch: {text}"
    );
    ensure!(
        lower.contains("close") && (lower.contains("back") || lower.contains("restore")),
        "{label}: refusal does not say to set the base back or close the pull request: {text}"
    );
    Ok(())
}

fn assert_origin_refusal(said: &str, first: &str, second: &str, label: &str) -> Result<()> {
    let text = said.trim();
    ensure!(!text.is_empty(), "{label}: no refusal text");
    let lower = text.to_ascii_lowercase();
    for repo in [first, second] {
        ensure!(
            lower.contains(&repo.to_ascii_lowercase()),
            "{label}: refusal does not name repository {repo}: {text}"
        );
    }
    ensure!(
        lower.contains("origin"),
        "{label}: refusal does not mention origin: {text}"
    );
    ensure!(
        lower.contains("back") || lower.contains("restore") || lower.contains("set"),
        "{label}: refusal does not say to set origin back: {text}"
    );
    Ok(())
}

fn assert_queue_refusal(said: &str, run: &Run, label: &str) -> Result<()> {
    let text = said.trim();
    ensure!(!text.is_empty(), "{label}: no refusal text");
    let lower = text.to_ascii_lowercase();
    ensure!(
        lower.contains("not merged"),
        "{label}: refusal does not say GitHub has not merged it: {text}"
    );
    ensure!(
        text.contains(&run.id) && lower.contains("resume"),
        "{label}: refusal does not name the resume command for {}: {text}",
        run.id
    );
    Ok(())
}

fn mentions_branches(said: &str, label: &str) -> Result<()> {
    let lower = said.to_ascii_lowercase();
    ensure!(
        lower.contains("main") && lower.contains("release"),
        "{label}: text does not name both base branches main and release: {said}"
    );
    Ok(())
}

fn base_changed_while_open(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    set_pr(world, |pr| pr["base"] = json!("release"))?;

    let mark = call_mark(world)?;
    let merge = expect_verb(world, 1, "merge", &run)?;
    ensure!(
        world.run(&run.id)?.state == "PR_OPENED",
        "merge on another base left the run {}",
        world.run(&run.id)?.state
    );
    ensure!(
        pending_action(world, &run)?.is_none(),
        "merge on another base left a pending action"
    );
    assert_base_refusal(&merge.stderr, "merge")?;
    require_view(world, mark, PR_URL)?;
    require_no_call(world, mark, "checks", "merge on another base")?;
    require_no_call(world, mark, "merge", "merge on another base")?;

    let mark = call_mark(world)?;
    let resume = expect_verb(world, 1, "resume", &run)?;
    ensure!(
        world.run(&run.id)?.state == "PR_OPENED",
        "resume on another base left the run {}",
        world.run(&run.id)?.state
    );
    ensure!(
        resume.stderr.trim() == merge.stderr.trim(),
        "merge and resume use different words:\nmerge:  {:?}\nresume: {:?}",
        merge.stderr,
        resume.stderr
    );
    assert_base_refusal(&resume.stderr, "resume")?;
    require_view(world, mark, PR_URL)?;
    require_no_call(world, mark, "checks", "resume on another base")?;
    require_no_call(world, mark, "merge", "resume on another base")?;

    set_pr(world, |pr| pr["base"] = json!("main"))?;
    let mark = call_mark(world)?;
    let merged = expect_verb(world, 0, "merge", &run)?;
    ensure!(merged.stderr.is_empty(), "merge failed: {}", merged.stderr);
    ensure!(
        world.run(&run.id)?.state == "MERGED",
        "merge after setting the base back left the run {}",
        world.run(&run.id)?.state
    );
    require_view(world, mark, PR_URL)?;
    require_merge_call(world, mark, run.head(), REPO)?;
    Ok(())
}

fn merged_into_another_base(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    for verb in ["merge", "resume"] {
        let copy = world.copy_run(&run, "")?;
        set_pr(world, |pr| {
            pr["state"] = json!("MERGED");
            pr["base"] = json!("release");
            pr["head"] = json!(copy.head());
        })?;
        let mark = call_mark(world)?;
        let done = expect_verb(world, 1, verb, &copy)?;
        let after = world.run(&copy.id)?;
        ensure!(
            after.state == "BLOCKED_PR_DRIFTED",
            "{verb} on a pull request merged into another base left {}",
            after.state
        );
        mentions_branches(&block_reason(world, &copy)?, verb)?;
        if verb == "merge" {
            ensure!(!done.stderr.is_empty(), "merge: refusal gave no message");
            mentions_branches(&done.stderr, "merge refusal")?;
        } else {
            let blocker = done
                .stdout
                .lines()
                .find_map(|line| line.strip_prefix("blocker"))
                .with_context(|| {
                    format!("resume did not print a blocker line:\n{}", done.stdout)
                })?;
            mentions_branches(blocker, "resume printed blocker")?;
        }
        require_view(world, mark, PR_URL)?;
        require_no_call(world, mark, "merge", verb)?;
        set_pr(world, |pr| {
            pr["state"] = json!("OPEN");
            pr["base"] = json!("main");
            pr["head"] = json!(run.head());
        })?;
    }
    Ok(())
}

fn closed_with_another_base(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    for verb in ["merge", "resume"] {
        let copy = world.copy_run(&run, "")?;
        set_pr(world, |pr| {
            pr["state"] = json!("CLOSED");
            pr["base"] = json!("release");
            pr["head"] = json!(copy.head());
        })?;
        let mark = call_mark(world)?;
        expect_verb(world, 1, verb, &copy)?;
        let after = world.run(&copy.id)?;
        ensure!(
            after.state == "ABORTED",
            "{verb} on a closed pull request with another base left {}",
            after.state
        );
        let reason = block_reason(world, &copy)?;
        ensure!(
            reason.to_ascii_lowercase().contains("closed"),
            "{verb}: closed pull request has block reason {reason:?}"
        );
        require_view(world, mark, PR_URL)?;
        require_no_call(world, mark, "merge", verb)?;
        set_pr(world, |pr| {
            pr["state"] = json!("OPEN");
            pr["base"] = json!("main");
            pr["head"] = json!(run.head());
        })?;
    }
    Ok(())
}

fn head_commit_drift_comes_before_base(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    for verb in ["merge", "resume"] {
        let copy = world.copy_run(&run, "")?;
        set_pr(world, |pr| {
            pr["state"] = json!("CLOSED");
            pr["base"] = json!("release");
            pr["head"] = json!(copy.base);
        })?;
        let mark = call_mark(world)?;
        expect_verb(world, 1, verb, &copy)?;
        let after = world.run(&copy.id)?;
        ensure!(
            after.state == "BLOCKED_PR_DRIFTED",
            "{verb} with another head and another base left {}",
            after.state
        );
        let reason = block_reason(world, &copy)?;
        let lower = reason.to_ascii_lowercase();
        ensure!(
            lower.contains("head") && lower.contains(&copy.head().to_ascii_lowercase()),
            "{verb}: head drift was not checked first, block reason is {reason:?}"
        );
        require_view(world, mark, PR_URL)?;
        require_no_call(world, mark, "merge", verb)?;
        set_pr(world, |pr| {
            pr["state"] = json!("OPEN");
            pr["base"] = json!("main");
            pr["head"] = json!(run.head());
        })?;
    }
    Ok(())
}

fn only_fork_request_after_lost_create(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    killed(world, "publish", &run, "gh pr create", "before")?;
    let row = run_row(world, &run)?;
    ensure!(
        row["pending_action"] == "pr_create",
        "after a killed pr create the pending action is {:?}",
        row["pending_action"]
    );
    add_pr(world, 77, &run.branch, run.head(), "main", true)?;
    let fork_url = format!("https://github.com/{REPO}/pull/77");
    let mark = call_mark(world)?;
    let done = expect_verb(world, 0, "resume", &run)?;
    ensure!(done.stderr.is_empty(), "resume failed: {}", done.stderr);
    let row = run_row(world, &run)?;
    ensure!(
        row["state"] == "PR_OPENED",
        "resume with only a fork request left the run {}",
        row["state"]
    );
    let url = row["pr_url"].as_str().unwrap_or_default().to_owned();
    ensure!(
        url != fork_url,
        "resume adopted the fork's pull request {fork_url}"
    );
    let forge = state_pr(world)?;
    let own = forge["prs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|pr| pr["isCrossRepository"] == false)
        .context("resume did not create the repository's own pull request")?;
    ensure!(
        url == own["url"].as_str().unwrap_or_default(),
        "run records {url}, not the own pull request {}",
        own["url"]
    );
    let creates = pr_calls(world, mark, "create")?;
    ensure!(
        creates.len() == 1,
        "resume did not create its own pull request after ignoring the fork: {creates:?}"
    );
    require_list(world, mark, &run.branch)?;
    require_no_call(world, mark, "merge", "publish after a lost create")?;
    Ok(())
}

fn fork_and_own_request_pick_own(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    world.plan(json!({"gh pr create": {"lost": true}}))?;
    let failed = expect_verb(world, 1, "publish", &run)?;
    ensure!(
        !failed.stderr.is_empty(),
        "publish with a lost create answer gave no error"
    );
    world.plan(json!({}))?;
    let row = run_row(world, &run)?;
    ensure!(
        row["state"] == "VERIFIED" && row["pending_action"] == "pr_create",
        "after a lost pr create the run is {} with {:?}",
        row["state"],
        row["pending_action"]
    );
    let own_url = format!("https://github.com/{REPO}/pull/42");
    // As many as `gh pr list` shows by default, and all of them newer than the own one.
    for number in 77..107 {
        add_pr(world, number, &run.branch, run.head(), "main", true)?;
    }
    let mark = call_mark(world)?;
    let done = expect_verb(world, 0, "resume", &run)?;
    ensure!(done.stderr.is_empty(), "resume failed: {}", done.stderr);
    let row = run_row(world, &run)?;
    ensure!(
        row["state"] == "PR_OPENED",
        "resume with fork requests and the own one left the run {}",
        row["state"]
    );
    let url = row["pr_url"].as_str().unwrap_or_default().to_owned();
    ensure!(
        url == own_url,
        "resume took {url}, expected own request {own_url}"
    );
    require_list(world, mark, &run.branch)?;
    require_no_call(world, mark, "create", "resume after finding own request")?;
    require_no_call(world, mark, "merge", "resume after finding own request")?;
    Ok(())
}

fn several_own_requests_refused(world: &mut World) -> Result<()> {
    let run = world.run_to("VERIFIED")?;
    killed(world, "publish", &run, "gh pr create", "before")?;
    add_pr(world, 77, &run.branch, run.head(), "main", false)?;
    add_pr(world, 78, &run.branch, run.head(), "main", false)?;
    let mark = call_mark(world)?;
    let done = expect_verb(world, 1, "resume", &run)?;
    let row = run_row(world, &run)?;
    ensure!(
        row["state"] == "VERIFIED",
        "resume with two own requests left the run {}",
        row["state"]
    );
    ensure!(
        row["pending_action"] == "pr_create",
        "resume with two own requests changed pending action to {:?}",
        row["pending_action"]
    );
    ensure!(
        !done.stderr.is_empty(),
        "resume with two own requests gave no refusal message"
    );
    require_list(world, mark, &run.branch)?;
    require_no_call(world, mark, "create", "resume with two own requests")?;
    require_no_call(world, mark, "merge", "resume with two own requests")?;
    Ok(())
}

fn recorded_fork_request_refused(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    set_pr(world, |pr| pr["isCrossRepository"] = json!(true))?;
    for verb in ["merge", "resume"] {
        let mark = call_mark(world)?;
        let done = expect_verb(world, 1, verb, &run)?;
        ensure!(!done.stderr.is_empty(), "{verb}: refusal gave no message");
        let after = world.run(&run.id)?;
        ensure!(
            after.state == "PR_OPENED",
            "{verb} on a recorded fork request left {}",
            after.state
        );
        ensure!(
            pending_action(world, &run)?.is_none(),
            "{verb} on a recorded fork request left a pending action"
        );
        require_view(world, mark, PR_URL)?;
        require_no_call(world, mark, "merge", verb)?;
    }
    Ok(())
}

fn merge_reads_the_view_again_after_merge(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let mark = call_mark(world)?;
    let done = expect_verb(world, 0, "merge", &run)?;
    ensure!(done.stderr.is_empty(), "merge failed: {}", done.stderr);
    ensure!(
        world.run(&run.id)?.state == "MERGED",
        "merge left the run {}",
        world.run(&run.id)?.state
    );
    let after_merge = views_after_merge(world, mark)?;
    ensure!(
        after_merge.len() == 1,
        "after gh pr merge succeeded and the view was MERGED, hStack read the view {} times, expected 1",
        after_merge.len()
    );
    require_checks_call(world, mark, REPO)?;
    require_merge_call(world, mark, run.head(), REPO)?;
    require_view(world, mark, PR_URL)?;
    ensure!(
        pending_action(world, &run)?.is_none(),
        "merged run left a pending action"
    );
    Ok(())
}

fn merge_queue_then_resume(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let before_events = event_count(world, &run)?;
    world.plan(json!({"gh pr merge": {"queue": true}}))?;
    let mark = call_mark(world)?;
    let done = expect_verb(world, 1, "merge", &run)?;
    assert_queue_refusal(&done.stderr, &run, "merge queue")?;
    let row = run_row(world, &run)?;
    ensure!(
        row["state"] == "PR_OPENED",
        "merge handed to a queue left the run {}",
        row["state"]
    );
    ensure!(
        row["pending_action"].is_null(),
        "merge handed to a queue left pending action {:?}",
        row["pending_action"]
    );
    ensure!(
        event_count(world, &run)? > before_events,
        "merge handed to a queue recorded no event"
    );
    let polls = views_after_merge(world, mark)?;
    ensure!(
        polls.len() == 5,
        "hStack read the view {} times after gh pr merge, expected 5 with a second between reads",
        polls.len()
    );
    require_checks_call(world, mark, REPO)?;
    require_merge_call(world, mark, run.head(), REPO)?;
    require_view(world, mark, PR_URL)?;

    world.plan(json!({}))?;
    set_pr(world, |pr| {
        pr["state"] = json!("MERGED");
        pr["base"] = json!("main");
        pr["head"] = json!(run.head());
    })?;
    let mark = call_mark(world)?;
    let resumed = expect_verb(world, 0, "resume", &run)?;
    ensure!(
        resumed.stderr.is_empty(),
        "resume failed: {}",
        resumed.stderr
    );
    let after = world.run(&run.id)?;
    ensure!(
        after.state == "MERGED",
        "resume after GitHub merged the queued request left {}",
        after.state
    );
    ensure!(
        pending_action(world, &run)?.is_none(),
        "resume after a queued merge left a pending action"
    );
    require_view(world, mark, PR_URL)?;
    require_no_call(world, mark, "merge", "resume after GitHub merged")?;
    Ok(())
}

fn merge_base_changed_during_merge(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let mark = call_mark(world)?;
    world.arm("gh-pr-merge")?;
    let args = verb_args("merge", &run);
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    let mut started = world.start(&words)?;
    let _held = world.wait_held(&mut started)?;
    world.disarm("gh-pr-merge")?;
    set_pr(world, |pr| pr["base"] = json!("release"))?;
    world.release("gh-pr-merge")?;
    let done = world.finish(started)?;
    ensure!(
        done.exit == 1,
        "merge whose pull request moved to another base ended with {} and not 1\n{}",
        done.exit,
        done.stderr
    );
    let after = world.run(&run.id)?;
    ensure!(
        after.state == "BLOCKED_PR_DRIFTED",
        "merge whose pull request moved to another base left {}",
        after.state
    );
    mentions_branches(&block_reason(world, &run)?, "merge into another base")?;
    ensure!(
        pending_action(world, &run)?.is_none(),
        "merge into another base left a pending action"
    );
    ensure!(
        !views_after_merge(world, mark)?.is_empty(),
        "hStack did not read the view again after gh pr merge"
    );
    require_merge_call(world, mark, run.head(), REPO)?;
    require_view(world, mark, PR_URL)?;
    Ok(())
}

fn merge_read_after_merge_fails_then_resume(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let mark = call_mark(world)?;
    world.arm("gh-pr-merge")?;
    let args = verb_args("merge", &run);
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    let mut started = world.start(&words)?;
    let _held = world.wait_held(&mut started)?;
    world.disarm("gh-pr-merge")?;
    world.plan(json!({"gh pr view": {"exit": 1, "stderr": "HTTP 502\n"}}))?;
    world.release("gh-pr-merge")?;
    let done = world.finish(started)?;
    ensure!(
        done.exit == 1,
        "merge whose read after gh pr merge failed ended with {} and not 1\n{}",
        done.exit,
        done.stderr
    );
    let row = run_row(world, &run)?;
    ensure!(
        row["state"] == "PR_OPENED",
        "merge whose read after gh pr merge failed left the run {}",
        row["state"]
    );
    ensure!(
        row["pending_action"] == "pr_merge",
        "merge whose read after gh pr merge failed left pending action {:?}",
        row["pending_action"]
    );
    ensure!(
        !views_after_merge(world, mark)?.is_empty(),
        "hStack did not read the view after gh pr merge"
    );
    require_merge_call(world, mark, run.head(), REPO)?;
    require_view(world, mark, PR_URL)?;

    world.plan(json!({}))?;
    let mark = call_mark(world)?;
    let resumed = expect_verb(world, 0, "resume", &run)?;
    ensure!(
        resumed.stderr.is_empty(),
        "resume failed: {}",
        resumed.stderr
    );
    let after = world.run(&run.id)?;
    ensure!(
        after.state == "MERGED",
        "resume after the failed read left the run {}",
        after.state
    );
    ensure!(
        pending_action(world, &run)?.is_none(),
        "resume after the failed read left a pending action"
    );
    require_view(world, mark, PR_URL)?;
    require_no_call(world, mark, "merge", "resume after a failed read")?;
    Ok(())
}

fn origin_moved_to_another_repository(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let origin = "https://github.com/other/widgets.git";
    world.git(&world.owner(), &["remote", "set-url", "origin", origin])?;
    let mark = call_mark(world)?;
    let merge = expect_verb(world, 1, "merge", &run)?;
    ensure!(
        world.run(&run.id)?.state == "PR_OPENED",
        "merge after origin moved left the run {}",
        world.run(&run.id)?.state
    );
    assert_origin_refusal(&merge.stderr, REPO, "other/widgets", "merge")?;
    require_view(world, mark, PR_URL)?;
    require_no_call(world, mark, "merge", "origin moved")?;

    let mark = call_mark(world)?;
    let resume = expect_verb(world, 1, "resume", &run)?;
    ensure!(
        world.run(&run.id)?.state == "PR_OPENED",
        "resume after origin moved left the run {}",
        world.run(&run.id)?.state
    );
    assert_origin_refusal(&resume.stderr, REPO, "other/widgets", "resume")?;
    require_view(world, mark, PR_URL)?;
    require_no_call(world, mark, "merge", "resume after origin moved")?;

    world.git(
        &world.owner(),
        &[
            "remote",
            "set-url",
            "origin",
            &format!("https://github.com/{REPO}.git"),
        ],
    )?;
    let mark = call_mark(world)?;
    let merged = expect_verb(world, 0, "merge", &run)?;
    ensure!(merged.stderr.is_empty(), "merge failed: {}", merged.stderr);
    ensure!(
        world.run(&run.id)?.state == "MERGED",
        "merge after origin was set back left {}",
        world.run(&run.id)?.state
    );
    require_merge_call(world, mark, run.head(), REPO)?;
    require_view(world, mark, PR_URL)?;
    Ok(())
}

fn renamed_repository_with_updated_origin(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let renamed_origin = "https://github.com/acme/gadgets.git";
    let renamed_url = "https://github.com/acme/gadgets/pull/42";
    world.git(
        &world.owner(),
        &["remote", "set-url", "origin", renamed_origin],
    )?;
    set_pr(world, |pr| pr["url"] = json!(renamed_url))?;

    let mark = call_mark(world)?;
    let resumed = expect_verb(world, 0, "resume", &run)?;
    ensure!(
        resumed.stderr.is_empty(),
        "resume failed: {}",
        resumed.stderr
    );
    ensure!(
        world.run(&run.id)?.state == "PR_OPENED",
        "resume after rename left {}",
        world.run(&run.id)?.state
    );
    require_view(world, mark, PR_URL)?;
    require_no_call(world, mark, "merge", "resume after rename")?;

    let mark = call_mark(world)?;
    let merged = expect_verb(world, 0, "merge", &run)?;
    ensure!(merged.stderr.is_empty(), "merge failed: {}", merged.stderr);
    ensure!(
        world.run(&run.id)?.state == "MERGED",
        "merge after rename left {}",
        world.run(&run.id)?.state
    );
    require_view(world, mark, PR_URL)?;
    require_checks_call(world, mark, "acme/gadgets")?;
    require_merge_call(world, mark, run.head(), "acme/gadgets")?;
    Ok(())
}

fn repository_case_does_not_count(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    let origin = "https://github.com/ACME/widgets.git";
    let mixed_url = "https://github.com/Acme/Widgets/pull/42";
    world.git(&world.owner(), &["remote", "set-url", "origin", origin])?;
    set_pr(world, |pr| pr["url"] = json!(mixed_url))?;
    let mark = call_mark(world)?;
    let merged = expect_verb(world, 0, "merge", &run)?;
    ensure!(merged.stderr.is_empty(), "merge failed: {}", merged.stderr);
    ensure!(
        world.run(&run.id)?.state == "MERGED",
        "merge with only another letter case left {}",
        world.run(&run.id)?.state
    );
    require_merge_call(world, mark, run.head(), "ACME/widgets")?;
    require_view(world, mark, PR_URL)?;
    Ok(())
}

fn invalid_pull_request_answer_fields_refused(world: &mut World) -> Result<()> {
    let run = opened(world)?;
    for (field, value) in [
        ("base", json!("")),
        ("base", Value::Null),
        ("isCrossRepository", json!("yes")),
        ("isCrossRepository", Value::Null),
    ] {
        set_pr(world, |pr| {
            pr["base"] = json!("main");
            pr["isCrossRepository"] = json!(false);
            pr[field] = value.clone();
        })?;
        let mark = call_mark(world)?;
        let done = expect_verb(world, 1, "merge", &run)?;
        ensure!(!done.stderr.is_empty(), "{field} {value}: no refusal text");
        let after = world.run(&run.id)?;
        ensure!(
            after.state == "PR_OPENED",
            "merge accepted invalid {field}={value} and left {}",
            after.state
        );
        require_view(world, mark, PR_URL)?;
        require_no_call(world, mark, "checks", "invalid pull request answer")?;
        require_no_call(world, mark, "merge", "invalid pull request answer")?;
    }
    set_pr(world, |pr| {
        pr["base"] = json!("main");
        pr["isCrossRepository"] = json!(false);
    })?;

    let copy = world.copy_run(&run, ", state = 'VERIFIED', pending_action = 'pr_create'")?;
    for (field, value) in [("base", json!("")), ("isCrossRepository", json!("yes"))] {
        set_pr(world, |pr| {
            pr["base"] = json!("main");
            pr["isCrossRepository"] = json!(false);
            pr[field] = value.clone();
        })?;
        let mark = call_mark(world)?;
        let done = expect_verb(world, 1, "resume", &copy)?;
        ensure!(
            !done.stderr.is_empty(),
            "invalid list {field}={value}: no refusal text"
        );
        let row = run_row(world, &copy)?;
        ensure!(
            row["state"] == "VERIFIED" && row["pending_action"] == "pr_create",
            "resume accepted invalid list {field}={value}, run is {} with {:?}",
            row["state"],
            row["pending_action"]
        );
        require_list(world, mark, &run.branch)?;
        require_no_call(world, mark, "create", "invalid list answer")?;
        require_no_call(world, mark, "merge", "invalid list answer")?;
    }
    set_pr(world, |pr| {
        pr["base"] = json!("main");
        pr["isCrossRepository"] = json!(false);
    })?;
    Ok(())
}
