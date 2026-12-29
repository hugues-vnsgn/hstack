use std::fs;
use std::path::Path;

use serde_json::json;

use crate::drivers::VerifierRequest;
use crate::engine::EngineError;
use crate::engine::run::tests::rig::{APP, GOOD, HALF, Item, Repo, Rig, SECRET};
use crate::engine::run::tests::workers::{Builder, Review, Verifier, edit};
use crate::os::testing::set_mode;
use crate::store::{StoreError, Transition};
use crate::types::{
    AttemptStatus, Concern, DriverName, GateName, RunRecord, RunState, Severity, UncheckedRule,
    Vendor, Verdict, VerifierEnd, VerifierFinding,
};

const RULE: &str = "Never log the token.";
const SPEED: &str = "Greet within 10 ms.";

fn good() -> Builder<'static> {
    Builder::new().edits(edit(&[GOOD]))
}

/// The review gave no verdict, so nobody can publish the head, and `resume` asks again.
fn assert_no_verdict(rig: &Rig, run: &RunRecord, reason: &str) {
    assert_eq!(run.state, RunState::BlockedVerifierUnavailable);
    let shown = run.block_reason.as_deref();
    assert_eq!(shown, Some(&*format!("verifier failed: {reason}")));
    let attempts = rig.attempts(run);
    let last = attempts.last().unwrap();
    assert_eq!(
        (last.status(), last.verdict()),
        (AttemptStatus::Failed, None)
    );
    let detail = rig.details(run, GateName::Tier3).pop().unwrap();
    assert_eq!(detail["passed"], false);
    assert_eq!(detail["verdict"], json!(null));
    assert_eq!(detail["reason"], reason);
    assert_eq!(rig.draft(run), None);
}

#[test]
fn a_pass_with_a_blocking_finding_is_no_verdict() {
    let Some(rig) = Rig::new() else { return };
    let verifier = Verifier::new().says(Review::pass().finds(Severity::Blocking));
    let run = rig.run(&good(), &verifier);
    let reason = "verifier returned PASS alongside a blocking finding";
    assert_no_verdict(&rig, &run, reason);
}

#[test]
fn a_pass_may_have_findings_that_do_not_block_and_rules_that_nobody_must_accept() {
    let Some(rig) = Rig::new() else { return };
    let review = Review::pass()
        .finds(Severity::NonBlocking)
        .could_not_check(SPEED, Concern::Other);
    let run = rig.run(&good(), &Verifier::new().says(review));
    assert_eq!(run.state, RunState::Verified);
    let draft = rig.draft(&run).unwrap();
    let rule = "  - unchecked [other] Greet within 10 ms. (the source is not readable)";
    assert!(draft.contains(rule), "{draft}");
}

#[test]
fn a_pass_with_a_sensitive_rule_unchecked_waits_for_the_owner() {
    let Some(rig) = Rig::new() else { return };
    for concerns in [
        Concern::Secrets,
        Concern::Permissions,
        Concern::Money,
        Concern::PersonalData,
    ] {
        let review = Review::pass()
            .could_not_check(SPEED, Concern::Other)
            .could_not_check(RULE, concerns);
        let run = rig.run(&good(), &Verifier::new().says(review));
        let reason = format!(
            "verifier returned PASS but could not check: [{concerns}] {RULE} (the source is not \
             readable)"
        );
        assert_no_verdict(&rig, &run, &reason);
        let detail = rig.details(&run, GateName::Tier3).pop().unwrap();
        let unchecked = |rule, concerns| json!({"rule": rule, "reason": "the source is not readable", "concerns": concerns});
        assert_eq!(
            detail["unchecked"],
            json!([unchecked(SPEED, Concern::Other), unchecked(RULE, concerns)])
        );
    }
}

