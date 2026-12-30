//! The text that `hstack status` prints, including `--json` and `--watch`.

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::board::{Board, board, pid_alive, run_detail};
use crate::draft::finding_lines;
use crate::engine::last_findings;
use crate::pystr;
use crate::store::Ledger;
use crate::text::json::dump_pretty;
use crate::text::redact::redact_secrets;
use crate::types::{RunId, RunState, Step, Timestamp, Verdict};
use serde_json::Value;

use super::CliError;

const WATCH_S: u64 = 2;

/// `hstack status`, without the trailing newline that `print` adds.
pub(super) fn run(
    home: &Path,
    run_id: Option<&RunId>,
    json: bool,
    watch: bool,
) -> Result<(), CliError> {
    if watch {
        return watch_home(home);
    }
    if json {
        let text = json_text(home, run_id)?;
        let mut out = std::io::stdout().lock();
        write_flush(&mut out, &format!("{text}\n"))?;
        return Ok(());
    }
    let ledger = Ledger::open(crate::config::resolve_home(home))?;
    if let Some(run_id) = run_id {
        return show(&ledger, run_id);
    }
    let text = list_text(&ledger, home)?;
    let mut out = std::io::stdout().lock();
    write_flush(&mut out, &text)
}

/// The JSON of the board or one run, without the line end.
pub(super) fn json_text(home: &Path, run_id: Option<&RunId>) -> Result<String, CliError> {
    let ledger = Ledger::read_only(crate::config::resolve_home(home));
    let now = Timestamp::now();
    Ok(if let Some(run_id) = run_id {
        dump_pretty(&run_detail(&ledger, run_id, &now, pid_alive)?)
    } else {
        dump_pretty(&board(&ledger, &now, pid_alive)?)
    })
}

/// The listing of runs, or the line that says there are none.
pub(super) fn list_text(ledger: &Ledger, home: &Path) -> Result<String, CliError> {
    let runs = ledger.runs()?;
    if runs.is_empty() {
        return Ok(format!("no runs under {}\n", home.display()));
    }
    let mut text = format!(
        "{:<32}  {:<28}  {:<12}  {:<24}  CREATED\n",
        "RUN", "STATE", "REVIEW", "WORK ITEM"
    );
    for run in runs {
        text.push_str(&format!(
            "{:<32}  {:<28}  {:<12}  {:<24}  {}\n",
            run.run_id,
            run.state,
            run.review(),
            run.work_item_id,
            run.created_at
        ));
    }
    Ok(text)
}

fn write_flush(out: &mut impl Write, text: &str) -> Result<(), CliError> {
    out.write_all(text.as_bytes())?;
    out.flush()?;
    Ok(())
}

fn printable(text: &str) -> String {
    let joined = pystr::lines(text).join(" ");
    joined
        .chars()
        .filter(|ch| pystr::is_printable(*ch))
        .collect()
}

fn opt_string(value: Option<&str>) -> &str {
    value.unwrap_or("-")
}

fn detail_gate(detail: &serde_json::Map<String, Value>) -> Option<&str> {
    detail.get("gate").and_then(Value::as_str)
}

fn summary_text(detail: &serde_json::Map<String, Value>) -> String {
    detail
        .get("summary")
        .map(crate::text::json::python_text)
        .unwrap_or_else(|| "None".to_owned())
}

fn formatter_fault(ledger: &Ledger, run_id: &RunId) -> Result<Option<String>, CliError> {
    for event in ledger.events(run_id)?.iter().rev() {
        if detail_gate(&event.detail) == Some("format") {
            let fault = summary_text(&event.detail);
            let first = fault.split('\n').next().unwrap_or("");
            let passed = event
                .detail
                .get("passed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            return Ok(if passed {
                None
            } else {
                Some(redact_secrets(first))
            });
        }
    }
    Ok(None)
}

fn unfinished_work(ledger: &Ledger, run_id: &RunId) -> Result<Option<String>, CliError> {
    for event in ledger.events(run_id)?.iter().rev() {
        if detail_gate(&event.detail) == Some("unfinished_work") {
            return Ok(Some(redact_secrets(&summary_text(&event.detail))));
        }
    }
    Ok(None)
}

