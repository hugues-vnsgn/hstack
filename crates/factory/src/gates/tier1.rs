//! The Tier 1 loop and the text of its result, without starting programs.

use std::collections::HashSet;
use std::path::Path;

use crate::pystr::strip;
use crate::text::redact::{redact_command, redact_secrets};
use crate::types::{AllowedBaseFailure, Argv, CommandResult, Ended, Tier1Result};

use super::GateError;
use super::failed::parse_failed_test_files;
use super::paths::suffix_match;

const SUMMARY_TAIL_CHARS: usize = 2000;
const SUMMARY_MAX_FILES: usize = 10;
/// Stands for Python's `exit_code=None` while `timed_out=False`, which no process returns.
const NO_EXIT_CODE: i32 = i32::MIN;

fn is_npm_test(args: &[String]) -> bool {
    if args.first().map(String::as_str) == Some("test") {
        return true;
    }
    args.first().map(String::as_str) == Some("run")
        && args
            .get(1)
            .is_some_and(|word| word == "test" || word.starts_with("test:"))
}

pub fn allows_flake_rerun(command: &Argv, failed: &[String]) -> bool {
    if failed.is_empty() {
        return false;
    }
    let name = Path::new(command.program())
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let args = command.args();
    if matches!(name, "gradlew" | "gradle") {
        return failed
            .iter()
            .all(|path| suffix_match(path, "build/test-results/*/TEST-*.xml"));
    }
    (name == "npm" && is_npm_test(args))
        || (matches!(name, "tsx" | "node") && args.iter().any(|word| word == "--test"))
        || name == "pytest"
        || (name.starts_with("python")
            && args.first().map(String::as_str) == Some("-m")
            && args.get(1).map(String::as_str) == Some("pytest"))
}

fn describe(result: &CommandResult) -> String {
    let state = match result.end {
        Ended::TimedOut => "timed out".to_owned(),
        Ended::Exited(code) if code == NO_EXIT_CODE => "exit None".to_owned(),
        Ended::Exited(code) => format!("exit {code}"),
    };
    format!(
        "`{}`: {state} in {:.1}s",
        redact_command(&result.command),
        result.duration_s
    )
}

fn tail(output: &str) -> String {
    let redacted = redact_secrets(output);
    let trimmed = strip(&redacted);
    let count = trimmed.chars().count();
    if count <= SUMMARY_TAIL_CHARS {
        trimmed.to_owned()
    } else {
        trimmed.chars().skip(count - SUMMARY_TAIL_CHARS).collect()
    }
}

fn stream_tails(result: &CommandResult) -> String {
    let out = tail(&result.stdout);
    let err = tail(&result.stderr);
    let mut parts = Vec::new();
    if !out.is_empty() {
        parts.push(format!("end of stdout:\n{out}"));
    }
    if !err.is_empty() {
        parts.push(format!("end of stderr:\n{err}"));
    }
    if parts.is_empty() {
        "no output".to_owned()
    } else {
        parts.join("\n")
    }
}

fn listed(files: &[String]) -> String {
    let more = files.len() as isize - SUMMARY_MAX_FILES as isize;
    let first = files
        .iter()
        .take(SUMMARY_MAX_FILES)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if more > 0 {
        format!("{first} and {more} more")
    } else {
        first
    }
}

