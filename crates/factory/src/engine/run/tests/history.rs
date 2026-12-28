//! What a run finds in its events is what 0.3.1 finds in them, also in events that no version of
//! hStack writes.

use serde_json::{Value, json};

use crate::config::parse_work_item_spec;
use crate::engine::EngineError;
use crate::engine::run::history;
use crate::os::testing::{Recorded, ask_python};
use crate::types::{
    CommitId, Detail, EventKind, EventRecord, HoldoutPin, RunId, RunRecord, RunState, Timestamp,
    Vendor, WorkItemSpec,
};

const PYTHON: &str = "import json, sys
from dataclasses import asdict
from types import SimpleNamespace as Object
from factory import engine
given = json.load(open(json.loads(sys.argv[1])))
spec = Object(**{name: tuple(value) for name, value in given['spec'].items()})
def ask(call):
    try:
        return call()
    except engine.EngineError as error:
        return {'error': str(error)}
def answers(events, head):
    run = Object(**(given['run'] | {'head_sha': head}))
    store = Object(get_events=lambda run_id: events)
    store.list_runs = lambda: [run]
    clean = head or run.base_sha
    check = engine._last_head_tier1(store, run.run_id, clean)
    if check is not None:
        names = check[2] if isinstance(check[2], list) else []
        check = [*check[:2], names if all(isinstance(name, str) for name in names) else []]
    notes = next((event['detail'] for event in reversed(events)
        if event['kind'] == 'gate_result' and event['head_sha'] == clean
        and event['detail'].get('gate') == 'tier3'), {})
    return {
        'pins': ask(lambda: engine._holdout_pins(store, run.run_id, spec)),
        'base failures': ask(lambda: [asdict(failure)
            for failure in engine._load_baseline_failures(store, run, spec)]),
        'head check': check,
        'base passed': [engine._base_already_passed(store, run, *lists) for lists in given['lists']],
        'summary': engine._last_tier1_summary(store, run.run_id, clean),
        'cause': ask(lambda: engine._fix_round_cause(store, run.run_id)),
        'feedback': engine._last_failure_feedback(store, run) if head else None,
        'refused': list(engine._refused_tools(store, run)),
        'saved': engine._saved_edits(store, run),
        'findings': [asdict(finding) for finding in engine._findings_from_event(notes.get('findings'))],
        'unchecked': [asdict(rule) for rule in engine._unchecked_from_event(notes.get('unchecked'))],
        'proven': engine._holdout_proven(store, run, 'pin'),
    }
print(json.dumps([answers(*case) for case in given['cases']]))";

const SETS: [&str; 2] = ["greets", "it-s-loud"];

fn sha(digit: char) -> CommitId {
    digit.to_string().repeat(40).parse().unwrap()
}

fn spec() -> WorkItemSpec {
    let text = "---\nid: wi-1\nrepo: widgets\ntitle: Greet\nbase_branch: main\n\
                allowed_failing_base_commands: [lint]\nholdouts: [greets, it-s-loud]\n---\n\n\
                ## Acceptance Criteria\n\n- [ ] It greets.\n";
    parse_work_item_spec(
        text.as_bytes(),
        std::path::Path::new("/specs/wi-1.md"),
        None,
    )
    .unwrap()
}

fn run(head: Option<CommitId>, verifier: Vendor) -> RunRecord {
    let now = Timestamp::now();
    RunRecord {
        run_id: "run0001".parse().unwrap(),
        work_item_id: "wi-1".parse().unwrap(),
        repo_id: "widgets".parse().unwrap(),
        spec_path: "/specs/wi-1.md".to_owned(),
        spec_sha256: "c".repeat(64),
        base_branch: "main".to_owned(),
        base_sha: sha('a'),
        branch_name: "hstack/wi-1-run0001".to_owned(),
        clone_path: "/home/.hstack/work/run0001".to_owned(),
        head_sha: head,
        builder_vendor: Vendor::Anthropic,
        verifier_vendor: verifier,
        state: RunState::Executing,
        block_reason: None,
        pending_action: None,
        fix_rounds_used: 1,
        override_sha: None,
        pr_number: None,
        pr_url: None,
        created_at: now.clone(),
        updated_at: now,
        allow_same_vendor_verifier: false,
    }
}

