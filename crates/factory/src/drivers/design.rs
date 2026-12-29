//! What a builder's model answers in the step `design`.

use std::path::Path;

use serde_json::{Value, json};

use crate::drivers::DriverError;
use crate::drivers::answer::{Object, has_exactly, word};
use crate::drivers::attempt::Attempt;
use crate::os::fs::FolderState;
use crate::text::redact::redact_secrets;
use crate::types::{
    BuilderEnd, BuilderResult, Design, DesignResult, DriverName, FileChange, PlannedFile,
    PlannedTest,
};

/// The form that a builder must give its design, as JSON Schema. [`read_design`] checks it again,
/// because a tool can ignore it.
pub(super) fn design_schema() -> Value {
    let changes: Vec<&str> = FileChange::ALL.iter().map(|word| word.as_str()).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["files", "data", "tests", "risks"],
        "properties": {
            "files": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["path", "change", "why"],
                    "properties": {
                        "path": {"type": "string"},
                        "change": {"type": "string", "enum": changes},
                        "why": {"type": "string"},
                    },
                },
            },
            "data": {"type": "string"},
            "tests": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["path", "proves"],
                    "properties": {
                        "path": {"type": "string"},
                        "proves": {"type": "string"},
                    },
                },
            },
            "risks": {"type": "string"},
        },
    })
}

/// Reads a design in exactly the asked form, from an answer or from the ledger.
///
/// # Errors
///
/// What is wrong with every other form. The text repeats nothing of the answer.
pub fn read_design(answer: &Value) -> Result<Design, String> {
    let fields = answer.as_object().ok_or("it is no JSON object")?;
    if !has_exactly(fields, &["files", "data", "tests", "risks"]) {
        return Err("it does not have files, data, tests and risks only".to_owned());
    }
    Ok(Design {
        files: items(fields, "files", planned_file)?,
        data: text(&fields["data"]).ok_or("data is no text")?,
        tests: items(fields, "tests", planned_test)?,
        risks: text(&fields["risks"]).ok_or("risks is no text")?,
    })
}

fn items<T>(
    fields: &Object,
    name: &str,
    read: impl Fn(&Value) -> Result<T, &'static str>,
) -> Result<Vec<T>, String> {
    let items = fields[name]
        .as_array()
        .ok_or_else(|| format!("{name} is no list"))?;
    let read = |(at, item)| read(item).map_err(|problem| format!("{name}[{at}] {problem}"));
    items.iter().enumerate().map(read).collect()
}

fn planned_file(item: &Value) -> Result<PlannedFile, &'static str> {
    let fields = item
        .as_object()
        .filter(|fields| has_exactly(fields, &["path", "change", "why"]))
        .ok_or("does not have path, change and why only")?;
    Ok(PlannedFile {
        path: text(&fields["path"]).ok_or("has a path that is no text")?,
        change: word(&fields["change"]).ok_or("has a change that is not add, edit or delete")?,
        why: text(&fields["why"]).ok_or("has a why that is no text")?,
    })
}