/// Runs the configured commands through `run`, retrying a known test command once when it
/// names the failed test files.
pub fn run_tier1_commands(
    commands: &[Argv],
    allowed_failures: &[Argv],
    checkout: &Path,
    mut run: impl FnMut(&Argv) -> Result<CommandResult, GateError>,
) -> Result<Tier1Result, GateError> {
    let mut results = Vec::new();
    let mut reruns: Vec<String> = Vec::new();
    let mut rerun_seen = HashSet::new();
    let mut lines = Vec::new();
    let mut allowed_output = Vec::new();
    let mut recorded_commands = Vec::new();
    let mut failed_commands = Vec::new();
    for command in commands {
        let recorded = redact_command(command);
        let result = run(command)?;
        recorded_commands.push(recorded.clone());
        results.push(result.clone());
        lines.push(describe(&result));
        if result.end == Ended::Exited(0) {
            continue;
        }
        if allowed_failures.contains(command) {
            let combined = format!("{}{}", result.stdout, result.stderr);
            let output_tail = tail(&combined);
            allowed_output.push(AllowedBaseFailure {
                command: recorded,
                output_tail: output_tail.clone(),
            });
            lines.push(format!("allowed base failure; output tail:\n{output_tail}"));
            continue;
        }
        let failed = if result.end == Ended::TimedOut {
            Vec::new()
        } else {
            parse_failed_test_files(&format!("{}{}", result.stdout, result.stderr), checkout)
        };
        let mut outcome = "no flake rerun possible";
        if allows_flake_rerun(command, &failed) {
            for file in &failed {
                if rerun_seen.insert(file.clone()) {
                    reruns.push(file.clone());
                }
            }
            let result = run(command)?;
            results.push(result.clone());
            lines.push(format!(
                "1x flake rerun after {} failed: {}",
                listed(&failed),
                describe(&result)
            ));
            if result.end == Ended::Exited(0) {
                continue;
            }
            outcome = "flake rerun failed";
            failed_commands.push(recorded);
            lines.push(format!("{outcome}\n{}", stream_tails(&result)));
            if result.end == Ended::TimedOut {
                break;
            }
            continue;
        }
        failed_commands.push(recorded);
        lines.push(format!("{outcome}\n{}", stream_tails(&result)));
        if result.end == Ended::TimedOut {
            break;
        }
    }
    let passed = failed_commands.is_empty();
    let mut head = format!("Tier 1 {}", if passed { "PASS" } else { "FAIL" });
    let mut notes = Vec::new();
    if passed && !reruns.is_empty() {
        notes.push(format!(
            "{} file(s) passed only on 1x flake rerun",
            reruns.len()
        ));
    }
    if !allowed_output.is_empty() {
        let count = allowed_output.len();
        let noun = if count == 1 { "failure" } else { "failures" };
        notes.push(format!("{count} allowed base {noun}"));
    }
    if !notes.is_empty() {
        head.push_str(&format!(" ({})", notes.join("; ")));
    }
    let mut summary_lines = vec![head];
    summary_lines.extend(lines.into_iter().map(|line| format!("- {line}")));
    let summary = redact_secrets(&summary_lines.join("\n"));
    Ok(Tier1Result {
        command_results: results,
        rerun_files: reruns,
        summary,
        allowed_failures: allowed_output,
        commands: recorded_commands,
        failed_commands,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(words: &[&str]) -> Argv {
        Argv::try_from(
            words
                .iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>(),
        )
        .expect("command has a program")
    }

    #[test]
    fn only_known_test_commands_may_rerun() {
        let failed = vec!["tests/a.test.ts".to_owned()];
        assert!(allows_flake_rerun(&command(&["pytest", "-q"]), &failed));
        assert!(allows_flake_rerun(
            &command(&["python3.13", "-m", "pytest", "tests"]),
            &failed
        ));
        assert!(allows_flake_rerun(
            &command(&["node", "--test", "tests/a.js"]),
            &failed
        ));
        assert!(allows_flake_rerun(
            &command(&["tsx", "--test", "tests/a.ts"]),
            &failed
        ));
        assert!(allows_flake_rerun(&command(&["npm", "test"]), &failed));
        assert!(allows_flake_rerun(
            &command(&["npm", "run", "test:unit"]),
            &failed
        ));
        assert!(!allows_flake_rerun(
            &command(&["npm", "run", "testing"]),
            &failed
        ));
        assert!(!allows_flake_rerun(
            &command(&["npm", "--silent", "test"]),
            &failed
        ));
        assert!(!allows_flake_rerun(
            &command(&["python3", "-X", "dev", "-m", "pytest"]),
            &failed
        ));
        assert!(!allows_flake_rerun(&command(&["pytest"]), &[]));
    }

    #[test]
    fn gradle_reruns_only_for_its_report_paths() {
        let command = command(&["gradlew", "test"]);
        assert!(allows_flake_rerun(
            &command,
            &["core/build/test-results/test/TEST-A.xml".to_owned()]
        ));
        assert!(allows_flake_rerun(
            &command,
            &[
                "build/test-results/test/TEST-a.xml".to_owned(),
                "core/build/test-results/testDebugUnitTest/TEST-b.xml".to_owned(),
            ]
        ));
        assert!(!allows_flake_rerun(
            &command,
            &["core/build/test-results/test/sub/TEST-a.xml".to_owned()]
        ));
        assert!(!allows_flake_rerun(
            &command,
            &[
                "core/build/test-results/test/TEST-a.xml".to_owned(),
                "README.md".to_owned()
            ]
        ));
    }
}
