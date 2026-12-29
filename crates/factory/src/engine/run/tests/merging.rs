//! `hstack merge` merges the pull request that the run opened, into the branch that the run was
//! checked against. MERGED means that GitHub has merged it.

use serde_json::{Value, json};

use crate::engine::EngineError;
use crate::engine::run::tests::github::pr;
use crate::engine::run::tests::publishing::{head, is_unknown};
use crate::engine::run::tests::rig::{PR_URL, Rig};
use crate::git::testing::git;
use crate::types::{EventKind, PendingAction, RunRecord, RunState};

impl Rig {
    /// The calls to GitHub since the last time, without their options.
    fn asked(&self, run: &RunRecord) -> Vec<String> {
        let calls = self.calls(&run.run_id).into_iter();
        calls.map(|call| call.what).collect()
    }

    /// Makes `origin` in the owner's checkout name another repository.
    fn point_origin_at(&self, repo: &str) {
        let url = format!("https://github.com/{repo}.git");
        git(
            &self.root.join("owner"),
            &["remote", "set-url", "origin", &url],
        );
    }

    /// Both commands refuse with these words before they change something, and only `merge` tells
    /// the ledger about it.
    fn refuses_to_merge(&self, run: &RunRecord, expected: &str) {
        let events = self.events(run).len();
        self.calls(&run.run_id);
        let error = self.merge(run).unwrap_err();
        assert_eq!(error.to_string(), expected);
        assert!(!is_unknown(&error));
        assert_eq!(self.asked(run), ["gh pr view"]);
        assert_eq!(self.now(run), *run);
        let told = self.last_told(run);
        let detail = json!({"action": "pr_view", "error": expected});
        assert_eq!(told, (EventKind::SafeOutputFailed, detail));

        assert_eq!(self.go_on(run).unwrap_err().to_string(), expected);
        assert_eq!(self.asked(run), ["gh pr view"]);
        assert_eq!(self.now(run), *run);
        assert_eq!(self.events(run).len(), events + 1);
    }
}

/// `gh pr merge` works, and GitHub does with the request what these shell lines say.
fn after_the_merge(script: &str) -> String {
    format!("case \"$said\" in *'pr merge'*) {script} exit 0;; esac\n")
}

fn other_base(run: &RunRecord) -> String {
    let id = &run.run_id;
    format!(
        "PR #42 would be merged into 'release', but run {id} was checked against 'main'. On \
         GitHub, set its base branch back to 'main', or close it and run `hstack resume {id}`"
    )
}

fn from_a_fork(run: &RunRecord) -> String {
    let id = &run.run_id;
    format!(
        "PR #42 comes from a fork, so run {id} did not open it. hStack will not merge it. Close it \
         on GitHub, run `hstack resume {id}` to end this run, and start a new one"
    )
}

#[test]
fn a_request_for_another_branch_waits_until_the_owner_sets_it_back() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    rig.change_pr("baseRefName", json!("release"));
    rig.refuses_to_merge(&run, &other_base(&run));
    rig.change_pr("baseRefName", json!("main"));
    rig.merge(&run).unwrap();
    assert_eq!(rig.now(&run).state, RunState::Merged);
}

/// 0.11.0 could take the request of a fork as the one of the run.
#[test]
fn an_open_request_of_a_fork_is_never_merged() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    rig.change_pr("isCrossRepository", json!(true));
    rig.refuses_to_merge(&run, &from_a_fork(&run));
    // To set the base back would not help.
    rig.change_pr("baseRefName", json!("release"));
    rig.refuses_to_merge(&run, &from_a_fork(&run));
    rig.change_pr("state", json!("CLOSED"));
    assert_eq!(rig.go_on(&run).unwrap().state, RunState::Aborted);
}

#[test]
fn a_resume_takes_no_request_of_a_fork_as_its_own() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    let mut fork = pr("OPEN", head(&run));
    fork["isCrossRepository"] = json!(true);
    fork["number"] = json!(43);
    fork["url"] = json!(PR_URL.replace("42", "43"));
    for action in [PendingAction::Push, PendingAction::PrCreate] {
        for (is_open, forks, writes) in [
            (false, 1, &["gh pr create"][..]),
            (true, 1, &[]),
            (true, 2, &[]),
        ] {
            rig.again(&run);
            rig.branch_of(&run, Some(head(&run)));
            rig.forks(&vec![fork.clone(); forks]);
            if is_open {
                rig.show_pr("OPEN", head(&run));
            }
            rig.begin(&run, action);
            let resumed = rig.go_on(&run).unwrap();
            assert_eq!(resumed.state, RunState::PrOpened);
            assert_eq!(
                (resumed.pr_number, resumed.pr_url.as_deref()),
                (Some(42), Some(PR_URL))
            );
            assert_eq!(rig.writes(&run), writes, "{action} {is_open} {forks}");
        }
        // Two of the repository itself are too many, whatever forks have.
        rig.again(&run);
        rig.branch_of(&run, Some(head(&run)));
        rig.show_pr("OPEN", head(&run));
        rig.forks(&[fork.clone(), pr("CLOSED", head(&run))]);
        rig.begin(&run, action);
        let error = rig.go_on(&run).unwrap_err().to_string();
        assert!(error.contains("returned 2 pull requests"), "{error}");
        assert_eq!(rig.now(&run).pending_action, Some(action));
    }
}

