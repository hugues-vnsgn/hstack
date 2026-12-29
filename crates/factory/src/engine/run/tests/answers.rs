//! What `claude` and `agy` say goes a long way: from their output through the real drivers to the
//! ledger, the next brief and the pull request. Here a stand-in for both tools says odd things.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::drivers::tests::{stand_in, usage};
use crate::drivers::{
    BuilderDriver, BuilderRequest, DriverError, VerifierDriver, VerifierRequest, WorkerDriver,
    WorkerTools, make_builder_driver, make_verifier_driver,
};
use crate::engine::Workers;
use crate::engine::run::tests::rig::{APP, BAD, File, GOOD, HALF, Item, Repo, Rig};
use crate::engine::run::tests::workers::a_design;
use crate::engine::run_work_item;
use crate::git::testing::write;
use crate::os::cage::CLAUDE_LOGIN;
use crate::os::testing::make_link;
use crate::types::{
    AttemptRole, BuilderResult, DesignResult, DriverName, RunRecord, RunState, Vendor,
    VerifierResult,
};

/// What a tool writes at one start, and the file that a builder changes before.
#[derive(Clone, Default)]
struct Said {
    edit: Option<File>,
    stdout: String,
    stderr: Vec<u8>,
    exit: i32,
}

/// A real driver whose tool says what the test planned.
struct Tool<Driver> {
    driver: Driver,
    plan: RefCell<VecDeque<Said>>,
}

impl<Driver> Tool<Driver> {
    fn start<T>(
        &self,
        cwd: &Path,
        attempt: &Path,
        run: impl FnOnce(&Driver) -> Result<T, DriverError>,
    ) -> Result<T, DriverError> {
        let said = self.plan.borrow_mut().pop_front().expect("a planned start");
        if let Some((path, text)) = said.edit {
            write(cwd, path, text);
        }
        let stage = attempt.join("tmp/stage");
        for (name, content) in [
            ("usage.stdout", usage(0.5, 0.5).into_bytes()),
            ("run.stdout", said.stdout.into_bytes()),
            ("run.stderr", said.stderr),
            ("run.exit", said.exit.to_string().into_bytes()),
        ] {
            write(&stage, name, content);
        }
        let done = run(&self.driver);
        // What the test wrote there is no trace that hStack left.
        fs::remove_dir_all(stage).unwrap();
        done
    }
}

impl WorkerDriver for Tool<Box<dyn BuilderDriver>> {
    fn driver_name(&self) -> DriverName {
        self.driver.driver_name()
    }

    fn vendor(&self) -> Vendor {
        self.driver.vendor()
    }
}

impl BuilderDriver for Tool<Box<dyn BuilderDriver>> {
    fn run_builder(&self, request: &BuilderRequest<'_>) -> Result<BuilderResult, DriverError> {
        self.start(request.cwd, request.artifact_dir, |driver| {
            driver.run_builder(request)
        })
    }

    fn run_design(&self, request: &BuilderRequest<'_>) -> Result<DesignResult, DriverError> {
        self.start(request.cwd, request.artifact_dir, |driver| {
            driver.run_design(request)
        })
    }
}

impl WorkerDriver for Tool<Box<dyn VerifierDriver>> {
    fn driver_name(&self) -> DriverName {
        self.driver.driver_name()
    }

    fn vendor(&self) -> Vendor {
        self.driver.vendor()
    }
}

impl VerifierDriver for Tool<Box<dyn VerifierDriver>> {
    fn run_verifier(&self, request: &VerifierRequest<'_>) -> Result<VerifierResult, DriverError> {
        self.start(request.cwd, request.artifact_dir, |driver| {
            driver.run_verifier(request)
        })
    }
}