fn planned_test(item: &Value) -> Result<PlannedTest, &'static str> {
    let fields = item
        .as_object()
        .filter(|fields| has_exactly(fields, &["path", "proves"]))
        .ok_or("does not have path and proves only")?;
    Ok(PlannedTest {
        path: text(&fields["path"]).ok_or("has a path that is no text")?,
        proves: text(&fields["proves"]).ok_or("has a proves that is no text")?,
    })
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// Lets a worker make a design, and saves the result. A worker that wrote to its folder has failed,
/// whatever it says.
pub(super) fn design_in(
    cwd: &Path,
    attempt: &mut Attempt<'_>,
    work: impl FnOnce(&mut Attempt<'_>) -> Result<DesignResult, DriverError>,
) -> Result<DesignResult, DriverError> {
    let before = attempt.or_reason(FolderState::of(cwd).map_err(DriverError::from))?;
    let result = match before {
        Err(reason) => no_design(attempt.builder_result(BuilderEnd::Failed, &reason)),
        Ok(before) => {
            let mut result = work(attempt)?;
            let changed = match FolderState::of(cwd) {
                Ok(after) => before.changed_in(&after).join(", "),
                Err(error) => error.to_string(),
            };
            if !changed.is_empty() {
                let reason = format!("unexpected write while making a design: {changed}");
                result.worker.end = BuilderEnd::Failed;
                result.worker.reason = redact_secrets(&reason);
                result.design = None;
            }
            result
        }
    };
    attempt.save(&result)?;
    Ok(result)
}

/// The result of a worker that gave no answer.
pub(super) fn no_design(worker: BuilderResult) -> DesignResult {
    DesignResult {
        worker,
        design: None,
    }
}

/// The result of a worker that is done. `answer` is `null` if it gave none.
pub(super) fn done(driver: DriverName, mut worker: BuilderResult, answer: &Value) -> DesignResult {
    let (reason, design) = match read_design(answer) {
        Ok(design) => (
            format!("{driver} gave a design"),
            Some(without_secrets(design)),
        ),
        Err(_) if answer.is_null() && !worker.denials.is_empty() => {
            let denied = worker.denials.join(", ");
            (format!("{driver} gave no design, denied: {denied}"), None)
        }
        Err(_) if answer.is_null() => (format!("{driver} gave no design"), None),
        Err(problem) => (format!("malformed design: {problem}"), None),
    };
    worker.reason = redact_secrets(&reason);
    DesignResult { worker, design }
}

fn without_secrets(design: Design) -> Design {
    let hide = |text: String| redact_secrets(&text);
    Design {
        files: design
            .files
            .into_iter()
            .map(|file| PlannedFile {
                path: hide(file.path),
                change: file.change,
                why: hide(file.why),
            })
            .collect(),
        data: hide(design.data),
        tests: design
            .tests
            .into_iter()
            .map(|test| PlannedTest {
                path: hide(test.path),
                proves: hide(test.proves),
            })
            .collect(),
        risks: hide(design.risks),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_design() -> Value {
        json!({
            "files": [
                {"path": "src/a.rs", "change": "edit", "why": "it greets"},
                {"path": "src/b.rs", "change": "delete", "why": "it did"},
            ],
            "data": "none",
            "tests": [{"path": "tests/a.rs", "proves": "the greeting"}],
            "risks": "none",
        })
    }

    #[test]
    fn a_design_reads_back_from_its_own_json() {
        let design = read_design(&a_design()).unwrap();
        assert_eq!(serde_json::to_value(&design).unwrap(), a_design());
    }

    #[test]
    fn every_other_form_is_refused() {
        for (at, value, problem) in [
            ("", json!([a_design()]), "it is no JSON object"),
            (
                "",
                json!({}),
                "it does not have files, data, tests and risks only",
            ),
            (
                "/notes",
                json!("x"),
                "it does not have files, data, tests and risks only",
            ),
            ("/files", json!({}), "files is no list"),
            ("/tests", json!(null), "tests is no list"),
            ("/data", json!(["none"]), "data is no text"),
            ("/risks", json!(null), "risks is no text"),
            (
                "/files/1",
                json!(["src/a.rs", "add", "x"]),
                "files[1] does not have path, change and why only",
            ),
            (
                "/files/1/line",
                json!(1),
                "files[1] does not have path, change and why only",
            ),
            (
                "/files/1/path",
                json!(7),
                "files[1] has a path that is no text",
            ),
            (
                "/files/1/change",
                json!("rename"),
                "files[1] has a change that is not add, edit or delete",
            ),
            (
                "/files/0/change",
                json!({"add": null}),
                "files[0] has a change that is not add, edit or delete",
            ),
            (
                "/files/0/why",
                json!(null),
                "files[0] has a why that is no text",
            ),
            (
                "/tests/0/line",
                json!(1),
                "tests[0] does not have path and proves only",
            ),
            (
                "/tests/0/path",
                json!([]),
                "tests[0] has a path that is no text",
            ),
            (
                "/tests/0/proves",
                json!(true),
                "tests[0] has a proves that is no text",
            ),
        ] {
            let mut answer = a_design();
            match at.rsplit_once('/') {
                None => answer = value,
                Some((object, _)) if answer.pointer(at).is_none() => {
                    answer.pointer_mut(object).unwrap()[at.rsplit('/').next().unwrap()] = value;
                }
                Some(_) => *answer.pointer_mut(at).unwrap() = value,
            }
            assert_eq!(read_design(&answer).unwrap_err(), problem, "{answer}");
        }
    }
}