/// A resume takes the request as the run's own first, so the owner can go on from there.
#[test]
fn a_resume_of_a_write_refuses_a_request_for_another_branch_too() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    for action in [
        PendingAction::Push,
        PendingAction::PrCreate,
        PendingAction::PrMerge,
    ] {
        if action != PendingAction::PrMerge {
            rig.again(&run);
            rig.branch_of(&run, Some(head(&run)));
        }
        rig.show_pr("OPEN", head(&run));
        rig.change_pr("baseRefName", json!("release"));
        rig.begin(&run, action);
        let error = rig.go_on(&run).unwrap_err().to_string();
        assert_eq!(error, other_base(&run), "{action}");
        let now = rig.now(&run);
        assert_eq!(
            (now.state, now.pending_action, now.pr_number),
            (RunState::PrOpened, None, Some(42)),
            "{action}"
        );
        assert_eq!(rig.writes(&run), Vec::<String>::new());
    }
    let detail = json!({"action": "pr_merge", "error": other_base(&run)});
    assert_eq!(rig.last_told(&run), (EventKind::SafeOutputFailed, detail));
    rig.change_pr("baseRefName", json!("main"));
    rig.merge(&run).unwrap();
}

#[test]
fn a_merge_that_github_only_accepted_is_not_merged() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    rig.trouble(&after_the_merge(""));
    let error = rig.merge(&run).unwrap_err();
    assert!(matches!(error, EngineError::Refused(_)), "{error:?}");
    let id = &run.run_id;
    assert_eq!(
        error.to_string(),
        format!(
            "GitHub accepted the merge of PR #42 and has not merged it yet. A merge queue or \
             required checks can hold it back. Run `hstack resume {id}` later to record how it ended"
        )
    );
    let view = "gh pr view";
    assert_eq!(
        rig.asked(&run),
        [
            view,
            "gh pr checks",
            "gh pr merge",
            view,
            view,
            view,
            view,
            view
        ]
    );
    let now = rig.now(&run);
    assert_eq!(
        (now.state, now.pending_action),
        (RunState::PrOpened, None),
        "{now:?}"
    );
    let detail = json!({
        "action": "pr_merge",
        "pr_number": 42,
        "pr_state": "OPEN",
        "reason": "GitHub accepted the merge and has not merged the PR yet",
    });
    assert_eq!(rig.last_told(&run), (EventKind::SafeOutputFailed, detail));

    rig.trouble("");
    assert_eq!(rig.go_on(&run).unwrap().state, RunState::PrOpened);
    rig.show_pr("MERGED", head(&run));
    assert_eq!(rig.go_on(&run).unwrap().state, RunState::Merged);
}

/// GitHub can take a moment, so one look is not enough.
#[test]
fn a_merge_that_takes_github_a_moment_is_merged() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    let looks = rig.root.join("looks");
    rig.trouble(&format!(
        "{}case \"$said\" in *'pr view'*) if [ -e '{looks}' ]; then echo >> '{looks}'; \
         if [ $(wc -l < '{looks}') -eq 5 ]; then sed 's/OPEN/MERGED/' \"$here/pr.json\" > \
         \"$here/new\"; mv \"$here/new\" \"$here/pr.json\"; fi; fi;; esac\n",
        after_the_merge(&format!(": > '{}';", looks.display())),
        looks = looks.display(),
    ));
    rig.merge(&run).unwrap();
    let views = rig
        .asked(&run)
        .into_iter()
        .filter(|what| what == "gh pr view");
    assert_eq!(views.count(), 1 + 5);
    assert_eq!(rig.now(&run).state, RunState::Merged);
}

/// Someone changes the request between the first look and the merge.
#[test]
fn what_was_merged_is_judged_again() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let id = &run.run_id;
    let (own, other) = (head(&run), &run.base_sha);
    let into_release = format!(
        "PR #42 was merged into 'release', but run {id} was checked against 'main', so nobody \
         checked this change against 'release'"
    );
    let drift = format!("PR head commit is {other}, expected {own}; refusing due to drift");
    let closed = "PR #42 was closed without merging".to_owned();
    for (state, commit, base, ends, says) in [
        (
            "MERGED",
            own,
            "release",
            RunState::BlockedPrDrifted,
            into_release,
        ),
        (
            "MERGED",
            other,
            "main",
            RunState::BlockedPrDrifted,
            drift.clone(),
        ),
        ("OPEN", other, "main", RunState::BlockedPrDrifted, drift),
        ("CLOSED", own, "main", RunState::Aborted, closed),
        ("OPEN", own, "release", RunState::PrOpened, other_base(&run)),
    ] {
        rig.open_again(&run);
        let mut shown = pr(state, commit);
        shown["baseRefName"] = json!(base);
        rig.trouble(&after_the_merge(&format!(
            "echo '{shown}' > \"$here/pr.json\";"
        )));
        let error = rig.merge(&run).unwrap_err();
        assert_eq!(error.to_string(), says);
        let now = rig.now(&run);
        let reason = ends.is_final().then_some(says);
        assert_eq!(
            (now.state, now.pending_action, now.block_reason),
            (ends, None, reason)
        );
        assert_eq!(rig.writes(&run), ["gh pr merge"]);
        if base == "release" && ends.is_final() {
            let events = rig.events(&run);
            let detail = Value::from(events[events.len() - 2].detail.clone());
            let expected = json!({
                "action": "pr_merge",
                "expected_base": "main",
                "actual_base": "release",
                "pr_state": "MERGED",
            });
            assert_eq!(detail, expected);
        }
    }
}