fn detail(value: Value) -> Detail {
    match value {
        Value::Object(fields) => fields,
        other => panic!("{other} is no object"),
    }
}

/// Results of a gate on a commit, most of which no hStack wrote like this.
fn results() -> Vec<(char, Value)> {
    let finding = json!({"severity": "blocking", "path": "a.txt", "message": "no", "line": 3});
    let rule = json!({"rule": "Hide it.", "reason": "no source", "concerns": "secrets"});
    let with = |base: &Value, field: &str, value: Value| {
        let mut changed = base.clone();
        changed[field] = value;
        changed
    };
    let mut found = Vec::new();
    for commit in ['a', 'b'] {
        for passed in [
            json!(true),
            json!(false),
            json!(null),
            json!(1),
            json!("true"),
        ] {
            for gate in [
                "head_tier1",
                "baseline_tier1",
                "holdout",
                "holdout_reference",
            ] {
                found.push((
                    commit,
                    json!({"gate": gate, "passed": passed, "summary": "said\n```\nthis",
                        "commands": ["build", "lint"], "failed_commands": ["lint"],
                        "allowed_failures": [{"command": "lint", "output_tail": "red"}],
                        "set": "greets", "sha256": "pin"}),
                ));
            }
        }
        let red = json!({"gate": "head_tier1", "passed": false});
        let green = json!({"gate": "head_tier1", "passed": true});
        for summary in [
            json!(null),
            json!(""),
            json!(0),
            json!(7),
            json!(["a", 1.5]),
            json!({}),
            json!(true),
        ] {
            found.push((commit, with(&red, "summary", summary.clone())));
            found.push((commit, with(&green, "summary", summary)));
        }
        for failed in [json!(["lint", 4]), json!("lint"), json!([])] {
            found.push((commit, with(&red, "failed_commands", failed)));
        }
        let base = json!({"gate": "baseline_tier1", "passed": true});
        for commands in [
            json!(null),
            json!("lint"),
            json!(["lint", "lint", "build"]),
            json!([7, "build"]),
            json!([]),
        ] {
            let failures = json!([{"command": "lint"}]);
            let result = with(&base, "commands", commands);
            found.push((commit, with(&result, "allowed_failures", failures)));
        }
        for said in ["red", "still red"] {
            let failures = json!([{"command": "lint", "output_tail": said}]);
            found.push((commit, with(&base, "allowed_failures", failures)));
        }
        found.push((commit, with(&base, "allowed_failures", json!([]))));
        found.push((commit, with(&base, "allowed_failures", json!([7]))));
        found.push((commit, base));
        let review = json!({"gate": "tier3", "passed": false, "verdict": "FAIL", "reason": "bad"});
        found.push((commit, review.clone()));
        found.push((commit, with(&review, "verdict", json!("PASS"))));
        found.push((commit, with(&review, "verdict", json!(null))));
        found.push((commit, with(&review, "reason", json!(null))));
        for findings in [
            json!([finding, with(&finding, "line", json!(null))]),
            json!([with(&finding, "line", json!(true)), 7, null]),
            json!([
                with(&finding, "line", json!(1.5)),
                with(&finding, "path", json!(3))
            ]),
            json!({"severity": "blocking"}),
        ] {
            let review = with(&review, "findings", findings);
            let rules = json!([rule, with(&rule, "reason", json!(null)), "no rule"]);
            found.push((commit, with(&review, "unchecked", rules)));
            found.push((commit, review));
        }
        found.push((
            commit,
            json!({"gate": "builder", "refused_tools": ["Bash", "Write"]}),
        ));
        found.push((commit, json!({"gate": "builder", "refused_tools": []})));
        for saved in [
            json!({}),
            json!({"commit": null}),
            json!({"commit": "d00d"}),
        ] {
            let mut saved = with(&saved, "gate", json!("unfinished_work"));
            found.push((commit, saved.clone()));
            saved["passed"] = json!(false);
            found.push((commit, saved));
        }
        found.push((commit, json!({"gate": "no gate of today", "passed": false})));
        found.push((commit, json!({"passed": false})));
    }
    found
}

