//! Python's answers about `gh`, with a script in the place of `gh`.

use std::fs;
use std::path::Path;
use std::process::Command;

use hstack_factory::forge;
use serde_json::{Value, json};

mod support;

/// Notes what it was asked in `call`, and answers with the files beside it.
const GH: &str = r#"
here=${0%/*}
{ printf '%s\n' "${GH_TOKEN-none}" "$@"; } > "$here/call"
cat "$here/stdout"
cat "$here/stderr" >&2
exit "$(cat "$here/exit")"
"#;

/// Makes a toolchain folder in which `gh` gives one answer.
fn toolchain_with(answer: &Value, root: &Path) -> tempfile::TempDir {
    let folder = tempfile::tempdir_in(root).expect("make a toolchain folder");
    let part = |name: &str| answer.get(name).map(support::bytes_of).unwrap_or_default();
    let code = answer.get("exit").and_then(Value::as_i64).unwrap_or(0);
    let shell = ["", "bin", "sh"].join("/");
    for (name, data) in [
        ("stdout", part("stdout")),
        ("stderr", part("stderr")),
        ("exit", code.to_string().into_bytes()),
        ("gh", format!("#!{shell}{GH}").into_bytes()),
    ] {
        fs::write(folder.path().join(name), data).expect("write a file of the stand-in");
    }
    let made = Command::new("chmod")
        .arg("+x")
        .arg(folder.path().join("gh"))
        .status();
    assert!(made.expect("start chmod").success());
    folder
}

fn call_of(toolchain: &Path) -> Option<Value> {
    let call = fs::read_to_string(toolchain.join("call")).ok()?;
    let mut lines = call.lines();
    let token = lines.next().filter(|token| *token != "none");
    Some(json!({"args": lines.collect::<Vec<_>>(), "token": token}))
}

fn dispatch(call: &str, args: &Value, root: &Path) -> Result<Value, String> {
    assert_eq!(call, "forge_token");
    let account = support::arg_str(args, "account");
    let answers = support::arg(args, "gh").as_array().expect("gh is a list");
    let toolchain = toolchain_with(answers.first().unwrap_or(&Value::Null), root);
    let token = forge::read_token(account, toolchain.path());
    let asked = json!({"args": ["auth", "token", "--user", account], "token": null});
    let expected = (!answers.is_empty()).then_some(asked);
    assert_eq!(call_of(toolchain.path()), expected);
    match token {
        Ok(token) => Ok(Value::String(token.expose().to_owned())),
        Err(error) => Err(error.to_string()),
    }
}

/// The cases of the calls that have no body yet, and the one in which `gh` takes two minutes. A
/// test of `forge::github` has a quicker one.
fn cases_to_skip() -> Vec<String> {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parity/cases/gh_pr.jsonl");
    let cases = fs::read_to_string(cases).expect("read cases");
    let cases = cases
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("a case is JSON"));
    cases
        .filter(|case| {
            case["call"] != "forge_token" || case["with"]["gh"][0].get("timed_out").is_some()
        })
        .map(|case| case["id"].as_str().expect("a case has an id").to_owned())
        .collect()
}

#[test]
fn forge_token() {
    let skipped = cases_to_skip();
    let skipped: Vec<(&str, &str)> = skipped.iter().map(|id| (id.as_str(), "")).collect();
    // The environment of the cases names a temporary folder that does not exist.
    let root = tempfile::tempdir().expect("make a temporary folder");
    let ask = |call: &str, args: &Value| dispatch(call, args, root.path());
    let (report, _lock) =
        support::run_area_with_skips("gh_pr", &[], &[], &skipped, &ask, &|_, _| None);
    eprintln!("{}", report.summary("gh_pr"));
    assert!(report.total - report.skipped > 20);
    report.assert_clean("gh_pr");
}