/// GitHub took the merge, so only a later look can say how it ended.
#[test]
fn a_merge_that_nobody_could_look_at_stays_pending() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.verified();
    let id = &run.run_id;
    let fails = "echo 'HTTP 502' >&2; exit 1";
    for (answer, why) in [
        (fails, "gh pr view failed with exit 1: HTTP 502"),
        (
            "echo '{}'; exit 0",
            "gh pr view returned invalid PR number None",
        ),
    ] {
        rig.open_again(&run);
        rig.trouble(&format!(
            "case \"$said\" in *'pr view'*) if grep -q MERGED \"$here/pr.json\"; then {answer}; \
             fi;; esac\n"
        ));
        let error = rig.merge(&run).unwrap_err();
        assert!(is_unknown(&error), "{error:?}");
        let expected = format!(
            "GitHub accepted the merge of PR #42, but hStack cannot see how it ended: {why}. Run \
             `hstack resume {id}`"
        );
        assert_eq!(error.to_string(), expected);
        let now = rig.now(&run);
        assert_eq!(
            (now.state, now.pending_action),
            (RunState::PrOpened, Some(PendingAction::PrMerge))
        );
        let detail = json!({"action": "pr_merge", "error": expected});
        assert_eq!(rig.last_told(&run), (EventKind::SafeOutputFailed, detail));
        // One failed look is enough.
        assert_eq!(
            rig.asked(&run).last_chunk(),
            Some(&["gh pr merge".into(), "gh pr view".into()])
        );
        rig.trouble("");
        assert_eq!(rig.go_on(&run).unwrap().state, RunState::Merged);
        assert_eq!(rig.writes(&run), Vec::<String>::new());
    }
}

/// The run asks for its own request, wherever `origin` leads now.
#[test]
fn a_request_in_another_repository_than_origin_waits() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    rig.point_origin_at("acme/other");
    let expected = "PR #42 is in acme/widgets, but `origin` names acme/other. Set `origin` \
                    back to acme/widgets and try again";
    // Not even the end of a request counts then.
    for state in ["OPEN", "MERGED", "CLOSED"] {
        rig.show_pr(state, head(&run));
        rig.refuses_to_merge(&run, expected);
    }
    rig.begin(&run, PendingAction::PrMerge);
    let before = (rig.now(&run), rig.events(&run));
    assert_eq!(rig.go_on(&run).unwrap_err().to_string(), expected);
    assert_eq!((rig.now(&run), rig.events(&run)), before);

    rig.point_origin_at("ACME/Widgets");
    rig.show_pr("OPEN", head(&run));
    assert_eq!(rig.go_on(&run).unwrap().state, RunState::PrOpened);
    rig.merge(&run).unwrap();
    assert_eq!(rig.now(&run).state, RunState::Merged);
}

/// GitHub leads the old address to the new one.
#[test]
fn a_renamed_repository_works_once_origin_has_the_new_name() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    let renamed = PR_URL.replace("widgets", "gadgets");
    rig.change_pr("url", json!(renamed));
    rig.refuses_to_merge(
        &run,
        "PR #42 is in acme/gadgets, but `origin` names acme/widgets. Set `origin` back \
         to acme/gadgets and try again",
    );
    rig.point_origin_at("acme/gadgets");
    let merged = rig.merge(&run).unwrap();
    assert_eq!(merged.url, renamed);
    let calls = rig.calls(&run.run_id);
    assert!(calls[0].said.starts_with(&format!("gh pr view {PR_URL} ")));
    let now = rig.now(&run);
    assert_eq!((now.state, now.pr_url), (RunState::Merged, Some(renamed)));
}

/// The answer to the first look can get lost too, and then nothing has begun.
#[test]
fn a_merge_that_cannot_look_first_does_not_begin() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.opened();
    for (key, value, why) in [
        ("baseRefName", json!(""), "baseRefName ''"),
        ("baseRefName", Value::Null, "baseRefName None"),
        (
            "isCrossRepository",
            json!("false"),
            "isCrossRepository 'false'",
        ),
        ("isCrossRepository", Value::Null, "isCrossRepository None"),
    ] {
        rig.show_pr("OPEN", head(&run));
        rig.change_pr(key, value);
        rig.refuses_to_merge(&run, &format!("gh pr view returned invalid {why}"));
    }
    assert_eq!(rig.pr_state().as_deref(), Some("OPEN"));
}