fn unproven_holdouts(ledger: &Ledger, run_id: &RunId) -> Result<Vec<String>, CliError> {
    for event in ledger.events(run_id)? {
        if event.to_state == Some(RunState::BaselineChecking) {
            let detail = &event.detail;
            let referenced: Vec<&str> = match detail.get("holdouts_with_reference") {
                Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            };
            let holdouts = match detail.get("holdouts") {
                Some(Value::Object(map)) => map.keys().cloned().collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            return Ok(holdouts
                .into_iter()
                .filter(|name| !referenced.contains(&name.as_str()))
                .collect());
        }
    }
    Ok(Vec::new())
}

/// Prints one run in detail.
pub(super) fn show(ledger: &Ledger, run_id: &RunId) -> Result<(), CliError> {
    let text = show_text(ledger, run_id, &Timestamp::now())?;
    let mut out = std::io::stdout().lock();
    write_flush(&mut out, &text)
}

/// The text of one run in detail, with the given clock.
pub(super) fn show_text(
    ledger: &Ledger,
    run_id: &RunId,
    now: &Timestamp,
) -> Result<String, CliError> {
    let run = run_detail(ledger, run_id, now, pid_alive)?;
    let same_vendor = run.review == crate::types::ReviewKind::SameVendor;
    let advice = ", so a PASS is advice only: no second vendor checks this run";
    let mut rows: Vec<(&str, String)> = vec![
        ("run", run.run_id.to_string()),
        ("state", run.state.to_string()),
        (
            "review",
            format!("{}{}", run.review, if same_vendor { advice } else { "" }),
        ),
        (
            "work item",
            format!("{} in {}", run.work_item_id, run.repo_id),
        ),
        ("base", format!("{} @ {}", run.base_branch, run.base_sha)),
        ("branch", run.branch_name.clone()),
        (
            "head_sha",
            opt_string(run.head_sha.as_ref().map(|sha| sha.as_str())).to_owned(),
        ),
        ("fix rounds", run.fix_rounds_used.to_string()),
    ];
    if let Some(pending) = run.pending_action {
        rows.push(("pending", pending.to_string()));
    }
    if let Some(override_sha) = &run.override_sha {
        rows.push(("override", override_sha.to_string()));
    }
    if let Some(reason) = run.block_reason.as_ref().filter(|text| !text.is_empty()) {
        rows.push(("blocker", reason.clone()));
    }
    if let Some(fault) = formatter_fault(ledger, run_id)? {
        rows.push(("formatter", fault));
    }
    if let Some(unfinished) = unfinished_work(ledger, run_id)? {
        rows.push(("unfinished", unfinished));
    }
    for name in unproven_holdouts(ledger, run_id)? {
        rows.push((
            "holdout",
            format!("{name} is not proven, because it has no reference patch"),
        ));
    }
    if let Some(pr_url) = run.pr_url.as_ref().filter(|url| !url.is_empty()) {
        rows.push(("pr", pr_url.clone()));
    }
    let show_progress = run.playbook.is_some() && run.step.is_some();
    let mut text = String::new();
    for (label, value) in rows {
        text.push_str(&format!("{label:<11} {}\n", printable(&value)));
        if label == "state"
            && let (Some(playbook), Some(step)) = (run.playbook, run.step)
        {
            text.push_str(&format!(
                "{}\n",
                printable(&format!("  playbook: {playbook}, step {step}"))
            ));
        }
    }
    if !run.attempts.is_empty() {
        text.push_str("attempts\n");
    }
    for attempt in &run.attempts {
        let mut verdict = if let Some(verdict) = attempt.verdict {
            format!(" {verdict}")
        } else {
            String::new()
        };
        if same_vendor && attempt.verdict == Some(Verdict::Pass) {
            verdict.push_str(" (same-vendor, advice only)");
        }
        let head = match (&attempt.head_sha, attempt.view.step) {
            (Some(sha), _) => format!(" at {sha}"),
            // A design makes no commit.
            (None, Some(Step::Design)) => String::new(),
            (None, _) => " at None".to_owned(),
        };
        let role = match attempt.view.step {
            Some(step) if show_progress => format!("{} ({step})", attempt.view.role),
            _ => attempt.view.role.to_string(),
        };
        let line = format!(
            "  {:>2} {:<8} {} {} {}{}{}",
            attempt.view.attempt_id,
            role,
            attempt.view.model,
            attempt.view.effort,
            attempt.view.status,
            verdict,
            head
        );
        text.push_str(&format!("{}\n", printable(&line)));
    }
    if show_progress {
        let mut stamps: Vec<(&str, &str)> = Vec::new();
        for attempt in &run.attempts {
            if let (Some(version), Some(checksum)) = (
                attempt.view.hstack_version.as_deref(),
                attempt.view.rules_sha256.as_deref(),
            ) && !stamps.iter().any(|(seen_version, seen_checksum)| {
                *seen_version == version && *seen_checksum == checksum
            }) {
                stamps.push((version, checksum));
            }
        }
        for (version, checksum) in stamps {
            let short: String = checksum.chars().take(12).collect();
            let line = format!("  rules: hStack {version} ({short})");
            text.push_str(&format!("{}\n", printable(&line)));
        }
    }
    if let Some(head) = &run.head_sha {
        let findings = last_findings(&ledger.events(run_id)?, head);
        if !findings.is_empty() {
            text.push_str("findings\n");
        }
        for line in finding_lines(&findings) {
            text.push_str(&format!("{}\n", printable(&line)));
        }
    }
    if run.state == RunState::Verified && run.head_sha.is_some() {
        let title = run.pr_draft_title.as_deref().unwrap_or("(missing)");
        text.push_str(&format!("{:<11} {}\n", "pr draft", printable(title)));
    }
    if let Some(next) = &run.next {
        text.push_str(&format!("{:<11} {}\n", "next", printable(next)));
    }
    Ok(text)
}

/// The table printed by `status --watch`, without a trailing newline.
pub(super) fn board_table(shown: &Board) -> String {
    let mut rows: Vec<Vec<String>> = vec![
        [
            "RUN",
            "STATE",
            "REVIEW",
            "WORK ITEM",
            "BUSY",
            "LIVE",
            "ATTEMPT",
            "AGE",
            "LAST ACTIVITY",
        ]
        .iter()
        .map(|cell| (*cell).to_owned())
        .collect(),
    ];
    for run in &shown.runs {
        let busy = if run.repo_busy { "yes" } else { "no" };
        let mut live = "-".to_owned();
        let mut number = "-".to_owned();
        let mut age = "-".to_owned();
        let mut activity = "-".to_owned();
        if let Some(attempt) = &run.attempt {
            number = format!("{} {}", attempt.attempt_id, attempt.role);
            live = attempt
                .liveness
                .map(|liveness| match liveness {
                    crate::board::Liveness::Live => "live",
                    crate::board::Liveness::Stale => "stale",
                })
                .unwrap_or("-")
                .to_owned();
            age = attempt
                .age_s
                .map(|seconds| format!("{seconds:.0}s"))
                .unwrap_or_else(|| "-".to_owned());
            activity = printable(attempt.last_activity.as_deref().unwrap_or("-"));
        }
        rows.push(vec![
            run.run_id.to_string(),
            run.state.to_string(),
            run.review.to_string(),
            run.work_item_id.to_string(),
            busy.to_owned(),
            live,
            number,
            age,
            activity,
        ]);
    }
    let widths: Vec<usize> = (0..rows[0].len())
        .map(|at| {
            rows.iter()
                .map(|row| row[at].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let lines: Vec<String> = rows
        .iter()
        .map(|row| {
            row.iter()
                .zip(&widths)
                .map(|(cell, width)| {
                    let mut padded = cell.clone();
                    padded.extend(std::iter::repeat_n(
                        ' ',
                        width.saturating_sub(cell.chars().count()),
                    ));
                    padded
                })
                .collect::<Vec<_>>()
                .join("  ")
                .trim_end_matches(pystr::is_space)
                .to_owned()
        })
        .collect();
    let mut out = vec![format!(
        "active runs at {} (Ctrl-C stops)",
        shown.generated_at
    )];
    out.extend(lines);
    out.join("\n")
}

fn watch_home(home: &Path) -> Result<(), CliError> {
    let ledger = Ledger::read_only(crate::config::resolve_home(home));
    let clear = if std::io::stdout().is_terminal() {
        "\x1b[H\x1b[2J"
    } else {
        ""
    };
    let mut out = std::io::stdout().lock();
    loop {
        show_frame(&ledger, clear, &mut out)?;
        thread::sleep(Duration::from_secs(WATCH_S));
    }
}

fn show_frame(ledger: &Ledger, clear: &str, out: &mut impl Write) -> Result<(), CliError> {
    let shown = board(ledger, &Timestamp::now(), pid_alive)?;
    write_flush(out, &format!("{clear}{}\n", board_table(&shown)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::board::fixture::{
        self, SHA_B, SHA_C, T0, TOKEN, at, beat, finish, finish_with_rules, home, run,
        set_started_at, start,
    };
    use crate::types::{AttemptRole, Playbook, Progress, RulesStamp, RunState, Step, Verdict};

    fn show_detail(fixture: &fixture::Fixture, run_id: &str) -> String {
        show_text(&fixture.ledger, &run_id.parse().unwrap(), &at(T0)).unwrap()
    }

    fn next_line(text: &str) -> String {
        text.lines()
            .find(|line| line.starts_with("next"))
            .unwrap()
            .to_owned()
    }

    #[test]
    fn status_shows_a_same_vendor_pass_as_advice() {
        let fixture = home();
        let mut record = run("ver1", RunState::Verified);
        record.head_sha = Some(SHA_B.parse().unwrap());
        record.verifier_vendor = crate::types::Vendor::Anthropic;
        record.allow_same_vendor_verifier = true;
        fixture.ledger.create_run(&record).unwrap();
        finish(&fixture.ledger, "ver1", AttemptRole::Builder, true, None);
        finish(
            &fixture.ledger,
            "ver1",
            AttemptRole::Verifier,
            true,
            Some(Verdict::Pass),
        );
        fixture
            .ledger
            .save_pr_draft(
                &"ver1".parse().unwrap(),
                &crate::types::PrDraft::new("Greet".to_owned(), "Body".to_owned()).unwrap(),
            )
            .unwrap();
        let text = show_detail(&fixture, "ver1");
        assert!(text.contains(
            "review      same-vendor, so a PASS is advice only: no second vendor checks this run\n"
        ));
        assert!(text.contains(&format!(
            "   2 verifier claude-opus-5-6 high done PASS (same-vendor, advice only) at {SHA_B}\n"
        )));
        assert!(text.contains("pr draft    Greet\n"));
    }

    #[test]
    fn status_names_the_true_next_step_for_each_stopped_state() {
        let final_prefix = "this run is final. ";
        let cases: [(RunState, &str, bool); 8] = [
            (
                RunState::BlockedBaseline,
                "Read the blocker. Fix the failing [setup] command or holdout set, or make Tier 1 green on main (see \"Fix a red base\" in docs/FACTORY.md), then hstack run /specs/wi-1.md",
                false,
            ),
            (RunState::BlockedBuilderQuota, "hstack resume RUN", true),
            (
                RunState::BlockedDiffGate,
                "Read the blocker for each broken rule and path, and the builder attempts in ATTEMPTS. Narrow the work item, or for a protected-path rule list an intended path in allowed_protected_paths, then hstack run /specs/wi-1.md",
                false,
            ),
            (
                RunState::BlockedCircuitBreaker,
                "Read the blocker and the attempts in ATTEMPTS. Split or clarify the work item, check the holdout set if it stayed red, or raise [budgets] in the repo config if the builder ran out of budget or time, then hstack run /specs/wi-1.md",
                false,
            ),
            (
                RunState::BlockedPrDrifted,
                "The PR head no longer matches head_sha, so hstack merge refuses it. Read the blocker and check the PR on GitHub. For more changes, write a new work item and hstack run it",
                false,
            ),
            (
                RunState::FailedWorker,
                "Read the blocker and the last builder attempt in ATTEMPTS. Fix the cause, then hstack run /specs/wi-1.md",
                false,
            ),
            (
                RunState::Aborted,
                "It ended without a merge, and the blocker names the cause. To try again, hstack run /specs/wi-1.md",
                false,
            ),
            (
                RunState::BlockedVerifierUnavailable,
                "hstack resume RUN (owner only: hstack override-verifier RUN --sha SHA --reason \"<text>\")",
                true,
            ),
        ];
        for (state, template, resumable) in cases {
            let fixture = home();
            let run_id = format!("stop-{}", state.as_str().to_lowercase().replace('_', "-"));
            let mut record = run(&run_id, state);
            record.block_reason = Some("stopped".to_owned());
            if state == RunState::BlockedVerifierUnavailable {
                record.head_sha = Some(SHA_B.parse().unwrap());
            }
            fixture.ledger.create_run(&record).unwrap();
            let text = show_detail(&fixture, &run_id);
            let attempts = format!(
                "{}/",
                fixture
                    .ledger
                    .home()
                    .runs()
                    .join(&run_id)
                    .join("attempts")
                    .display()
            );
            let hint = if state.is_final() {
                format!(
                    "{final_prefix}{}",
                    template
                        .replace("ATTEMPTS", &attempts)
                        .replace("SHA", SHA_B)
                )
            } else {
                template.replace("RUN", &run_id).replace("SHA", SHA_B)
            };
            assert_eq!(next_line(&text), format!("next        {hint}"), "{state:?}");
            if resumable {
                assert!(hint.starts_with(&format!("hstack resume {run_id}")));
            } else {
                assert!(!hint.contains("hstack resume"), "{state:?}");
            }
        }
    }

    #[test]
    fn a_setup_failure_on_base_points_at_the_setup_command() {
        let fixture = home();
        let reason = "[setup] failed on base: npm ci --prefer-offline exited 7";
        let mut record = run("stop-base", RunState::BlockedBaseline);
        record.block_reason = Some(reason.to_owned());
        fixture.ledger.create_run(&record).unwrap();
        let text = show_detail(&fixture, "stop-base");
        assert!(text.contains(&format!("blocker     {reason}\n")));
        assert!(next_line(&text).contains("Fix the failing [setup] command"));
    }

    #[test]
    fn the_next_line_quotes_a_spec_path_with_spaces() {
        let fixture = home();
        let mut record = run("stop-quote", RunState::Aborted);
        record.spec_path = "/tmp/my specs/wi 1.md".to_owned();
        fixture.ledger.create_run(&record).unwrap();
        let text = show_detail(&fixture, "stop-quote");
        assert!(next_line(&text).ends_with("hstack run '/tmp/my specs/wi 1.md'"));
    }

    #[test]
    fn status_text_drops_control_characters_and_secrets() {
        let fixture = home();
        let mut record = run("stop-bad", RunState::BlockedDiffGate);
        record.block_reason = Some(format!(
            "bad path \x1b[2Ja\nnext        hstack merge x {TOKEN}"
        ));
        fixture.ledger.create_run(&record).unwrap();
        let text = show_detail(&fixture, "stop-bad");
        assert!(text.contains("blocker     bad path [2Ja next        hstack merge x [REDACTED]\n"));
        assert!(next_line(&text).contains("this run is final"));
    }

    #[test]
    fn status_shows_what_the_last_review_of_the_head_found() {
        let fixture = home();
        let mut record = run("run0001", RunState::BlockedCircuitBreaker);
        record.head_sha = Some(SHA_B.parse().unwrap());
        fixture.ledger.create_run(&record).unwrap();
        let run_id = record.run_id;
        let review = |sha: &str, findings: Value| {
            let detail = json!({"gate": "tier3", "verdict": "FAIL", "findings": findings});
            let (kind, sha) = (crate::types::EventKind::GateResult, sha.parse().unwrap());
            fixture
                .ledger
                .record_event(&run_id, kind, Some(&sha), fixture::detail(detail))
                .unwrap();
        };
        let finding = |message: &str| json!({"severity": "blocking", "path": "a.rs", "line": 3, "message": message});
        assert!(!show_detail(&fixture, "run0001").contains("findings"));

        let mut by_rule = finding(&format!("drops\n\u{1b}[2Jthe error of {TOKEN}"));
        by_rule["rule"] = json!("rust: errors");
        review(SHA_B, json!([finding("an older review")]));
        review(SHA_B, json!([by_rule, finding("no test")]));
        review(SHA_C, json!([finding("another commit")]));
        let text = show_detail(&fixture, "run0001");
        let shown = "findings\n  - `rust: errors`. [blocking] `a.rs:3` drops [2Jthe error of \
                     [REDACTED]\n  - [blocking] `a.rs:3` no test\nnext ";
        assert!(text.contains(shown), "{text}");

        review(SHA_B, vec![finding("again"); 12].into());
        let text = show_detail(&fixture, "run0001");
        assert_eq!(text.matches("again").count(), 8);
        assert!(text.contains("  - and 4 more\nnext "), "{text}");
    }

    #[test]
    fn a_design_attempt_names_no_commit() {
        let fixture = home();
        let ledger = &fixture.ledger;
        for (id, progress, end) in [
            (
                "design",
                Progress::First(Playbook::Feature),
                "builder (design) claude-opus-5-5 high running",
            ),
            (
                "build",
                Progress::BuildFeature,
                "builder (build) claude-opus-5-5 high running at None",
            ),
        ] {
            let mut record = run(id, RunState::Executing);
            record.progress = Some(progress);
            ledger.create_run(&record).unwrap();
            let stamp = RulesStamp::of_this_hstack(&"a".repeat(64));
            fixture::start_with_rules(ledger, id, AttemptRole::Builder, false, &stamp);
            let text = show_detail(&fixture, id);
            assert!(text.lines().any(|line| line.ends_with(end)), "{text}");
        }
    }

    #[test]
    fn status_shows_each_playbook_step_and_rule_pair_in_order() {
        let fixture = home();
        let ledger = &fixture.ledger;
        let stamp = RulesStamp {
            hstack_version: "0.12.0".to_owned(),
            rules_sha256: "a".repeat(64),
        };
        let cases = [
            ("feature-design", Playbook::Feature, Step::Design, None),
            ("bugfix-test", Playbook::BugFix, Step::Test, None),
            ("refactoring-test", Playbook::Refactoring, Step::Test, None),
            ("feature-build", Playbook::Feature, Step::Build, None),
            ("bugfix-build", Playbook::BugFix, Step::Build, Some(SHA_B)),
            (
                "refactoring-build",
                Playbook::Refactoring,
                Step::Build,
                Some(SHA_B),
            ),
        ];
        for (id, playbook, step, step_sha) in cases {
            let mut record = run(id, RunState::Executing);
            record.progress = Some(
                Progress::new(playbook, step, step_sha.map(|sha| sha.parse().unwrap())).unwrap(),
            );
            ledger.create_run(&record).unwrap();
            finish_with_rules(ledger, id, AttemptRole::Builder, false, None, &stamp);
            finish_with_rules(
                ledger,
                id,
                AttemptRole::Verifier,
                false,
                Some(Verdict::Pass),
                &stamp,
            );
            let text = show_detail(&fixture, id);
            let playbook_line = format!("  playbook: {playbook}, step {step}");
            assert!(
                text.lines().any(|line| line == playbook_line),
                "{id}: {text}"
            );
            assert!(text.contains(&format!("builder ({step})")), "{id}: {text}");
            assert!(!text.contains("verifier ("), "{id}: {text}");
            let rules_line = "  rules: hStack 0.12.0 (aaaaaaaaaaaa)";
            assert_eq!(
                text.lines().filter(|line| *line == rules_line).count(),
                1,
                "{id}: {text}"
            );
        }

        let mut mixed = run("mixed-rules", RunState::Executing);
        mixed.progress = Some(Progress::BuildFeature);
        ledger.create_run(&mixed).unwrap();
        let first = RulesStamp {
            hstack_version: "0.12.0".to_owned(),
            rules_sha256: "a".repeat(64),
        };
        let second = RulesStamp {
            hstack_version: "0.12.0".to_owned(),
            rules_sha256: "b".repeat(64),
        };
        let third = RulesStamp {
            hstack_version: "0.13.0".to_owned(),
            rules_sha256: "a".repeat(64),
        };
        finish_with_rules(
            ledger,
            "mixed-rules",
            AttemptRole::Builder,
            false,
            None,
            &first,
        );
        finish_with_rules(
            ledger,
            "mixed-rules",
            AttemptRole::Builder,
            false,
            None,
            &second,
        );
        finish_with_rules(
            ledger,
            "mixed-rules",
            AttemptRole::Verifier,
            false,
            Some(Verdict::Pass),
            &third,
        );
        let text = show_detail(&fixture, "mixed-rules");
        let rules: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("  rules: "))
            .collect();
        assert_eq!(
            rules,
            [
                "  rules: hStack 0.12.0 (aaaaaaaaaaaa)",
                "  rules: hStack 0.12.0 (bbbbbbbbbbbb)",
                "  rules: hStack 0.13.0 (aaaaaaaaaaaa)",
            ],
            "{text}"
        );

        let old = run("old-run", RunState::Executing);
        ledger.create_run(&old).unwrap();
        finish(ledger, "old-run", AttemptRole::Builder, false, None);
        finish(
            ledger,
            "old-run",
            AttemptRole::Verifier,
            false,
            Some(Verdict::Pass),
        );
        let text = show_detail(&fixture, "old-run");
        assert!(!text.contains("playbook"), "{text}");
        assert!(!text.contains("rules"), "{text}");
        assert!(!text.contains("builder ("), "{text}");
        assert!(text.contains("builder  "), "{text}");
    }

    #[test]
    fn an_empty_blocker_or_address_has_no_line() {
        let fixture = home();
        let mut record = run("run0001", RunState::PrOpened);
        record.block_reason = Some(String::new());
        record.pr_url = Some(String::new());
        fixture.ledger.create_run(&record).unwrap();
        let text = show_detail(&fixture, "run0001");
        for label in ["blocker", "pr "] {
            assert!(!text.lines().any(|line| line.starts_with(label)), "{text}");
        }
    }

    #[test]
    fn watch_redraws_the_live_column() {
        let fixture = home();
        let ledger = &fixture.ledger;
        let mut live = run("live1", RunState::Executing);
        live.block_reason = Some(String::new());
        ledger.create_run(&live).unwrap();
        start(ledger, "live1");
        set_started_at(ledger, "live1", 1, T0);
        beat(
            ledger,
            "live1",
            std::process::id(),
            Some("Edit \x1b[2Jsrc/app.txt"),
        );
        let mut aborted = run("stop-1", RunState::Aborted);
        aborted.block_reason = Some("done".to_owned());
        ledger.create_run(&aborted).unwrap();
        let mut out = Vec::new();
        show_frame(ledger, "", &mut out).unwrap();
        beat(ledger, "live1", u32::MAX, Some("Read notes.md"));
        show_frame(ledger, "", &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains('\x1b'));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 6, "{text}");
        let titles = [lines[1], lines[4]];
        for title in titles {
            assert_eq!(
                title.split_whitespace().collect::<Vec<_>>().join(" "),
                "RUN STATE REVIEW WORK ITEM BUSY LIVE ATTEMPT AGE LAST ACTIVITY"
            );
        }
        let first: Vec<&str> = lines[2].split_whitespace().collect();
        assert_eq!(
            &first[..8],
            [
                "live1",
                "EXECUTING",
                "cross-vendor",
                "wi-1",
                "no",
                "live",
                "1",
                "builder"
            ]
        );
        assert!(lines[2].ends_with("Edit [2Jsrc/app.txt"), "{}", lines[2]);
        assert_eq!(lines[5].split_whitespace().nth(5), Some("stale"));
        assert!(lines[5].ends_with("Read notes.md"), "{}", lines[5]);
    }

    #[test]
    fn board_table_widths_with_wide_and_combining_characters() {
        let fixture = home();
        let ledger = &fixture.ledger;
        ledger
            .create_run(&run("run1", RunState::Executing))
            .unwrap();
        start(ledger, "run1");
        beat(ledger, "run1", u32::MAX, Some("Read 漢e\u{301}.txt"));
        let shown = board(ledger, &Timestamp::now(), |_| true).unwrap();
        let table = board_table(&shown);
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(
            lines[1].split_whitespace().collect::<Vec<_>>().join(" "),
            "RUN STATE REVIEW WORK ITEM BUSY LIVE ATTEMPT AGE LAST ACTIVITY"
        );
        assert!(lines[2].ends_with("Read 漢e\u{301}.txt"), "{table}");
    }
}

#[cfg(test)]
mod comparison_tests {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::{CliError, json_text, list_text, show_text};
    use crate::board::fixture::*;
    use crate::config::resolve_home;
    use crate::os::testing::{Recorded, with_names};
    use crate::store::Ledger;
    use crate::types::{EventKind, PendingAction, RunId, RunState, Timestamp, Vendor};

    fn comparison_home() -> Fixture {
        let fixture = home();
        let ledger = &fixture.ledger;
        for state in RunState::ALL {
            let id = format!("s-{}", state.as_str().to_lowercase().replace('_', "-"));
            let mut record = run(&id, *state);
            if matches!(
                state,
                RunState::Verified
                    | RunState::PrOpened
                    | RunState::BlockedVerifierUnavailable
                    | RunState::BlockedBuilderQuota
            ) {
                record.head_sha = Some(SHA_B.parse().unwrap());
            }
            if *state == RunState::PrOpened {
                record.pr_url = Some(PR_URL.to_owned());
            }
            if matches!(
                state,
                RunState::BlockedBaseline
                    | RunState::BlockedDiffGate
                    | RunState::BlockedCircuitBreaker
                    | RunState::BlockedPrDrifted
                    | RunState::FailedWorker
                    | RunState::Aborted
            ) {
                record.block_reason = Some("stopped".to_owned());
            }
            ledger.create_run(&record).unwrap();
        }
        ledger
            .create_run(&run("hidden-sets", RunState::Intake))
            .unwrap();
        let mut checking = crate::store::Transition::to(RunState::BaselineChecking);
        checking.detail = detail(json!({
            "holdouts": {"h1": {}, "h2": {}},
            "holdouts_with_reference": ["h1"],
        }));
        ledger
            .transition(&"hidden-sets".parse().unwrap(), checking)
            .unwrap();
        // Branches of next without a commit, with a pending action, and final runs.
        for (id, state, head) in [
            ("v-no-head", RunState::Verified, false),
            ("p-no-head", RunState::PrOpened, false),
            ("bv-no-head", RunState::BlockedVerifierUnavailable, false),
        ] {
            let mut record = run(id, state);
            if head {
                record.head_sha = Some(SHA_B.parse().unwrap());
            }
            ledger.create_run(&record).unwrap();
        }
        let mut pending = run("pending", RunState::Verified);
        pending.head_sha = Some(SHA_B.parse().unwrap());
        pending.pending_action = Some(PendingAction::Push);
        ledger.create_run(&pending).unwrap();

        let mut same = run("with-draft", RunState::Verified);
        same.head_sha = Some(SHA_B.parse().unwrap());
        same.pr_url = Some(PR_URL.to_owned());
        same.fix_rounds_used = 1;
        same.override_sha = Some(SHA_B.parse().unwrap());
        same.verifier_vendor = Vendor::Anthropic;
        same.allow_same_vendor_verifier = true;
        ledger.create_run(&same).unwrap();
        finish(
            ledger,
            "with-draft",
            crate::types::AttemptRole::Builder,
            true,
            None,
        );
        finish(
            ledger,
            "with-draft",
            crate::types::AttemptRole::Verifier,
            true,
            Some(crate::types::Verdict::Pass),
        );
        ledger
            .save_pr_draft(
                &"with-draft".parse().unwrap(),
                &crate::types::PrDraft::new("Greet".to_owned(), "Body".to_owned()).unwrap(),
            )
            .unwrap();

        let mut cross = run("no-draft", RunState::Verified);
        cross.head_sha = Some(SHA_B.parse().unwrap());
        ledger.create_run(&cross).unwrap();
        finish(
            ledger,
            "no-draft",
            crate::types::AttemptRole::Builder,
            false,
            None,
        );
        finish(
            ledger,
            "no-draft",
            crate::types::AttemptRole::Verifier,
            false,
            Some(crate::types::Verdict::Pass),
        );

        let mut events = run("detail-events", RunState::BlockedDiffGate);
        events.block_reason = Some(format!("bad \x1b[2Ja\nnext x {TOKEN}"));
        events.spec_path = "/tmp/my specs/wi 1.md".to_owned();
        ledger.create_run(&events).unwrap();
        ledger
            .record_event(
                &"detail-events".parse().unwrap(),
                EventKind::GateResult,
                None,
                detail(json!({"gate": "format", "passed": false, "summary": "fmt broke\nmore"})),
            )
            .unwrap();
        ledger
            .record_event(
                &"detail-events".parse().unwrap(),
                EventKind::GateResult,
                None,
                detail(json!({"gate": "unfinished_work", "summary": "left one"})),
            )
            .unwrap();
        ledger
            .record_event(
                &"detail-events".parse().unwrap(),
                EventKind::GateResult,
                None,
                detail(json!({"secret": TOKEN})),
            )
            .unwrap();

        let live = run("live-live", RunState::Executing);
        ledger.create_run(&live).unwrap();
        start(ledger, "live-live");
        set_started_at(ledger, "live-live", 1, T0);
        beat(
            ledger,
            "live-live",
            std::process::id(),
            Some("Edit /home/.hstack/work/live-live/src 漢e\u{301}.txt"),
        );

        let no_beat = run("no-beat", RunState::Executing);
        ledger.create_run(&no_beat).unwrap();
        start(ledger, "no-beat");
        set_started_at(ledger, "no-beat", 1, T0);

        let stale = run("stale-pid", RunState::Executing);
        ledger.create_run(&stale).unwrap();
        start(ledger, "stale-pid");
        set_started_at(ledger, "stale-pid", 1, T0);
        beat(ledger, "stale-pid", dead_pid(), Some("Read notes.md"));
        fixture
    }

    fn timestamp_at(bytes: &[u8], at: usize) -> Option<usize> {
        let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
        if at + 20 > bytes.len()
            || !(digit(at) && digit(at + 1) && digit(at + 2) && digit(at + 3))
            || bytes[at + 4] != b'-'
            || !(digit(at + 5) && digit(at + 6))
            || bytes[at + 7] != b'-'
            || !(digit(at + 8) && digit(at + 9))
            || bytes[at + 10] != b'T'
            || !(digit(at + 11) && digit(at + 12))
            || bytes[at + 13] != b':'
            || !(digit(at + 14) && digit(at + 15))
            || bytes[at + 16] != b':'
            || !(digit(at + 17) && digit(at + 18))
        {
            return None;
        }
        let mut end = at + 19;
        if bytes.get(end) == Some(&b'.') {
            end += 1;
            let start = end;
            while digit(end) {
                end += 1;
            }
            if end == start {
                return None;
            }
        }
        if bytes.get(end..end + 6) == Some(b"+00:00") {
            Some(end + 6)
        } else {
            None
        }
    }

    fn normalize(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at].is_ascii_digit()
                && let Some(end) = timestamp_at(bytes, at)
            {
                out.push_str("<TIME>");
                at = end;
                continue;
            }
            if text[at..].starts_with("age_s") {
                let mut end = at + 5;
                while end < bytes.len() && matches!(bytes[end], b'\\' | b'"' | b':' | b' ') {
                    end += 1;
                }
                if end > at + 5
                    && end < bytes.len()
                    && (bytes[end].is_ascii_digit() || bytes[end] == b'-')
                {
                    let start = end;
                    while end < bytes.len()
                        && (bytes[end].is_ascii_digit()
                            || matches!(bytes[end], b'.' | b'e' | b'E' | b'+' | b'-'))
                    {
                        end += 1;
                    }
                    if end > start && bytes[start..end].iter().any(u8::is_ascii_digit) {
                        out.push_str("<AGE>");
                        at = end;
                        continue;
                    }
                }
            }
            let ch = text[at..].chars().next().unwrap();
            out.push(ch);
            at += ch.len_utf8();
        }
        let version = format!("\"version\": \"{}\"", env!("CARGO_PKG_VERSION"));
        out.replace(&version, "\"version\": \"<VERSION>\"")
    }

    fn status(home: &Path, args: &[&str]) -> (Option<i32>, String, String) {
        let result: Result<String, CliError> = match args {
            ["status"] => {
                let ledger = Ledger::open(resolve_home(home));
                ledger
                    .map_err(CliError::from)
                    .and_then(|ledger| list_text(&ledger, home))
            }
            ["status", "--json"] => json_text(home, None).map(|mut text| {
                text.push('\n');
                text
            }),
            ["status", id] => {
                let id: RunId = id.parse().unwrap();
                Ledger::open(resolve_home(home))
                    .map_err(CliError::from)
                    .and_then(|ledger| show_text(&ledger, &id, &Timestamp::now()))
            }
            ["status", id, "--json"] => {
                let id: RunId = id.parse().unwrap();
                json_text(home, Some(&id)).map(|mut text| {
                    text.push('\n');
                    text
                })
            }
            _ => panic!("unknown status command {args:?}"),
        };
        match result {
            Ok(out) => (Some(0), out, String::new()),
            Err(error) => (
                Some(1),
                String::new(),
                format!(
                    "hstack: {}\n",
                    crate::text::redact::redact_secrets(&error.to_string())
                ),
            ),
        }
    }

    /// The text without times and ages, and without the name of the folder of the test.
    fn plain(home: &Path, text: &[u8]) -> Value {
        let folder = home.parent().unwrap();
        let real = folder.canonicalize().unwrap();
        let [real, folder] = [&real, folder].map(|folder| folder.to_str().unwrap());
        let text = normalize(&String::from_utf8_lossy(text));
        with_names(&json!(text), &[(real, "$FOLDER"), (folder, "$FOLDER")])
    }

    #[track_caller]
    fn compare_status(recorded: &Recorded, home: &Path, args: &[&str]) {
        let (code, out, err) = status(home, args);
        let [out, err] = [out, err].map(|text| plain(home, text.as_bytes()));
        let found = json!({"code": code, "out": out, "err": err});
        recorded.check(&format!("{args:?}"), &found);
    }

    #[test]
    fn status_answers_as_in_0_3_1() {
        let fixture = comparison_home();
        let recorded = Recorded::of("views/status");
        let home = fixture.path.as_path();
        compare_status(&recorded, home, &["status"]);
        compare_status(&recorded, home, &["status", "--json"]);
        for record in fixture.ledger.runs().unwrap() {
            let id = record.run_id.as_str();
            compare_status(&recorded, home, &["status", id]);
            compare_status(&recorded, home, &["status", id, "--json"]);
        }
        compare_status(&recorded, home, &["status", "ghost"]);
        compare_status(&recorded, home, &["status", "ghost", "--json"]);
        let missing = fixture._folder.path().join("missing");
        compare_status(&recorded, &missing, &["status"]);
        compare_status(&recorded, &missing, &["status", "--json"]);
        assert!(!missing.exists());
    }

    fn session() -> Vec<u8> {
        let meta = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "claude-code", "version": "2.1.354"},
            "io.modelcontextprotocol/clientCapabilities": {"roots": {"listChanged": true}},
        });
        let lines = std::cell::RefCell::new(Vec::new());
        let request = |method: &str, params: Value, id: Value| {
            lines.borrow_mut().push(
                serde_json::to_vec(
                    &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
                )
                .unwrap(),
            );
        };
        request(
            "initialize",
            json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {}}),
            json!(7),
        );
        lines
            .borrow_mut()
            .push(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}".to_vec());
        request("ping", json!({}), json!(7));
        request("tools/list", json!({}), json!(7));
        let call = |name: Value, arguments: Value, meta: Option<Value>, id: Value| {
            let mut params = json!({"name": name, "arguments": arguments});
            if let Some(meta) = meta {
                params["_meta"] = meta;
            }
            request("tools/call", params, id);
        };
        call(json!("board"), json!({}), None, json!(7));
        for record in [
            json!("live-live"),
            json!("no-beat"),
            json!("with-draft"),
            json!("detail-events"),
        ] {
            call(
                json!("run_detail"),
                json!({"run_id": record}),
                None,
                json!(7),
            );
        }
        call(json!("events_since"), json!({"cursor": 0}), None, json!(7));
        request("server/discover", json!({"_meta": meta}), json!(7));
        request("tools/list", json!({"_meta": meta}), json!(7));
        call(
            json!("board"),
            json!({}),
            Some(meta.clone()),
            json!("modern"),
        );
        request(
            "tools/call",
            json!({"name": "board", "arguments": {}, "_meta": meta}),
            json!("modern"),
        );
        for bad in [
            b"{not json".to_vec(),
            b"\xff\xfe\xfa".to_vec(),
            b"[]".to_vec(),
            b"\"ping\"".to_vec(),
            b"{\"id\":7,\"method\":\"ping\"}".to_vec(),
            b"{\"jsonrpc\":\"2.0\",\"id\":7}".to_vec(),
        ] {
            lines.borrow_mut().push(bad);
        }
        for id in [json!(null), json!(true), json!(1.5)] {
            lines.borrow_mut().push(
                serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": id, "method": "ping"})).unwrap(),
            );
        }
        request("resources/list", json!({}), json!(7));
        request("ping", json!({"_meta": meta}), json!(7));
        request("ping", json!([]), json!(7));
        request("ping", json!({"_meta": []}), json!(7));
        request("server/discover", json!({}), json!(7));
        request(
            "tools/list",
            json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}),
            json!(7),
        );
        request("tools/list", json!({"_meta": meta.clone()}), json!(7));
        call(json!("resume"), json!({}), None, json!(7));
        call(json!(["board"]), json!({}), None, json!(7));
        call(json!("board"), json!(null), None, json!(7));
        call(json!("board"), json!({"home": "/"}), None, json!(7));
        call(json!("run_detail"), json!({}), None, json!(7));
        call(json!("run_detail"), json!({"run_id": 1}), None, json!(7));
        call(
            json!("run_detail"),
            json!({"run_id": "../escape"}),
            None,
            json!(7),
        );
        call(
            json!("run_detail"),
            json!({"run_id": "ghost"}),
            None,
            json!(7),
        );
        call(
            json!("events_since"),
            json!({"cursor": "0"}),
            None,
            json!(7),
        );
        call(
            json!("events_since"),
            json!({"cursor": true}),
            None,
            json!(7),
        );
        call(json!("events_since"), json!({"cursor": -1}), None, json!(7));
        call(
            json!("events_since"),
            json!({"cursor": 2_u64.pow(63)}),
            None,
            json!(7),
        );
        request(
            "server/discover",
            json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "1900-01-01"}}),
            json!(7),
        );
        request("initialize", json!({"_meta": meta}), json!(7));
        lines
            .borrow_mut()
            .push(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":7}}".to_vec());
        request("ping", json!({}), json!(7));
        let mut input = Vec::new();
        for line in lines.into_inner() {
            input.extend_from_slice(&line);
            input.push(b'\n');
        }
        input
    }

    #[track_caller]
    fn compare_mcp(recorded: &Recorded, home: &Path, input: &[u8]) {
        let mut output = Vec::new();
        let ledger = Ledger::read_only(resolve_home(home));
        crate::mcp::serve(
            &ledger,
            env!("CARGO_PKG_VERSION"),
            std::io::Cursor::new(input.to_vec()),
            &mut output,
        )
        .unwrap();
        recorded.check("the session", &plain(home, &output));
    }

    #[test]
    fn the_watch_table_is_that_of_0_3_1() {
        let fixture = comparison_home();
        // Looked at on a fixed day, because a longer age makes its column wider.
        let now = "2026-12-28T00:00:00+00:00".parse().unwrap();
        let table = crate::cli::status::board_table(
            &crate::board::board(&fixture.ledger, &now, crate::board::pid_alive).unwrap(),
        );
        let ageless = |table: &str| {
            let is_age = |word: &str| {
                let digits = word.strip_suffix('s').unwrap_or_default();
                !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit())
            };
            let words = table.split(' ');
            let words = words.map(|word| if is_age(word) { "<AGE>" } else { word });
            normalize(&words.collect::<Vec<_>>().join(" "))
        };
        let recorded = Recorded::of("views/watch");
        let ours = json!(ageless(&format!("{table}\n")));
        recorded.check("the table", &ours);
    }

    #[test]
    fn an_mcp_session_gets_the_answers_of_0_3_1() {
        let fixture = comparison_home();
        let recorded = Recorded::of("views/mcp");
        let input = session();
        compare_mcp(&recorded, &fixture.path, &input);
        let missing = fixture._folder.path().join("mcp-missing");
        let mut input = serde_json::to_vec(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "board", "arguments": {}}
        }))
        .unwrap();
        input.push(b'\n');
        compare_mcp(&recorded, &missing, &input);
        assert!(!missing.exists());
    }
}
