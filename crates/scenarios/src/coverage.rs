//! Prints which commands, states, transitions, event kinds and pending actions the golden answers
//! reached, out of all that the factory knows.
//!
//! It ends with exit 1 if something is not reached and has no reason in `UNREACHED`, or if a
//! reason there is out of date.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result};
use hstack_factory::cli::command_names;
use hstack_factory::types::{EventKind, PendingAction, RunState};
use serde_json::Value;

/// What no scenario reaches, as (kind, name, reason).
const UNREACHED: &[(&str, &str, &str)] = &[];

/// The moves that only a run in its first step makes, so `RunState::next` does not name them.
const OF_A_FIRST_STEP: [(RunState, RunState); 3] = [
    (RunState::Executing, RunState::Executing),
    (RunState::DiffGate, RunState::Executing),
    (RunState::DiffGate, RunState::BlockedCircuitBreaker),
];

const KINDS: [&str; 5] = [
    "command",
    "state",
    "transition",
    "event kind",
    "pending action",
];

/// The names of each kind, and for a reached name the scenarios that reach it.
type Names = BTreeMap<(&'static str, String), BTreeSet<String>>;

fn main() -> ExitCode {
    match report() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("scenario-coverage: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn report() -> Result<bool> {
    let scenarios = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut names = all_names();
    let mut answers = 0;
    for entry in std::fs::read_dir(scenarios.join("golden"))? {
        let path = entry?.path();
        let scenario = path.file_stem().unwrap_or_default().to_string_lossy();
        let answer = serde_json::from_slice(&std::fs::read(&path)?)?;
        for name in reached(&answer) {
            let found = names
                .get_mut(&name)
                .with_context(|| format!("{scenario} reached the unknown {} {}", name.0, name.1))?;
            found.insert(scenario.to_string());
        }
        answers += 1;
    }
    println!("{answers} golden answers\n");
    Ok(print(&names))
}

fn print(names: &Names) -> bool {
    let mut problems = Vec::new();
    for kind in KINDS {
        let of_kind: Vec<_> = names
            .iter()
            .filter(|((known, _), _)| *known == kind)
            .collect();
        let count = of_kind.iter().filter(|(_, by)| !by.is_empty()).count();
        println!("{kind}: {count} of {} reached", of_kind.len());
        for ((_, name), by) in of_kind {
            let reason = UNREACHED
                .iter()
                .find(|(known, unreached, _)| *known == kind && unreached == name)
                .map(|(_, _, reason)| *reason);
            match (by.first(), reason) {
                (Some(first), None) => println!("  {name:<58} {:>3}  {first}", by.len()),
                (None, Some(reason)) => println!("  {name:<58}   -  not reached: {reason}"),
                (None, None) => problems.push(format!("no scenario reaches the {kind} {name}")),
                (Some(first), Some(_)) => {
                    problems.push(format!(
                        "{first} reaches the {kind} {name}, so drop its reason"
                    ));
                }
            }
        }
        println!();
    }
    for (kind, name, _) in UNREACHED {
        if !names.contains_key(&(*kind, (*name).to_owned())) {
            problems.push(format!("there is no {kind} {name}, so drop its reason"));
        }
    }
    problems.iter().for_each(|text| eprintln!("{text}"));
    problems.is_empty()
}

fn all_names() -> Names {
    let states = RunState::ALL.iter();
    let transitions = states.clone().flat_map(|from| {
        let next = from.next().iter();
        next.map(move |to| (*from, *to))
    });
    let transitions = transitions
        .chain(OF_A_FIRST_STEP)
        .map(|(from, to)| ("transition", format!("{from} -> {to}")));
    let kinds = EventKind::ALL.iter();
    let actions = PendingAction::ALL.iter();
    let commands = command_names().into_iter();
    commands
        .map(|name| ("command", name))
        .chain(states.map(|state| ("state", state.to_string())))
        .chain(transitions)
        .chain(kinds.map(|kind| ("event kind", kind.to_string())))
        .chain(actions.map(|action| ("pending action", action.to_string())))
        .map(|name| (name, BTreeSet::new()))
        .collect()
}

fn reached(answer: &Value) -> Vec<(&'static str, String)> {
    let items = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let mut found = Vec::new();
    for step in items(&answer["steps"]) {
        // A usage error says nothing about the command that it names.
        let args = items(&step["args"]);
        let mut words = args.iter().filter_map(Value::as_str);
        while let Some(word) = words.next().filter(|_| step["exit"] != 2) {
            if word == "--home" {
                words.next();
            } else {
                found.push(("command", word.to_owned()));
                break;
            }
        }
    }
    for run in items(&answer["runs"]) {
        for event in items(&run["events"]) {
            let text = |key: &str| event[key].as_str().map(str::to_owned);
            found.extend(text("kind").map(|kind| ("event kind", kind)));
            if event["kind"] == "safe_output_intent" {
                let action = event["detail"]["action"].as_str().map(str::to_owned);
                found.extend(action.map(|action| ("pending action", action)));
            }
            if let (Some(from), Some(to)) = (text("from_state"), text("to_state")) {
                found.push(("transition", format!("{from} -> {to}")));
            }
            found.extend(text("from_state").map(|state| ("state", state)));
            found.extend(text("to_state").map(|state| ("state", state)));
        }
    }
    found
}