#[test]
fn a_run_that_waits_for_a_verdict_asks_again() {
    let Some(rig) = Rig::new() else { return };
    let unsure = Review::pass().could_not_check(RULE, Concern::Secrets);
    let blocked = rig.run(&good(), &Verifier::new().says(unsure.clone()));
    let verifier = Verifier::new().says(unsure).says(Review::pass());
    for expected in [RunState::BlockedVerifierUnavailable, RunState::Verified] {
        let resumed = rig
            .resume(&blocked.run_id, &Builder::new(), &verifier)
            .unwrap();
        assert_eq!(
            (resumed.state, &resumed.head_sha),
            (expected, &blocked.head_sha)
        );
    }
    assert_eq!(verifier.asked.borrow().len(), 2);
    // The second verifier gets the Tier 1 result that the first process wrote down.
    assert!(verifier.briefs()[1].contains("Tier 1 PASS"));
    assert!(!rig.draft(&blocked).unwrap().contains("unchecked"));
}

#[test]
fn a_fix_round_after_a_fail_shows_the_findings_and_the_unchecked_rules() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().edits(edit(&[HALF])).edits(edit(&[GOOD]));
    let verifier = Verifier::new()
        .says(Review::fail().could_not_check(RULE, Concern::Secrets))
        .says(Review::pass());
    let run = rig.run(&builder, &verifier);
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));
    let brief = &builder.briefs()[1];
    assert!(brief.contains("[blocking] `src/app.txt:1` greets only half the world"));
    assert!(brief.contains("unchecked [secrets] Never log the token. (the source is"));
    let rounds: Vec<_> = rig.events(&run);
    let round = rounds
        .iter()
        .find(|event| event.detail.contains_key("fix_round"))
        .unwrap();
    assert_eq!(
        serde_json::Value::from(round.detail.clone()),
        json!({"fix_round": 1, "failure": "Tier 3 review is FAIL"})
    );
}

#[test]
fn a_fail_by_a_rule_names_it_to_the_builder_also_after_a_kill() {
    let Some(rig) = Rig::new() else { return };
    rig.push_upstream(("src/lib.rs", "\n"));
    let review = Review::of(VerifierEnd::Judged(Verdict::Fail))
        .finds_break_of(Severity::Blocking, "boundary-discipline")
        .finds_break_of(Severity::NonBlocking, "rust: errors")
        // hStack did not send these three.
        .finds_break_of(Severity::Blocking, "sql: sets")
        .finds_break_of(Severity::Blocking, "fix-root-causes")
        .finds_break_of(Severity::Blocking, "");
    let builder = Builder::new().edits(edit(&[HALF])).edits(edit(&[GOOD]));
    let verifier = Verifier::new().says(review).says(Review::pass());
    let run = rig.run(&builder, &verifier);
    assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));
    let sent = &verifier.briefs()[0];
    for named in ["\n### rust\n", "`rust: errors`", "`boundary-discipline`"] {
        assert!(sent.contains(named), "{named}");
    }

    let detail = rig.details(&run, GateName::Tier3).remove(0);
    assert_eq!(detail.get("rules"), None);
    let findings = detail["findings"].as_array().unwrap();
    let rules: Vec<_> = findings.iter().map(|finding| finding.get("rule")).collect();
    let (boundary, errors) = (json!("boundary-discipline"), json!("rust: errors"));
    assert_eq!(rules, [Some(&boundary), Some(&errors), None, None, None]);

    let said = "`src/app.txt:1` greets only half the world";
    let feedback = format!(
        "  - `boundary-discipline`. [blocking] {said}\n  - `rust: errors`. [non-blocking] {said}\n  \
         - [blocking] {said}\n  - [blocking] {said}\n  - [blocking] {said}\n"
    );
    let brief = &builder.briefs()[1];
    assert!(brief.contains(&feedback), "{brief}");

    let events = rig.events(&run);
    let mut gates = events.iter().map(|event| event.gate());
    let judged = gates.position(|gate| gate == Some(GateName::Tier3));
    rig.rewind(&run, judged.unwrap() + 1, 2);
    let builder = good();
    let resumed = rig.resume(&run.run_id, &builder, &Verifier::passes());
    assert_eq!(resumed.unwrap().state, RunState::Verified);
    let brief = &builder.briefs()[0];
    assert!(brief.contains(&feedback), "{brief}");
}

