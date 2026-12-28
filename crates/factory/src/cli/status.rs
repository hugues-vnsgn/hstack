//! The text that `hstack status` prints, including `--json` and `--watch`.

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::time::Duration;

use crate::board::{Board, board, pid_alive, run_detail};
use crate::os::stop::{self, StopSignal, Stopped};
use crate::pystr;
use crate::store::Ledger;
use crate::text::json::dump_pretty;
use crate::text::redact::redact_secrets;
use crate::types::{RunId, RunState, Timestamp, Verdict};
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
    if let Some(reason) = &run.block_reason {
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
    if let Some(pr_url) = &run.pr_url {
        rows.push(("pr", pr_url.clone()));
    }
    let mut text = String::new();
    for (label, value) in rows {
        text.push_str(&format!("{label:<11} {}\n", printable(&value)));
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
        let head = attempt
            .head_sha
            .as_ref()
            .map(|sha| sha.as_str())
            .unwrap_or("None");
        let line = format!(
            "  {:>2} {:<8} {} {} {}{} at {}",
            attempt.view.attempt_id,
            attempt.view.role,
            attempt.view.model,
            attempt.view.effort,
            attempt.view.status,
            verdict,
            head
        );
        text.push_str(&format!("{}\n", printable(&line)));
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
    watch_loop(&ledger, clear, &mut out, || {
        stop::sleep(Duration::from_secs(WATCH_S))
    })
}

fn watch_loop(
    ledger: &Ledger,
    clear: &str,
    out: &mut impl Write,
    mut pause: impl FnMut() -> Result<(), Stopped>,
) -> Result<(), CliError> {
    loop {
        let now = Timestamp::now();
        let shown = board(ledger, &now, pid_alive)?;
        let frame = board_table(&shown);
        write_flush(out, &format!("{clear}{frame}\n"))?;
        match pause() {
            Ok(()) => {}
            Err(Stopped(StopSignal::Interrupt)) => return Ok(()),
            Err(stopped) => return Err(CliError::Stopped(stopped)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::fixture::{
        self, SHA_B, T0, TOKEN, at, beat, finish, home, run, set_started_at, start,
    };
    use crate::types::{AttemptRole, RunState, Verdict};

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
    fn watch_redraws_the_live_column_until_ctrl_c() {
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
        let mut calls = 0;
        watch_loop(ledger, "", &mut out, || {
            calls += 1;
            if calls == 1 {
                beat(ledger, "live1", u32::MAX, Some("Read notes.md"));
                Ok(())
            } else {
                Err(Stopped(StopSignal::Interrupt))
            }
        })
        .unwrap();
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
    use std::ffi::OsStr;
    use std::io::{BufRead, BufReader};
    use std::path::Path;
    use std::process::{Command, Stdio};

    use serde_json::{Value, json};

    use super::{CliError, json_text, list_text, show_text};
    use crate::board::fixture::*;
    use crate::config::resolve_home;
    use crate::store::Ledger;
    use crate::types::{EventKind, PendingAction, RunId, RunState, Timestamp, Vendor};

    fn python() -> std::ffi::OsString {
        crate::os::testing::python("pass")
            .get_program()
            .to_os_string()
    }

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
            ledger
                .record_event(
                    &id.parse().unwrap(),
                    EventKind::Transition,
                    None,
                    detail(json!({
                        "holdouts": {"h1": {}, "h2": {}},
                        "holdouts_with_reference": ["h1"],
                    })),
                )
                .unwrap();
        }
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
        ledger
            .record_event(
                &"detail-events".parse().unwrap(),
                EventKind::Transition,
                None,
                detail(json!({
                    "holdouts": {"h1": {}, "h2": {}},
                    "holdouts_with_reference": ["h1"],
                })),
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
        let rust_version = format!("\"version\": \"{}\"", env!("CARGO_PKG_VERSION"));
        for version in [
            rust_version.as_str(),
            "\"version\": \"0.3.1\"",
            "\"version\": \"unknown (not installed)\"",
        ] {
            out = out.replace(version, "\"version\": \"<VERSION>\"");
        }
        out
    }

    fn run_program(
        program: &OsStr,
        prefix: &[&str],
        home: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
    ) -> (Option<i32>, Vec<u8>, Vec<u8>) {
        let mut command = Command::new(program);
        command.args(prefix);
        command.arg("--home").arg(home);
        command.args(args);
        command.stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(input) = stdin {
            use std::io::Write;
            let mut handle = child.stdin.take().unwrap();
            let input = input.to_vec();
            let writer = std::thread::spawn(move || {
                let _ = handle.write_all(&input);
            });
            let output = child.wait_with_output().unwrap();
            writer.join().unwrap();
            (output.status.code(), output.stdout, output.stderr)
        } else {
            let output = child.wait_with_output().unwrap();
            (output.status.code(), output.stdout, output.stderr)
        }
    }

    fn rust_status(home: &Path, args: &[&str]) -> (Option<i32>, String, String) {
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

    fn compare_status(python: &OsStr, home: &Path, args: &[&str]) {
        let py = run_program(python, &["-I", "-m", "factory"], home, args, None);
        let rs = rust_status(home, args);
        assert_eq!(
            py.0,
            rs.0,
            "{args:?} py stderr={} rs stderr={}",
            String::from_utf8_lossy(&py.2),
            rs.2
        );
        let py_out = normalize(&String::from_utf8_lossy(&py.1));
        assert_eq!(
            py_out,
            normalize(&rs.1),
            "stdout differs for {args:?}\npy stderr={:?}\nrs stderr={}",
            String::from_utf8_lossy(&py.2),
            rs.2
        );
        assert_eq!(
            normalize(&String::from_utf8_lossy(&py.2)),
            normalize(&rs.2),
            "stderr differs for {args:?}"
        );
    }

    #[test]
    fn both_programs_answer_status_the_same() {
        let fixture = comparison_home();
        let python = python();
        let home = fixture.path.as_path();
        compare_status(&python, home, &["status"]);
        compare_status(&python, home, &["status", "--json"]);
        for record in fixture.ledger.runs().unwrap() {
            let id = record.run_id.as_str();
            compare_status(&python, home, &["status", id]);
            compare_status(&python, home, &["status", id, "--json"]);
        }
        compare_status(&python, home, &["status", "ghost"]);
        compare_status(&python, home, &["status", "ghost", "--json"]);
        let missing = fixture._folder.path().join("missing");
        compare_status(&python, &missing, &["status"]);
        compare_status(&python, &missing, &["status", "--json"]);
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

    fn compare_mcp(python: &OsStr, home: &Path, input: &[u8]) {
        let py = run_program(
            python,
            &["-I", "-m", "factory"],
            home,
            &["mcp"],
            Some(input),
        );
        let output_file = tempfile::NamedTempFile::new().unwrap();
        let output_path = output_file.path().to_owned();
        let ledger = Ledger::read_only(resolve_home(home));
        crate::mcp::serve_owned(
            &ledger,
            env!("CARGO_PKG_VERSION"),
            std::io::Cursor::new(input.to_vec()),
            output_file.reopen().unwrap(),
        )
        .unwrap();
        let output = std::fs::read(output_path).unwrap();
        assert_eq!(
            py.0,
            Some(0),
            "py stderr={}",
            String::from_utf8_lossy(&py.2)
        );
        let py_out = normalize(&String::from_utf8_lossy(&py.1));
        let rs_out = normalize(&String::from_utf8_lossy(&output));
        assert_eq!(py_out, rs_out, "mcp stdout differs");
        assert_eq!(normalize(&String::from_utf8_lossy(&py.2)), "", "py stderr");
    }

    #[test]
    fn both_programs_print_the_same_watch_table() {
        let fixture = comparison_home();
        let python = python();
        let active = fixture
            .ledger
            .runs()
            .unwrap()
            .iter()
            .filter(|run| !run.state.is_final())
            .count();
        let mut child = Command::new(&python)
            .args([
                "-I",
                "-m",
                "factory",
                "--home",
                fixture.path.to_str().unwrap(),
                "status",
                "--watch",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut frame = String::new();
        for _ in 0..(active + 2) {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            frame.push_str(&line);
        }
        let pid = child.id().to_string();
        let status = Command::new("kill").args(["-INT", &pid]).status().unwrap();
        assert!(status.success());
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        let table = crate::cli::status::board_table(
            &crate::board::board(&fixture.ledger, &Timestamp::now(), crate::board::pid_alive)
                .unwrap(),
        );
        // Both programs read the clock on their own, so an age can differ by a second.
        let ageless = |table: &str| {
            let is_age = |word: &str| {
                let digits = word.strip_suffix('s').unwrap_or_default();
                !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit())
            };
            let words = table.split(' ');
            let words = words.map(|word| if is_age(word) { "<AGE>" } else { word });
            normalize(&words.collect::<Vec<_>>().join(" "))
        };
        assert_eq!(
            ageless(&frame),
            ageless(&format!("{table}\n")),
            "watch table differs\npy:\n{frame}\nrs:\n{table}"
        );
    }

    #[test]
    fn both_programs_answer_the_same_mcp_session() {
        let fixture = comparison_home();
        let python = python();
        let input = session();
        compare_mcp(&python, &fixture.path, &input);
        let missing = fixture._folder.path().join("mcp-missing");
        let mut input = serde_json::to_vec(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "board", "arguments": {}}
        }))
        .unwrap();
        input.push(b'\n');
        compare_mcp(&python, &missing, &input);
        assert!(!missing.exists());
    }
}