/// Runs the work item with `claude` or `agy` as the builder and `agy` as the verifier.
fn run(rig: &Rig, built_by: DriverName, builds: &[Said], reviews: &[Said]) -> RunRecord {
    rig.configure(&Repo {
        builder: (built_by, "claude-opus-5-5"),
        ..Repo::default()
    });
    for tool in ["claude", "agy"] {
        let link = rig.toolchain().join(tool);
        if !link.exists() {
            make_link(stand_in(), &link);
        }
    }
    let user_home = rig.root.join("user");
    write(&user_home, ".claude.json", "{}");
    write(
        &user_home,
        ".gemini/antigravity-cli/antigravity-oauth-token",
        "{}",
    );
    let tools = WorkerTools {
        toolchain: rig.toolchain(),
        user_home,
        claude_login: CLAUDE_LOGIN,
    };
    let builder = make_builder_driver(built_by, Vendor::Anthropic, tools.clone()).unwrap();
    let verifier = make_verifier_driver(DriverName::Agy, Vendor::Google, tools).unwrap();
    let design = json!({"structured_output": a_design()});
    let design = judged(match built_by {
        DriverName::Claude => claude_says(design),
        DriverName::Agy => agy_says(design),
    });
    let workers = Workers {
        builder: Some(&Tool {
            driver: builder,
            plan: RefCell::new([&[design], builds].concat().into()),
        }),
        verifier: Some(&Tool {
            driver: verifier,
            plan: RefCell::new(reviews.to_vec().into()),
        }),
    };
    run_work_item(
        &rig.home,
        &rig.spec(&Item {
            design: true,
            ..Item::default()
        }),
        workers,
    )
    .unwrap()
}

/// The result of a `claude` that did its work, with other fields.
fn claude_says(more: Value) -> String {
    let mut event = json!({"type": "result", "subtype": "success", "result": "ok"});
    let more = more.as_object().unwrap().clone();
    event.as_object_mut().unwrap().extend(more);
    event.to_string()
}

fn agy_says(more: Value) -> String {
    let init = json!({"expanded_commands": [{"name": "plan", "type": "system"}]});
    let mut result = json!({"status": "SUCCESS"});
    let more = more.as_object().unwrap().clone();
    result.as_object_mut().unwrap().extend(more);
    let events = [
        json!({"event": "init", "init": init}),
        json!({"event": "result", "result": result}),
    ];
    events.map(|event| event.to_string()).join("\n")
}

fn verdict(verdict: &str, findings: Value) -> String {
    let answer = json!({"verdict": verdict, "findings": findings, "unchecked": []});
    agy_says(json!({"structured_output": answer}))
}

/// A tool that changed the app and said nothing odd.
fn did(built_by: DriverName, file: File) -> Said {
    let stdout = match built_by {
        DriverName::Claude => claude_says(json!({})),
        DriverName::Agy => agy_says(json!({})),
    };
    Said {
        edit: Some(file),
        stdout,
        ..Said::default()
    }
}

fn judged(stdout: String) -> Said {
    Said {
        stdout,
        ..Said::default()
    }
}

/// JSON with `<NUL>` and `<HALF>`, which is half an emoji, by their names. Rust has no text with
/// such a half, so no value can hold one before it is JSON.
fn odd_json(json: &str) -> String {
    json.replace("<NUL>", "\\u0000")
        .replace("<HALF>", "\\ud83d")
}

/// A worker writes bytes, and half an emoji is no character in UTF-8.
fn odd_bytes(text: &str) -> Vec<u8> {
    text.replace("<NUL>", "\0").replace("<HALF>", "\0").into()
}

/// The last brief of a builder, as the attempt keeps it.
fn last_brief(rig: &Rig, run: &RunRecord) -> String {
    let attempts = rig.attempts(run);
    let mut builders = attempts
        .iter()
        .filter(|attempt| attempt.role == AttemptRole::Builder);
    let last = builders.next_back().unwrap();
    fs::read_to_string(Path::new(&last.artifact_dir).join("brief.md")).unwrap()
}

const BOTH: [DriverName; 2] = [DriverName::Claude, DriverName::Agy];
const ODD: &str = "half <HALF>, whole \u{1f389}";
const KEPT: &str = "half \u{fffd}, whole \u{1f389}";

/// What a tool says with a secret beside an odd character, how the reason ends then, and what must
/// not be readable anywhere.
const ODD_SECRETS: [(&str, &str, &[&str]); 5] = [
    (
        "HOME=/Users/x<NUL>PASSWORD=hunter2secretvalue<NUL>API_KEY=abcd1234efgh<NUL>PATH=/tools",
        "HOME=/Users/x\u{fffd}PASSWORD=[REDACTED]",
        &["hunter2secretvalue", "abcd1234efgh"],
    ),
    (
        concat!("dump x<NUL>ghp", "_odd0123456789 end"),
        "dump x\u{fffd}[REDACTED] end",
        &["odd0123456789"],
    ),
    (
        concat!("dump x<HALF>ghp", "_odd0123456789 end"),
        "dump x\u{fffd}[REDACTED] end",
        &["odd0123456789"],
    ),
    (
        concat!("dump ghp", "_odd<NUL>0123<HALF>456789 end"),
        "[REDACTED]",
        &["odd0123456789", "456789"],
    ),
    ("x PASS<NUL>WORD=hunter2secret", "[REDACTED]", &["hunter2"]),
];

