//! Asks the code that reads the answers of `claude` and `agy` each case that the Python factory has
//! answered. See `tests/parity`.

use std::path::Path;
use std::time::Duration;

use hstack_factory::drivers::answer::{Output, builder_result, verifier_result};
use hstack_factory::drivers::{Activity, AgyQuota, read_quota};
use hstack_factory::os::process::Exit;
use hstack_factory::types::{DriverName, Ended};
use serde_json::{Value, json};
use support::{arg, arg_str, bytes_of};

mod support;

fn end(args: &Value) -> Ended {
    match arg(args, "code") {
        Value::Null => Ended::TimedOut,
        code => Ended::Exited(
            i32::try_from(code.as_i64().expect("a code is a whole number"))
                .expect("a code has at most 32 bits"),
        ),
    }
}

fn output(args: &Value) -> Output {
    Output {
        end: end(args),
        stdout: arg_str(args, "stdout").to_owned(),
        stderr: arg_str(args, "stderr").to_owned(),
        duration_s: arg(args, "duration_s")
            .as_f64()
            .expect("a duration is a number"),
    }
}

/// The result as `result.json` holds it, without the folder.
fn shown(result: impl serde::Serialize) -> Value {
    let mut result = serde_json::to_value(result).expect("a result is JSON");
    let folder = result
        .as_object_mut()
        .expect("a result has fields")
        .shift_remove("artifact_dir");
    assert_eq!(folder, Some(json!("/attempt")));
    result
}

fn quota(args: &Value) -> Value {
    let (check, reason) = match read_quota(
        arg_str(args, "model_id"),
        end(args),
        arg_str(args, "stdout"),
    ) {
        AgyQuota::Left => ("ok", String::new()),
        AgyQuota::Exhausted(limits) => ("exhausted", limits),
        AgyQuota::Unreadable(reason) => ("unreadable", reason),
    };
    json!({"check": check, "reason": reason})
}

fn activity(args: &Value) -> Value {
    let mut activity = Activity::default();
    let chunks = arg(args, "chunks").as_array().expect("chunks are a list");
    chunks
        .iter()
        .map(|chunk| json!(activity.read(&bytes_of(chunk))))
        .collect()
}

fn worker_output(args: &Value) -> Value {
    let output = Output::from(Exit {
        end: Ended::Exited(0),
        stdout: bytes_of(arg(args, "stdout")),
        stderr: bytes_of(arg(args, "stderr")),
        duration: Duration::ZERO,
    });
    json!({"stdout": output.stdout, "stderr": output.stderr})
}

fn answer(call: &str, args: &Value) -> Result<Value, String> {
    let folder = Path::new("/attempt");
    Ok(match call {
        "claude_builder" => shown(builder_result(DriverName::Claude, &output(args), folder)),
        "claude_verifier" => shown(verifier_result(DriverName::Claude, &output(args), folder)),
        "agy_builder" => shown(builder_result(DriverName::Agy, &output(args), folder)),
        "agy_verifier" => shown(verifier_result(DriverName::Agy, &output(args), folder)),
        "agy_quota" => quota(args),
        "activity" => activity(args),
        "worker_output" => worker_output(args),
        call => return Err(format!("unknown call {call}")),
    })
}

/// Each has `NaN`, `Infinity` or a number with 400 digits in it, which is the fifth difference of
/// `differences.md`. Rust takes such an answer for broken, and gives no verdict.
const NUMBERS_OUTSIDE_OF_JSON: [&str; 12] = [
    "builder-claude-invalid-cost-and-turns-are-dropped",
    "builder-claude-invalid-cost-and-turns-are-dropped-3",
    "builder-claude-review-reports-its-cost-and-drops-a-bad-one-4",
    "builder-claude-review-reports-its-cost-and-drops-a-bad-one-6",
    "verifier-claude-review-reports-its-cost-and-drops-a-bad-one-4",
    "verifier-claude-review-reports-its-cost-and-drops-a-bad-one-6",
    "edge-builder-cost-no-json",
    "edge-verifier-cost-no-json",
    "edge-builder-cost-no-json-2",
    "edge-verifier-cost-no-json-2",
    "edge-builder-cost-no-json-3",
    "edge-verifier-cost-no-json-3",
];

/// The answer says that it took 100000000000000000000 turns, which no number of 64 bits holds. So
/// Rust gives none.
const MORE_TURNS_THAN_64_BITS: &str = "edge-builder-num-turns-7";

/// `allowed` are the cases whose answer may differ. Each must still differ.
fn compare(area: &str, cases: usize, allowed: &[&str]) {
    let (report, _lock) = support::run_area(area, allowed, &answer, &|_, _| None);
    assert_eq!(report.total, cases, "{area}");
    assert_eq!(report.allowed, allowed.len(), "{area}");
    report.assert_clean(area);
}

#[test]
fn claude_answers_are_read_as_python_reads_them() {
    let mut allowed = NUMBERS_OUTSIDE_OF_JSON.to_vec();
    allowed.push(MORE_TURNS_THAN_64_BITS);
    compare("claude_stream", 360, &allowed);
}

#[test]
fn agy_answers_are_read_as_python_reads_them() {
    compare("agy_stream", 291, &[]);
}

#[test]
fn the_quota_of_agy_is_read_as_python_reads_it() {
    // The fifth difference too: the same check with another class of error in its text.
    let allowed = ["agy-unreadable-quota-proceeds-3", "edge-fraction-nan"];
    compare("agy_quota", 62, &allowed);
}

#[test]
fn the_last_tool_of_a_worker_is_the_one_that_python_finds() {
    compare("activity", 41, &[]);
}

#[test]
fn the_output_of_a_worker_becomes_the_text_that_python_makes_of_it() {
    compare("worker_output", 10, &[]);
}