/// `agy` takes a brief of 128,000 bytes at most.
#[test]
fn a_brief_that_only_the_rules_make_too_large_goes_without_them() {
    const LIMIT: usize = 128_000;
    let Some(rig) = Rig::new() else { return };
    // How large the brief gets, whether it has the rules, and what the event says about them.
    let review = |padding: usize| {
        let builder = Builder::new().acts(|request| {
            let text = format!("hello world\n{}\n", "x".repeat(padding));
            fs::write(request.cwd.join(APP), text).unwrap();
            Ok(edit(&[]).make(request))
        });
        let named = Review::pass().finds_break_of(Severity::NonBlocking, "boundary-discipline");
        let verifier = Verifier::new().says(named);
        let run = rig.run(&builder, &verifier);
        let brief = verifier.briefs().remove(0);
        let detail = rig.details(&run, GateName::Tier3).remove(0);
        let has_rules = brief.contains("## hStack rules");
        // A verifier that got no rules cannot name one.
        let rule = detail["findings"][0].get("rule");
        assert_eq!(rule.is_some(), has_rules);
        (brief.len(), has_rules, detail.get("rules").cloned())
    };
    let left_out = Some(json!("left out, the brief is too large"));
    let (small, _, _) = review(1);
    let most = 1 + LIMIT - small;
    assert_eq!(review(most), (LIMIT, true, None));
    let (plain, has_rules, note) = review(most + 1);
    assert_eq!((has_rules, note), (false, left_out.clone()));

    // Without the rules it is too large from here on, so they are not to blame.
    let most = most + 1 + LIMIT - plain;
    assert_eq!(review(most), (LIMIT, false, left_out));
    assert_eq!(review(most + 1), (LIMIT + 1, false, None));

    // `claude` reads its brief from a pipe.
    rig.configure(&Repo {
        builder: (DriverName::Agy, "gemini-4-neon"),
        verifier: (DriverName::Claude, "claude-opus-5-6"),
        ..Repo::default()
    });
    let builder = Builder::of(DriverName::Agy, Vendor::Google).acts(|request| {
        fs::write(request.cwd.join(APP), "x".repeat(LIMIT)).unwrap();
        Ok(edit(&[]).make(request))
    });
    let verifier = Verifier::of(DriverName::Claude, Vendor::Anthropic).says(Review::pass());
    let run = rig.run(&builder, &verifier);
    assert!(verifier.briefs()[0].contains("## hStack rules"));
    let detail = rig.details(&run, GateName::Tier3).remove(0);
    assert_eq!(detail.get("rules"), None);
}

/// A kill after the verdict is in the ledger and before the run moves on.
#[test]
fn a_stored_verdict_is_used_with_its_whole_review() {
    let Some(rig) = Rig::new() else { return };
    for verdict in [Verdict::Pass, Verdict::Fail] {
        let severity = match verdict {
            Verdict::Pass => Severity::NonBlocking,
            Verdict::Fail => Severity::Blocking,
        };
        let review = Review::of(VerifierEnd::Judged(verdict))
            .finds(severity)
            .could_not_check(SPEED, Concern::Other);
        let builder = Builder::new()
            .edits(edit(&[HALF]))
            .acts(|_| Err(crate::drivers::DriverError::Refused("killed".to_owned())));
        let _ = rig.try_run(&Item::default(), &builder, &Verifier::new().says(review));
        let run = rig.last_run();
        let events = rig.events(&run);
        let judged = events
            .iter()
            .position(|event| event.gate() == Some(GateName::Tier3))
            .unwrap();
        rig.rewind(&run, judged + 1, 2);
        let draft = rig.home.run(&run.run_id).join("pr-draft.json");
        assert_eq!(fs::remove_file(draft).is_ok(), verdict == Verdict::Pass);
        let (builder, verifier) = (good(), Verifier::passes());
        let resumed = rig.resume(&run.run_id, &builder, &verifier).unwrap();
        assert_eq!(resumed.state, RunState::Verified);
        let shown = match verdict {
            Verdict::Pass => {
                assert!(builder.briefs().is_empty() && verifier.briefs().is_empty());
                assert_eq!(resumed.head_sha, run.head_sha);
                let events = rig.events(&run);
                let detail = serde_json::Value::from(events.last().unwrap().detail.clone());
                assert_eq!(detail, json!({"verdict": "PASS", "reconciled": true}));
                rig.draft(&run).unwrap()
            }
            Verdict::Fail => builder.briefs().remove(0),
        };
        let finding = format!("[{severity}] `src/app.txt:1` greets only half the world");
        assert!(shown.contains(&finding), "{shown}");
        assert!(
            shown.contains("unchecked [other] Greet within 10 ms. (the source is not readable)")
        );
    }
}

