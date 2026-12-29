use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::os::testing::{make_link, set_mode};
use crate::store::Ledger;
use crate::store::testing::{T0, T1, a_run, files_in, id, new_home, sha, view};
use crate::types::{PendingAction, RunState};

fn status(run_id: &str) -> Value {
    let (base, head) = ("a".repeat(40), "b".repeat(40));
    let attempt = |number: u64, role: &str, driver: &str, vendor: &str, verdict: Option<&str>| {
        json!({
            "attempt_id": number, "run_id": run_id, "role": role, "driver": driver,
            "vendor": vendor, "model": "a-model", "effort": "high", "head_sha": head,
            "status": "done", "verdict": verdict, "cost_usd": 1, "duration_s": 12.5,
            "artifact_dir": "/runs/1", "started_at": T0, "finished_at": T1
        })
    };
    let event = |number: u64, kind: &str, to: Option<&str>, detail: Value| {
        json!({
            "event_id": number, "run_id": run_id, "kind": kind, "head_sha": null,
            "from_state": null, "to_state": to, "detail": detail, "created_at": T1
        })
    };
    json!({
        "format": 1,
        "run": {
            "run_id": run_id, "work_item_id": "wi-1", "repo_id": "widgets",
            "spec_path": "/specs/wi-1.md", "spec_sha256": "c".repeat(64), "base_branch": "main",
            "base_sha": base, "branch_name": format!("hstack/wi-1-{run_id}"),
            "clone_path": format!("/home/.hstack/work/{run_id}"), "head_sha": null,
            "builder_vendor": "anthropic", "verifier_vendor": "google", "state": "INTAKE",
            "block_reason": null, "pending_action": null, "fix_rounds_used": 0,
            "override_sha": null, "pr_number": null, "pr_url": null, "created_at": T0,
            "updated_at": T0
        },
        "attempts": [
            attempt(1, "builder", "claude", "anthropic", None),
            attempt(2, "verifier", "agy", "google", Some("PASS")),
        ],
        "events": [
            event(1, "transition", Some("BASELINE_CHECKING"), json!({})),
            event(2, "gate_result", None, json!({"gate": "tier3", "files": ["\u{e9}"]})),
        ],
    })
}

