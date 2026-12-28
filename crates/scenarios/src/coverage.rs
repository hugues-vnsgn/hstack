//! Prints which commands, states, transitions, event kinds and pending actions the golden answers
//! reached, out of all that `factory/types.py` and `factory/cli.py` name.
//!
//! It ends with exit 1 if something is not reached and has no reason in `UNREACHED`, or if a
//! reason there is out of date.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::Value;

/// What no scenario reaches, as (kind, name, reason).
const UNREACHED: &[(&str, &str, &str)] = &[];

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
    let factory = scenarios
        .parent()
        .and_then(Path::parent)
        .context("the crate lies in crates/")?
        .join("factory");
    let read = |name: &str| {
        let path = factory.join(name);
        std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))
    };
    let mut names = all_names(&read("types.py")?, &read("cli.py")?)?;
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

fn all_names(types: &str, cli: &str) -> Result<Names> {
    let mut names = Names::new();
    let mut add = |kind: &'static str, pattern: &str, text: &str| -> Result<()> {
        let found = capture(pattern, text)?;
        ensure!(!found.is_empty(), "found no {kind}");
        names.extend(
            found
                .into_iter()
                .map(|name| ((kind, name), BTreeSet::new())),
        );
        Ok(())
    };
    add("command", r#"commands\.add_parser\(\s*"([a-z-]+)""#, cli)?;
    let states = r#"(?m)^    [A-Z_0-9]+ = "([A-Z_0-9]+)"$"#;
    add("state", states, section(types, "class RunState", "\n\n\n")?)?;
    let quoted = r#""([a-z_]+)""#;
    add("event kind", quoted, section(types, "EventKind = ", "\n]")?)?;
    let actions = section(types, "PendingAction = ", "\n")?;
    add("pending action", quoted, actions)?;

    let moves = section(types, "VALID_TRANSITIONS:", "\n)\n")?;
    let each = Regex::new(r"(?s)_S\.([A-Z_0-9]+): frozenset\((.*?)\)")?;
    for found in each.captures_iter(moves) {
        for to in capture(r"_S\.([A-Z_0-9]+)", &found[2])? {
            names.insert(
                ("transition", format!("{} -> {to}", &found[1])),
                BTreeSet::new(),
            );
        }
    }
    Ok(names)
}

fn capture(pattern: &str, text: &str) -> Result<Vec<String>> {
    let pattern = Regex::new(pattern)?;
    let found = pattern.captures_iter(text).map(|one| one[1].to_owned());
    Ok(found.collect())
}

fn section<'a>(text: &'a str, start: &str, end: &str) -> Result<&'a str> {
    let from = text.find(start).with_context(|| format!("no {start:?}"))?;
    let rest = &text[from..];
    let to = rest
        .find(end)
        .with_context(|| format!("no end of {start:?}"))?;
    Ok(&rest[..to])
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