/// A verdict on an older commit says nothing about this one.
#[test]
fn each_commit_gets_a_review_of_its_own() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().edits(edit(&[HALF])).edits(edit(&[GOOD]));
    let verifier = Verifier::new().says(Review::fail()).says(Review::pass());
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, RunState::Verified);
    let head = run.head_sha.clone().unwrap();
    let first = rig.git(&["rev-parse", &format!("{head}^")]);
    let heads: Vec<_> = rig
        .results(&run, GateName::Tier3)
        .into_iter()
        .map(|(sha, detail)| (sha.unwrap().to_string(), detail["verdict"].clone()))
        .collect();
    assert_eq!(
        heads,
        [(first, json!("FAIL")), (head.to_string(), json!("PASS"))]
    );
    let judged: Vec<_> = rig
        .attempts(&run)
        .into_iter()
        .map(|attempt| attempt.head_sha.unwrap().to_string())
        .collect();
    assert_eq!(judged, [0, 0, 1, 1].map(|round| heads[round].0.clone()));
    let briefs = verifier.briefs();
    for ((head, _), brief) in heads.iter().zip(&briefs) {
        assert!(brief.contains(&format!("# Tier-3 review of commit {head}")));
    }
    // Each review sees the whole change since the base, and how Tier 1 ran on this commit.
    for (brief, text) in briefs.iter().zip(["hello half world", "hello world"]) {
        assert!(brief.contains(&format!("-hello\n+{text}\n")), "{brief}");
        assert!(brief.contains("Tier 1 PASS"), "{brief}");
    }
}

#[test]
fn claude_reviews_a_checkout_of_the_head_without_its_git_data() {
    let Some(rig) = Rig::new() else { return };
    rig.configure(&Repo {
        builder: (DriverName::Agy, "gemini-4-neon"),
        verifier: (DriverName::Claude, "claude-opus-5-6"),
        ..Repo::default()
    });
    let builder = Builder::of(DriverName::Agy, Vendor::Google).edits(edit(&[GOOD]));
    let verifier = Verifier::of(DriverName::Claude, Vendor::Anthropic).acts(|request| {
        let mut files: Vec<_> = crate::git::testing::files_in(request.cwd)
            .into_keys()
            .map(|path| path.into_os_string().into_string().unwrap())
            .collect();
        files.sort();
        fs::write(rig.root.join("seen"), files.join("\n")).unwrap();
        assert!(!request.cwd.join(".git").exists());
        let app = fs::read_to_string(request.cwd.join(APP)).unwrap();
        assert_eq!(app, GOOD.1);
        Ok(Review::pass().give(request))
    });
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, RunState::Verified);
    let head = run.head_sha.unwrap();
    let tracked = rig.git(&["ls-tree", "-r", "--name-only", head.as_str()]);
    assert_eq!(fs::read_to_string(rig.root.join("seen")).unwrap(), tracked);
    assert!(!verifier.asked.borrow()[0].cwd.exists());
    let brief = &verifier.briefs()[0];
    assert!(brief.contains("read-only checkout of the project at this commit"));
    assert!(!brief.contains("Do not run commands, edit files or call tools."));
}