fn write_status(home: &HstackHome, run_id: &str, text: &str) -> PathBuf {
    let path = home.run(&id(run_id)).join("status.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

#[test]
fn an_open_brings_in_each_old_run_once_and_leaves_its_file() {
    let (_folder, home) = new_home();
    write_status(&home, "run0001", &status("run0001").to_string());
    let mut other = status("run0002");
    other["run"]["pending_action"] = "push".into();
    other["run"]["state"] = "VERIFIED".into();
    write_status(&home, "run0002", &other.to_string());
    // Neither is a run of the first versions.
    fs::create_dir(home.runs().join("run0003")).unwrap();
    fs::write(home.runs().join(".DS_Store"), "junk").unwrap();
    let before = files_in(&home.runs());

    let ledger = Ledger::open(home.clone()).unwrap();
    let (run, attempts, events) = view(&ledger, "run0001");
    let expected = RunRecord {
        progress: None,
        ..a_run("run0001")
    };
    assert_eq!(run, expected);
    let known = read_runs(&home).unwrap();
    let known = known.iter().find(|known| known.run == run).unwrap();
    assert_eq!((&attempts, &events), (&known.attempts, &known.events));
    assert_eq!(attempts[0].outcome.as_ref().unwrap().cost_usd, Some(1.0));
    assert_eq!(events[0].to_state, Some(RunState::BaselineChecking));
    assert_eq!(events[1].detail["files"], json!(["\u{e9}"]));
    let other = ledger.run(&id("run0002")).unwrap();
    assert_eq!(other.pending_action, Some(PendingAction::Push));
    assert!(
        ledger
            .has_passing_verdict(&id("run0001"), &sha("b"))
            .unwrap()
    );

    let imported = crate::store::testing::all_rows(&home.ledger());
    Ledger::open(home.clone()).unwrap();
    assert_eq!(crate::store::testing::all_rows(&home.ledger()), imported);
    assert_eq!(files_in(&home.runs()), before);
}

#[test]
fn a_run_that_the_ledger_has_stays_as_it_is() {
    let (_folder, home) = new_home();
    let ledger = Ledger::new(home.clone());
    let own = RunRecord {
        work_item_id: "ledger-owned".parse().unwrap(),
        ..a_run("run0001")
    };
    ledger.create_run(&own).unwrap();
    write_status(&home, "run0001", &status("run0001").to_string());
    write_status(&home, "run0002", &status("run0002").to_string());
    let ledger = Ledger::open(home).unwrap();
    assert_eq!(view(&ledger, "run0001"), (own, vec![], vec![]));
    assert_eq!(ledger.attempts(&id("run0002")).unwrap().len(), 2);
}

#[test]
fn a_home_without_old_runs_gets_no_ledger() {
    let (_folder, home) = new_home();
    Ledger::open(home.clone()).unwrap();
    assert!(!home.root().exists());
    fs::create_dir_all(home.runs()).unwrap();
    Ledger::open(home.clone()).unwrap();
    assert!(!home.ledger().exists());
}

#[test]
fn one_damaged_file_stops_the_import_of_all() {
    let (_folder, home) = new_home();
    write_status(&home, "run0001", &status("run0001").to_string());
    let path = write_status(&home, "run0002", "{not json");
    let refused = Ledger::open(home.clone()).unwrap_err();
    let start = format!("{}: corrupt JSON: ", path.display());
    assert!(refused.to_string().starts_with(&start), "{refused}");
    assert!(!home.ledger().exists());
}

/// Damages one value of a file, and expects a refusal that names it.
fn refuses(at: &str, bad: Value, rule: &str) {
    let (_folder, home) = new_home();
    let mut doc = status("run0001");
    *doc.pointer_mut(at).unwrap_or_else(|| panic!("no {at}")) = bad.clone();
    write_status(&home, "run0001", &doc.to_string());
    let refused = read_runs(&home).expect_err(&format!("{at} = {bad}"));
    assert!(
        refused.to_string().contains(rule),
        "{at} = {bad}: {refused}"
    );
}

#[test]
fn a_damaged_run_is_refused() {
    for (field, bad, rule) in [
        ("state", json!("BOGUS"), "run.state: 'BOGUS' is not"),
        ("state", json!(null), "run.state must be str, got None"),
        ("fix_rounds_used", json!("1"), "must be int, got '1'"),
        ("fix_rounds_used", json!(true), "must be int, got True"),
        ("fix_rounds_used", json!(1.0), "must be int, got 1.0"),
        ("fix_rounds_used", json!(-1), "must be >= 0"),
        ("pr_number", json!(1.5), "must be int, got 1.5"),
        ("pr_number", json!(0), "must be >= 1"),
        ("pr_number", json!(-3), "must be >= 0"),
        ("builder_vendor", json!("Anthropic"), "'Anthropic' is not"),
        ("verifier_vendor", json!("anthropic"), "share vendor"),
        ("pending_action", json!("deploy"), "'deploy' is not"),
        ("head_sha", json!(7), "must be str, got 7"),
        ("head_sha", json!(" "), "run.head_sha: ' ' is not"),
        ("override_sha", json!(""), "run.override_sha: '' is not"),
        ("base_sha", json!("\n"), "run.base_sha"),
        ("created_at", json!("yesterday"), "'yesterday' is not"),
        ("updated_at", json!("2026-12-18T10:00:00"), "is not an ISO"),
        (
            "run_id",
            json!("other-run"),
            "holds run 'other-run', not 'run0001'",
        ),
        ("run_id", json!("../x"), "run id '../x' must be"),
        ("block_reason", json!("red\0tier"), "a NUL byte"),
        ("work_item_id", json!("wi\0-1"), "run.work_item_id"),
        ("repo_id", json!(""), "run.repo_id"),
        ("spec_path", json!("  "), "run.spec_path must not be empty"),
        (
            "spec_sha256",
            json!(""),
            "run.spec_sha256 must not be empty",
        ),
        (
            "base_branch",
            json!(" "),
            "run.base_branch must not be empty",
        ),
        (
            "branch_name",
            json!(""),
            "run.branch_name must not be empty",
        ),
        (
            "clone_path",
            json!("\t"),
            "run.clone_path must not be empty",
        ),
    ] {
        refuses(&format!("/run/{field}"), bad, rule);
    }
}

#[test]
fn a_damaged_attempt_is_refused() {
    for (field, bad, rule) in [
        ("attempt_id", json!(2), "attempt 1 is not attempt 1"),
        ("run_id", json!("other"), "attempt 1 is not attempt 1"),
        ("role", json!("judge"), "attempts[0].role"),
        ("role", json!("verifier"), "is not the run's google"),
        ("status", json!("PASS"), "'PASS' is not"),
        (
            "status",
            json!("running"),
            "exactly when it has no finished_at",
        ),
        ("verdict", json!("MAYBE"), "'MAYBE' is not"),
        ("verdict", json!("PASS"), "has a verdict"),
        ("cost_usd", json!("free"), "must be float, got 'free'"),
        ("cost_usd", json!(-0.01), "a finite number >= 0"),
        ("duration_s", json!(-1), "a finite number >= 0"),
        ("duration_s", json!(true), "must be float, got True"),
        ("finished_at", json!("later"), "'later' is not"),
        (
            "finished_at",
            json!(null),
            "exactly when it has no finished_at",
        ),
        ("started_at", json!(""), "attempts[0].started_at"),
        (
            "vendor",
            json!("google"),
            "driver claude cannot run vendor google",
        ),
        ("model", json!(""), "model must not be empty"),
        ("model", json!("claude\0-opus"), "a NUL byte"),
        ("artifact_dir", json!(" "), "artifact_dir must not be empty"),
        ("head_sha", json!("\n"), "attempts[0].head_sha"),
    ] {
        refuses(&format!("/attempts/0/{field}"), bad, rule);
    }
    let mut second = status("run0001")["attempts"][1].clone();
    second["attempt_id"] = 3.into();
    let all = [
        &status("run0001")["attempts"][0],
        &status("run0001")["attempts"][1],
        &second,
    ]
    .map(Value::clone);
    refuses(
        "/attempts",
        json!(all),
        "attempt 3 is a second verdict on bbbb",
    );
}

#[test]
fn a_damaged_event_is_refused() {
    for (field, bad, rule) in [
        ("event_id", json!(5), "event_id must be 1, got 5"),
        ("event_id", json!(1.0), "must be int"),
        ("run_id", json!("run0002"), "belongs to run 'run0002'"),
        ("kind", json!("deploy"), "'deploy' is not"),
        ("to_state", json!("DONE"), "'DONE' is not"),
        (
            "detail",
            json!([]),
            "events[0].detail must be a JSON object",
        ),
        ("created_at", json!(1), "must be str, got 1"),
        ("head_sha", json!("a\0b"), "events[0].head_sha"),
        ("head_sha", json!(" "), "events[0].head_sha"),
    ] {
        refuses(&format!("/events/0/{field}"), bad, rule);
    }
}

#[test]
fn a_file_of_another_form_is_refused() {
    for (at, bad, rule) in [
        ("", json!([]), "must be a JSON object"),
        ("/format", json!(2), "not a format 1"),
        ("/format", json!(true), "not a format 1"),
        ("/format", json!(1.0), "not a format 1"),
        ("/run", json!([]), "run must be a JSON object"),
        ("/run", json!({"surprise": 1}), "unknown keys ['surprise']"),
        ("/attempts", json!({}), "attempts must be a JSON array"),
        (
            "/events",
            json!([{"event_id": 1}]),
            "events[0]: missing keys ['created_at', 'detail'",
        ),
    ] {
        refuses(at, bad, rule);
    }
    for part in ["/run", "/attempts/0", "/events/0"] {
        let mut more = status("run0001").pointer(part).unwrap().clone();
        more["surprise"] = 1.into();
        refuses(part, more, "missing keys [], unknown keys ['surprise']");
    }
    let whole = status("run0001").to_string();
    for (text, rule) in [
        ("", "corrupt JSON"),
        (
            r#"{"format": 1, "format": 1}"#,
            "corrupt JSON: duplicate key 'format'",
        ),
        (r#"{"format": NaN}"#, "corrupt JSON"),
        (
            &whole.replacen("\"cost_usd\":1,", "\"cost_usd\":1e999,", 1),
            "corrupt JSON",
        ),
        (
            &whole.replacen("\"cost_usd\":1,", "\"cost_usd\":-Infinity,", 1),
            "corrupt JSON",
        ),
        (
            &whole.replacen("\"events\"", "\"others\"", 1),
            "not a format 1",
        ),
        (
            &whole.replacen("\"format\":1", "\"format\":1,\"more\":1", 1),
            "not a format 1",
        ),
    ] {
        let (_folder, home) = new_home();
        write_status(&home, "run0001", text);
        let refused = read_runs(&home).unwrap_err();
        assert!(refused.to_string().contains(rule), "{refused}");
    }
}

#[test]
fn a_file_from_before_the_choice_of_one_vendor_did_not_choose_it() {
    let (_folder, home) = new_home();
    let mut doc = status("run0001");
    assert!(doc["run"].get("allow_same_vendor_verifier").is_none());
    write_status(&home, "run0001", &doc.to_string());
    assert!(!read_runs(&home).unwrap()[0].run.allow_same_vendor_verifier);
    for (chosen, expected) in [(json!(true), true), (json!(1), true), (json!(0), false)] {
        doc["run"]["allow_same_vendor_verifier"] = chosen;
        write_status(&home, "run0001", &doc.to_string());
        let found = &read_runs(&home).unwrap()[0].run;
        assert_eq!(found.allow_same_vendor_verifier, expected);
    }
    doc["run"]["allow_same_vendor_verifier"] = 2.into();
    write_status(&home, "run0001", &doc.to_string());
    read_runs(&home).unwrap_err();
}

#[test]
fn a_link_in_the_folder_of_the_runs_is_refused() {
    for name in ["runs", "runs/run9999", "runs/run9999/status.json"] {
        for leads_somewhere in [false, true] {
            let (folder, home) = new_home();
            let link = home.root().join(name);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            let target = folder.path().join("target");
            if leads_somewhere {
                fs::create_dir(&target).unwrap();
            }
            make_link(&target, &link);
            let refused = Ledger::open(home.clone()).unwrap_err();
            assert_eq!(
                refused.to_string(),
                format!("{} is a symlink; refusing to follow it", link.display())
            );
            assert!(!home.ledger().exists());
        }
    }
}

#[test]
fn a_folder_or_file_that_cannot_be_read_is_an_error() {
    let (_folder, home) = new_home();
    let path = write_status(&home, "run0001", &status("run0001").to_string());
    set_mode(&path, 0o000);
    let refused = read_runs(&home).unwrap_err().to_string();
    let start = format!("cannot read run run0001 at {}", path.display());
    assert!(refused.starts_with(&start), "{refused}");
    set_mode(&home.runs(), 0o000);
    let refused = read_runs(&home).unwrap_err().to_string();
    set_mode(&home.runs(), 0o700);
    let start = format!("cannot list runs in {}", home.runs().display());
    assert!(refused.starts_with(&start), "{refused}");
}