#[test]
fn a_failed_worker_with_odd_characters_ends_the_run_with_a_readable_reason() {
    let Some(rig) = Rig::new() else { return };
    let stderr = Said {
        stderr: odd_bytes("bad<NUL>byte"),
        exit: 2,
        ..Said::default()
    };
    let claude = odd_json(&claude_says(json!({"is_error": true, "result": ODD})));
    let agy = Said {
        stdout: odd_json(&agy_says(json!({"status": "ERROR", "error": ODD}))),
        exit: 2,
        ..Said::default()
    };
    for (built_by, said, reason) in [
        (
            DriverName::Claude,
            stderr.clone(),
            "claude exited 2 without one result object: bad\u{fffd}byte".to_owned(),
        ),
        (
            DriverName::Claude,
            judged(claude),
            format!("claude failed (exit 0, subtype success): {KEPT}"),
        ),
        (
            DriverName::Agy,
            stderr.clone(),
            "agy exited 2 without JSON: bad\u{fffd}byte".to_owned(),
        ),
        (
            DriverName::Agy,
            agy.clone(),
            format!("agy exited 2: {KEPT}"),
        ),
    ] {
        let run = run(&rig, built_by, &[said], &[]);
        assert_eq!(run.state, RunState::FailedWorker);
        assert_eq!(run.block_reason, Some(format!("builder failed: {reason}")));
    }
    for (said, reason) in [
        (
            stderr,
            "agy exited 2 without JSON: bad\u{fffd}byte".to_owned(),
        ),
        (agy, format!("agy exited 2: {KEPT}")),
    ] {
        let good = did(DriverName::Claude, GOOD);
        let run = run(&rig, DriverName::Claude, &[good], &[said]);
        assert_eq!(run.state, RunState::BlockedVerifierUnavailable);
        assert_eq!(run.block_reason, Some(format!("verifier failed: {reason}")));
    }
}

#[test]
fn a_review_that_only_almost_says_pass_never_verifies_the_run() {
    let Some(rig) = Rig::new() else { return };
    let pass = json!({"verdict": "PASS", "findings": [], "unchecked": []});
    let not_a_verdict =
        |shown: &str| format!("malformed verdict: verdict '{shown}' is not PASS or FAIL");
    for (said, reason) in [
        (
            verdict("PA<NUL>SS", json!([])),
            not_a_verdict("PA\u{fffd}SS"),
        ),
        (
            verdict("PASS<HALF>", json!([])),
            not_a_verdict("PASS\u{fffd}"),
        ),
        (
            agy_says(json!({"status": "SUCCESS<NUL>", "structured_output": pass})),
            "agy reported status 'SUCCESS\u{fffd}'".to_owned(),
        ),
        (
            agy_says(json!({"structured_output": pass})).replace("\"plan\"", "\"plan<NUL>\""),
            "agy did not activate plan mode".to_owned(),
        ),
        (
            agy_says(json!({"structured_output": {"findings": [], "unchecked": []}})),
            "malformed verdict: structured_output keys are ['findings', 'unchecked'], not verdict, \
             findings and unchecked"
                .to_owned(),
        ),
        (
            agy_says(json!({"structured_output": null})),
            "malformed verdict: structured_output is not an object".to_owned(),
        ),
    ] {
        let good = did(DriverName::Claude, GOOD);
        let run = run(
            &rig,
            DriverName::Claude,
            &[good],
            &[judged(odd_json(&said))],
        );
        assert_eq!(run.state, RunState::BlockedVerifierUnavailable);
        assert_eq!(run.block_reason, Some(format!("verifier failed: {reason}")));
        assert_eq!(rig.draft(&run), None);
    }
}

