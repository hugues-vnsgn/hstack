use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::os::fs::FsError;
use crate::store::{StoreError, file, rows};
use crate::types::{AttemptRecord, EventRecord, HstackHome, RunId, RunRecord};

/// A run as `status.json` holds it. Before the ledger, each run had such a file.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct JsonRun {
    pub(super) run: RunRecord,
    /// Numbered from 1 without a gap, as the events are.
    pub(super) attempts: Vec<AttemptRecord>,
    pub(super) events: Vec<EventRecord>,
}

/// Reads every `runs/<run id>/status.json`. Changes none of them, so an import can run twice.
///
/// # Errors
///
/// If a file is damaged. Then no run is imported.
pub(super) fn read_runs(home: &HstackHome) -> Result<Vec<JsonRun>, StoreError> {
    let runs = home.runs();
    file::refuse_link(&runs)?;
    if !runs.is_dir() {
        return Ok(Vec::new());
    }
    let failed = |source| StoreError::File {
        task: format!("cannot list runs in {}", runs.display()),
        source: FsError::new(&runs, source),
    };
    let mut found: Vec<RunId> = Vec::new();
    for entry in fs::read_dir(&runs).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        // Another program may keep files of its own here, such as `.DS_Store`.
        let Some(run_id) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        else {
            continue;
        };
        let status = entry.path().join("status.json");
        file::refuse_link(&entry.path())?;
        file::refuse_link(&status)?;
        if status.is_file() {
            found.push(run_id);
        }
    }
    let read = |run_id| read_run(&home.run(run_id).join("status.json"), run_id);
    found.iter().map(read).collect()
}

fn read_run(path: &Path, run_id: &RunId) -> Result<JsonRun, StoreError> {
    let place = path.display().to_string();
    let refused = |rule: String| Err(StoreError::Refused(format!("{place}: {rule}")));
    let mut parts = rows::object_in(file::read_json(path, &format!("run {run_id}"))?, &place)?;
    let known = ["format", "run", "attempts", "events"];
    if parts.len() != known.len()
        || known.iter().any(|name| !parts.contains_key(*name))
        || parts["format"].as_i64() != Some(1)
    {
        return refused("not a format 1 hStack status file".to_owned());
    }
    let mut part = |name: &str| parts.remove(name).unwrap_or_default();

    let place_of_run = format!("{place}: run");
    let mut run = rows::object_in(part("run"), &place_of_run)?;
    // The first versions knew no such choice.
    run.entry("allow_same_vendor_verifier")
        .or_insert(false.into());
    let run = rows::parse_run(run.into(), rows::RUN_COLUMNS_IN_JSON, &place_of_run)?;
    if run.run_id != *run_id {
        return refused(format!("holds run '{}', not '{run_id}'", run.run_id));
    }

    let mut attempts: Vec<AttemptRecord> = Vec::new();
    let mut judged = HashSet::new();
    for (number, raw) in (1..).zip(array_in(part("attempts"), &format!("{place}: attempts"))?) {
        let place = format!("{place}: attempts[{}]", number - 1);
        let attempt = rows::parse_attempt(raw, rows::ATTEMPT_COLUMNS_IN_JSON, &run, &place)?;
        if attempt.attempt_id != number || attempt.run_id != *run_id {
            return refused(format!(
                "attempt {number} is not attempt {number} of run {run_id}"
            ));
        }
        if attempt.verdict().is_some()
            && let Some(sha) = &attempt.head_sha
            && !judged.insert(sha.clone())
        {
            return refused(format!("attempt {number} is a second verdict on {sha}"));
        }
        attempts.push(attempt);
    }

    let mut events: Vec<EventRecord> = Vec::new();
    for (number, raw) in (1..).zip(array_in(part("events"), &format!("{place}: events"))?) {
        let place = format!("{place}: events[{}]", number - 1);
        let event = rows::parse_event(raw, &place)?;
        rows::check_event(&event, number, run_id, &place)?;
        events.push(event);
    }
    Ok(JsonRun {
        run,
        attempts,
        events,
    })
}

fn array_in(raw: Value, place: &str) -> Result<Vec<Value>, StoreError> {
    match raw {
        Value::Array(items) => Ok(items),
        _ => Err(StoreError::Refused(format!("{place} must be a JSON array"))),
    }
}

#[cfg(test)]
mod tests;