#[test]
fn a_verifier_that_changes_its_folder_gives_no_verdict() {
    type Tamper = fn(&Path);
    let Some(rig) = Rig::new() else { return };
    rig.configure(&Repo {
        builder: (DriverName::Agy, "gemini-4-neon"),
        verifier: (DriverName::Claude, "claude-opus-5-6"),
        ..Repo::default()
    });
    let in_checkout: [Tamper; 4] = [
        |cwd| fs::write(cwd.join("src/new.txt"), "x").unwrap(),
        |cwd| fs::write(cwd.join(APP), "hello world!").unwrap(),
        |cwd| fs::remove_file(cwd.join(APP)).unwrap(),
        |cwd| set_mode(&cwd.join(APP), 0o600),
    ];
    for tamper in in_checkout {
        let builder = Builder::of(DriverName::Agy, Vendor::Google).edits(edit(&[GOOD]));
        let verifier = Verifier::of(DriverName::Claude, Vendor::Anthropic);
        let run = rig.run(&builder, &verifier.acts(passes_after(tamper)));
        let reason = "unexpected verifier write in clean review cwd: src";
        assert_no_verdict(&rig, &run, reason);
    }

    rig.configure(&Repo::default());
    let write: Tamper = |cwd| {
        assert_eq!(fs::read_dir(cwd).unwrap().count(), 0);
        fs::write(cwd.join(".sneaky"), "oops\n").unwrap();
    };
    let verifier = Verifier::new().acts(passes_after(write));
    let run = rig.run(&good(), &verifier);
    let reason = "unexpected verifier write in clean review cwd: .sneaky";
    assert_no_verdict(&rig, &run, reason);
    let cwd = &verifier.asked.borrow()[0].cwd;
    assert_ne!(cwd, Path::new(&run.clone_path));
    assert!(!cwd.exists());
}