#[test]
fn a_secret_beside_an_odd_character_stays_masked_if_a_builder_fails() {
    let Some(rig) = Rig::new() else { return };
    for built_by in BOTH {
        for (said, shown, secrets) in ODD_SECRETS {
            let in_json = match built_by {
                DriverName::Claude => judged(odd_json(&claude_says(
                    json!({"is_error": true, "result": said, "session_id": said}),
                ))),
                DriverName::Agy => Said {
                    stdout: odd_json(&agy_says(
                        json!({"status": "ERROR", "error": said, "session_id": said}),
                    )),
                    exit: 2,
                    ..Said::default()
                },
            };
            let in_stderr = Said {
                stderr: odd_bytes(said),
                exit: 2,
                ..Said::default()
            };
            for said in [in_json, in_stderr] {
                let run = run(&rig, built_by, &[said], &[]);
                assert_eq!(run.state, RunState::FailedWorker);
                let reason = run.block_reason.unwrap();
                assert!(reason.ends_with(shown), "{reason}");
            }
            for secret in secrets {
                assert!(rig.traces(secret).is_empty(), "{:?}", rig.traces(secret));
            }
        }
    }
}

#[test]
fn an_odd_finding_reaches_the_fix_round_without_its_secret() {
    let Some(rig) = Rig::new() else { return };
    for built_by in BOTH {
        let mut findings = vec![json!({
            "severity": "blocking", "path": APP, "line": 1, "message": format!("nul <NUL>byte, {ODD}")
        })];
        findings.extend(ODD_SECRETS.map(|(said, _, _)| {
            json!({"severity": "blocking", "path": APP, "message": "no", "rule": said})
        }));
        findings.extend(ODD_SECRETS.map(|(said, _, _)| {
            json!({"severity": "blocking", "path": said, "line": 1, "message": format!("see {said}")})
        }));
        let fail = verdict("FAIL", json!(findings));
        let pass = fail
            .replace("FAIL", "PASS")
            .replace("blocking", "non-blocking");
        let builds = [did(built_by, HALF), did(built_by, GOOD)];
        let reviews = [fail, pass].map(|said| judged(odd_json(&said)));
        let run = run(&rig, built_by, &builds, &reviews);
        assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));
        let brief = last_brief(&rig, &run);
        let finding = format!("[blocking] `src/app.txt:1` nul \u{fffd}byte, {KEPT}");
        assert!(brief.contains(&finding), "{brief}");
        for (_, shown, secrets) in ODD_SECRETS {
            assert!(brief.contains(shown), "{shown}: {brief}");
            for secret in secrets {
                assert!(rig.traces(secret).is_empty(), "{:?}", rig.traces(secret));
            }
        }
    }
}

/// Lets the check of the repo run this script once the app is broken.
fn check_prints(rig: &Rig, script: &str) {
    let check = format!("grep -q BROKEN src/app.txt || exit 0\n{script}\nexit 1\n");
    rig.push_upstream(("check.sh", &check));
}

#[test]
fn odd_tier1_output_reaches_the_fix_round_readable_and_without_its_secret() {
    let Some(rig) = Rig::new() else { return };
    let secret = concat!("ghp", "_tier10123456789");
    for (script, shown) in [
        (
            format!("printf 'boom \\0 here, x\\0{secret}'"),
            "boom \u{fffd} here, x\u{fffd}[REDACTED]",
        ),
        (
            r"printf 'field \223password\224: is required\nFAILED tests/test_app.py::test_greeting\n'"
                .to_owned(),
            "FAILED tests/test_app.py::test_greeting",
        ),
        (
            r"printf 'FAILED tests/a\0b.py::test_one\n'".to_owned(),
            "FAILED tests/a\u{fffd}b.py::test_one",
        ),
        // A report in an encoding that nobody knows is no report.
        (
            "mkdir -p app/build/test-results/test
echo '<?xml version=\"1.0\" encoding=\"nope-8\"?><testsuite/>' \
> app/build/test-results/test/TEST-Greeting.xml
echo '* What went wrong:'
echo \"Execution failed for task ':app:test'.\"
echo '> There were failing tests.'"
                .to_owned(),
            "> There were failing tests.",
        ),
    ] {
        check_prints(&rig, &script);
        for built_by in BOTH {
            let builds = [did(built_by, BAD), did(built_by, GOOD)];
            let run = run(&rig, built_by, &builds, &[judged(verdict("PASS", json!([])))]);
            assert_eq!((run.state, run.fix_rounds_used), (RunState::Verified, 1));
            let brief = last_brief(&rig, &run);
            assert!(brief.contains(shown), "{brief}");
        }
    }
    // The clone of the builder has the script itself.
    let clones = rig.home.root().join("work");
    let mut traces = rig.traces("tier10123456789");
    traces.retain(|path| !path.starts_with(&clones));
    assert!(traces.is_empty(), "{traces:?}");
}