/// The first event of a run, with what it says about the hidden test sets.
fn beginnings() -> Vec<Value> {
    vec![
        json!({}),
        json!({"holdouts": null}),
        json!({"holdouts": "greets"}),
        json!({"holdouts": {"greets": "1"}}),
        json!({"holdouts": {"greets": "1", "other": "2"}}),
        json!({"holdouts": {"greets": "1", "it-s-loud": "2", "other": "3"}}),
        json!({"holdouts": {"it-s-loud": "2", "greets": "1"}}),
        json!({"holdouts": {"greets": 1, "it-s-loud": null}}),
        json!({"fix_round": 1, "failure": "Tier 1 is red"}),
        json!({"fix_round": 2, "failure": null}),
        json!({"fix_round": 2}),
    ]
}

fn cases() -> Vec<(Vec<EventRecord>, Option<CommitId>)> {
    let event = |kind, commit: Option<char>, to: Option<RunState>, fields: &Value| EventRecord {
        event_id: 1,
        run_id: RunId::random(),
        kind,
        head_sha: commit.map(sha),
        from_state: None,
        to_state: to,
        detail: detail(fields.clone()),
        created_at: Timestamp::now(),
    };
    let gate = |(commit, fields): &(char, Value)| {
        event(EventKind::GateResult, Some(*commit), None, fields)
    };
    let mut cases = vec![(Vec::new(), None), (Vec::new(), Some(sha('b')))];
    let results = results();
    for (at, result) in results.iter().enumerate() {
        // Each stands alone, and after and before another one.
        let other = &results[(at * 37 + 11) % results.len()];
        for events in [vec![result], vec![result, other], vec![other, result]] {
            let events: Vec<EventRecord> = events.into_iter().map(gate).collect();
            cases.push((events.clone(), Some(sha('b'))));
            cases.push((events, None));
        }
        let mut other_kind = gate(result);
        other_kind.kind = EventKind::SafeOutputDone;
        cases.push((vec![other_kind], Some(sha('b'))));
    }
    // Of two results of the same gate that differ in one thing, the later one counts.
    for pair in results.windows(2) {
        let events: Vec<EventRecord> = pair.iter().map(gate).collect();
        cases.push((events, Some(sha('b'))));
    }
    let begun = Some(RunState::BaselineChecking);
    let beginnings = beginnings();
    for (at, fields) in beginnings.iter().enumerate() {
        let other = &beginnings[(at + 1) % beginnings.len()];
        let first = event(EventKind::Transition, None, begun, fields);
        let again = event(EventKind::Transition, None, begun, other);
        let later = event(
            EventKind::Transition,
            None,
            Some(RunState::Executing),
            other,
        );
        cases.push((vec![first.clone()], None));
        cases.push((vec![first.clone(), again], None));
        cases.push((vec![first, later], None));
    }
    cases
}

fn asked<T>(result: Result<T, EngineError>, shown: impl FnOnce(T) -> Value) -> Value {
    match result {
        Ok(value) => shown(value),
        Err(error) => json!({"error": error.to_string()}),
    }
}