fn passes_after(
    tamper: fn(&Path),
) -> impl Fn(&VerifierRequest<'_>) -> Result<crate::types::VerifierResult, crate::drivers::DriverError>
{
    move |request| {
        tamper(request.cwd);
        Ok(Review::pass().give(request))
    }
}

#[test]
fn the_ledger_has_what_each_review_cost() {
    let Some(rig) = Rig::new() else { return };
    rig.configure(&Repo::of_one_vendor());
    let builder = Builder::new().edits(edit(&[HALF])).edits(edit(&[GOOD]));
    let verifier = Verifier::of(DriverName::Claude, Vendor::Anthropic)
        .says(Review::fail().costs(0.75))
        .says(Review::pass().costs(0.25));
    let run = rig.run(&builder, &verifier);
    let costs: Vec<_> = rig
        .attempts(&run)
        .iter()
        .map(|attempt| {
            let outcome = attempt.outcome.as_ref().unwrap();
            (outcome.verdict, outcome.cost_usd)
        })
        .collect();
    assert_eq!(
        costs,
        [
            (None, Some(0.5)),
            (Some(Verdict::Fail), Some(0.75)),
            (None, Some(0.5)),
            (Some(Verdict::Pass), Some(0.25)),
        ]
    );
    for detail in rig.details(&run, GateName::Tier3) {
        assert_eq!(detail["review"], "same-vendor");
    }
}

#[test]
fn a_run_that_another_program_moved_is_not_overwritten() {
    let Some(rig) = Rig::new() else { return };
    let verifier = Verifier::new().acts(|request| {
        let ledger = rig.ledger();
        let run = rig.last_run();
        let stop = Transition {
            block_reason: Some("owner stop".to_owned()),
            ..Transition::to(RunState::BlockedVerifierUnavailable)
        };
        ledger.transition(&run.run_id, stop).unwrap();
        Ok(Review::pass().give(request))
    });
    let error = rig
        .try_run(&Item::default(), &good(), &verifier)
        .unwrap_err();
    assert!(
        matches!(error, EngineError::Store(StoreError::Moved { .. })),
        "{error:?}"
    );
    let run = rig.last_run();
    assert_eq!(run.state, RunState::BlockedVerifierUnavailable);
    assert_eq!(run.block_reason.as_deref(), Some("owner stop"));
}

#[test]
fn what_a_review_says_is_kept_without_secrets() {
    let Some(rig) = Rig::new() else { return };
    let mut review = Review::pass();
    review.reason = format!("read {SECRET}");
    review.findings.push(VerifierFinding {
        severity: Severity::NonBlocking,
        path: format!("src/{SECRET}.txt"),
        message: format!("saw {SECRET}"),
        line: Some(1),
        rule: None,
    });
    review.unchecked.push(UncheckedRule {
        rule: format!("Hide {SECRET}."),
        reason: format!("saw {SECRET} here"),
        concerns: Concern::Other,
    });
    let run = rig.run(&good(), &Verifier::new().says(review));
    assert_eq!(run.state, RunState::Verified);
    let detail = rig.details(&run, GateName::Tier3).remove(0);
    assert_eq!(detail["reason"], "read [REDACTED]");
    assert_eq!(
        detail["findings"],
        json!([{"severity": "non-blocking", "path": "src/[REDACTED].txt",
            "message": "saw [REDACTED]", "line": 1}])
    );
    assert_eq!(
        detail["unchecked"],
        json!([{"rule": "Hide [REDACTED].", "reason": "saw [REDACTED] here",
            "concerns": "other"}])
    );

    let mut review = Review::of(VerifierEnd::Failed);
    review.reason = format!("crashed reading {SECRET}");
    let run = rig.run(&good(), &Verifier::new().says(review));
    assert_no_verdict(&rig, &run, "crashed reading [REDACTED]");
    assert!(rig.traces(SECRET).is_empty(), "{:?}", rig.traces(SECRET));
}

/// The builder of the fix round gets the reason of a FAIL without findings, but no secret in it.
#[test]
fn a_fail_without_findings_gives_its_reason_to_the_builder() {
    let Some(rig) = Rig::new() else { return };
    let mut review = Review::of(VerifierEnd::Judged(Verdict::Fail));
    review.reason = format!("nobody greets {SECRET}");
    let builder = Builder::new().edits(edit(&[HALF])).edits(edit(&[GOOD]));
    let verifier = Verifier::new().says(review).says(Review::pass());
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, RunState::Verified);
    let brief = &builder.briefs()[1];
    assert!(brief.contains("nobody greets [REDACTED]"), "{brief}");
}

/// A kill in between must leave the whole review, so the verdict is in the events while the attempt
/// still runs.
#[test]
fn the_verdict_is_on_record_before_its_attempt_ends() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.run(&good(), &Verifier::passes());
    let events = rig.events(&run);
    let mut reviews = events
        .iter()
        .filter(|event| event.gate() == Some(GateName::Tier3));
    let noted = reviews.next().unwrap().created_at.at();
    let attempt = rig.attempts(&run).pop().unwrap();
    assert!(noted <= attempt.outcome.unwrap().finished_at.at());
}

#[test]
fn a_run_without_its_draft_is_not_verified() {
    let Some(rig) = Rig::new() else { return };
    let draft = || rig.home.run(&rig.last_run().run_id).join("pr-draft.json");
    let verifier = Verifier::new().acts(|request| {
        fs::create_dir(draft()).unwrap();
        Ok(Review::pass().give(request))
    });
    let error = rig
        .try_run(&Item::default(), &good(), &verifier)
        .unwrap_err();
    assert!(matches!(error, EngineError::Store(_)), "{error:?}");
    let run = rig.last_run();
    assert_eq!(run.state, RunState::Tier3Reviewing);
    fs::remove_dir(draft()).unwrap();
    let resumed = rig.resume(&run.run_id, &Builder::new(), &Verifier::new());
    assert_eq!(resumed.unwrap().state, RunState::Verified);
    assert!(rig.draft(&run).is_some());
}