fn answer(events: &[EventRecord], run: &RunRecord, lists: &[[Vec<String>; 2]]) -> Value {
    let (spec, clean) = (spec(), run.clean_sha());
    let pins = |pins: Vec<HoldoutPin>| {
        let pins = pins
            .into_iter()
            .map(|pin| (pin.name.to_string(), pin.sha256.into()));
        Value::Object(pins.collect())
    };
    let check = history::last_head_check(events, clean);
    let notes = history::last_review_notes(events, clean);
    let pin = HoldoutPin {
        name: "greets".parse().unwrap(),
        sha256: "pin".to_owned(),
    };
    let base_passed: Vec<bool> = lists
        .iter()
        .map(|[needed, configured]| {
            history::base_already_passed(events, &run.base_sha, needed, configured)
        })
        .collect();
    json!({
        "pins": asked(history::holdout_pins(events, run, &spec), pins),
        "base failures": asked(history::baseline_failures(events, run, &spec), |found| json!(found)),
        "head check": check.map(|check| json!([check.passed, check.summary, check.failed_commands])),
        "base passed": base_passed,
        "summary": history::last_tier1_summary(events, clean),
        "cause": asked(history::fix_round_cause(events, run), Value::String),
        "feedback": history::last_failure_feedback(events, run),
        "refused": history::refused_tools(events, run.head_sha.as_ref()),
        "saved": history::saved_edits(events, run),
        "findings": notes.findings,
        "unchecked": notes.unchecked,
        "proven": history::proves_set(events, &run.base_sha, &pin),
    })
}

/// Each answer once, and for each case the number of its answer.
fn distinct(answers: &[Value]) -> Value {
    let mut known: Vec<&Value> = Vec::new();
    let mut number_of = |answer| {
        let number = known.iter().position(|known| *known == answer);
        number.unwrap_or_else(|| {
            known.push(answer);
            known.len() - 1
        })
    };
    let cases: Vec<usize> = answers.iter().map(&mut number_of).collect();
    json!({"answers": known, "cases": cases})
}

#[test]
fn the_state_from_the_events_is_that_of_0_3_1() {
    let texts = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    let lists: Vec<[Vec<String>; 2]> = [
        (["lint"].as_slice(), ["build", "lint", "tests"].as_slice()),
        (&["build"], &["build", "lint"]),
        (&["lint"], &["lint", "build", "lint"]),
        (&["build", "lint", "tests"], &["build", "lint", "tests"]),
        (&[], &["build"]),
    ]
    .map(|(needed, configured)| [texts(needed), texts(configured)])
    .into();
    let cases = cases();
    let recorded = Recorded::of("history");
    for verifier in [Vendor::Google, Vendor::Anthropic] {
        let review = run(None, verifier).review();
        let ask = || {
            let given: Vec<Value> = cases
                .iter()
                .map(|(events, head)| json!([events, head]))
                .collect();
            // One argument would be too long.
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("given.json");
            let given = json!({
                "run": {"run_id": "run0001", "base_sha": sha('a'), "review": review,
                    "repo_id": "widgets"},
                "spec": {"holdouts": SETS, "allowed_failing_base_commands": [["lint"]]},
                "lists": lists,
                "cases": given,
            });
            std::fs::write(&file, given.to_string()).unwrap();
            distinct(ask_python(PYTHON, &json!(file)).as_array().unwrap())
        };
        let answers: Vec<Value> = cases
            .iter()
            .map(|(events, head)| answer(events, &run(head.clone(), verifier), &lists))
            .collect();
        recorded.check(&format!("{verifier}"), &distinct(&answers), ask);
    }
}

/// 0.3.1 takes any word for a severity or a concern, and any whole number for a line. Here a
/// finding that no hStack can have written is left out.
#[test]
fn a_finding_that_no_hstack_wrote_is_left_out() {
    let finding = |severity: &str, line: Value| json!({"severity": severity, "path": "a.txt", "message": "no", "line": line});
    let event = EventRecord {
        event_id: 1,
        run_id: RunId::random(),
        kind: EventKind::GateResult,
        head_sha: Some(sha('b')),
        from_state: None,
        to_state: None,
        detail: detail(json!({
            "gate": "tier3", "verdict": "FAIL",
            "findings": [
                finding("dreadful", json!(1)),
                finding("blocking", json!(u64::MAX)),
                finding("blocking", json!(2)),
            ],
            "unchecked": [{"rule": "a", "reason": "b", "concerns": "the weather"}],
        })),
        created_at: Timestamp::now(),
    };
    let notes = history::last_review_notes(&[event], &sha('b'));
    assert_eq!(notes.findings.len(), 1);
    assert_eq!(notes.findings[0].line, Some(2));
    assert!(notes.unchecked.is_empty());
}
