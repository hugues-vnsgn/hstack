//! From the bytes that a tool wrote to the result. The cases in `tests/parity` begin with the text,
//! where each odd character is already replaced.

use super::*;
use crate::drivers::answer::{Output, builder_result, tail, verifier_result};
use crate::os::process::Exit;
use crate::os::testing::ask_python;
use crate::types::Ended;

/// Who wrote it, the code at the end, and what went to both outputs.
type Case = (&'static str, i32, Vec<u8>, Vec<u8>);

const ANSWERS_OF_PYTHON: &str = "import json, os, sys, tempfile
from dataclasses import asdict
from pathlib import Path
from factory import drivers
run_process, attempt = drivers._run_process, Path('/attempt')
def answer(asked, code, *written):
    with tempfile.TemporaryDirectory() as folder:
        for name, content in zip(('out', 'err'), written):
            Path(folder, name).write_bytes(bytes(content))
        done = run_process(['sh', '-c', f'cat out; cat err >&2; exit {code}'],
            cwd=Path(folder), env=dict(os.environ), timeout_s=60)
    said = (done.code, done.stdout, done.stderr, 1.5)
    if asked == 'agy quota':
        drivers._run_process = lambda *_, **__: done
        quota = drivers.check_agy_quota('gemini-4-neon', binary='agy', env={'TMPDIR': '.'})
        return [quota.check, quota.reason]
    result = {
        'claude builder': lambda: drivers._classify_claude(*said, attempt),
        'claude verifier': lambda: drivers._classify_claude_review(drivers._Exit(*said), attempt),
        'agy builder': lambda: drivers._classify_agy_builder(*said, attempt),
        'agy verifier': lambda: drivers._classify_agy(*said, attempt),
    }[asked]()
    return asdict(result) | {'artifact_dir': '/attempt'}
print(json.dumps([answer(*case) for case in json.loads(sys.argv[1])]))";

fn answer((asked, code, stdout, stderr): &Case) -> Value {
    let output = Output::from(Exit {
        end: Ended::Exited(*code),
        stdout: stdout.clone(),
        stderr: stderr.clone(),
        duration: Duration::from_millis(1_500),
    });
    let folder = Path::new("/attempt");
    match *asked {
        "claude builder" => json!(builder_result(DriverName::Claude, &output, folder)),
        "claude verifier" => json!(verifier_result(DriverName::Claude, &output, folder)),
        "agy builder" => json!(builder_result(DriverName::Agy, &output, folder)),
        "agy verifier" => json!(verifier_result(DriverName::Agy, &output, folder)),
        _ => match read_quota("gemini-4-neon", output.end, &output.stdout) {
            AgyQuota::Left => json!(["ok", ""]),
            AgyQuota::Exhausted(limits) => json!(["exhausted", limits]),
            AgyQuota::Unreadable(why) => json!(["unreadable", why]),
        },
    }
}

/// Each result, after a comparison with that of Python in `tests/recorded/answers`.
fn answers(test: &str, cases: &[Case]) -> Vec<Value> {
    let recorded = Recorded::of(&format!("answers/{test}"));
    let expected = recorded
        .is_new
        .then(|| ask_python(ANSWERS_OF_PYTHON, &json!(cases)));
    let answers: Vec<Value> = cases.iter().map(answer).collect();
    let plain = |answer| with_names(answer, &[(SECRET, "$SECRET")]);
    for (at, (case, answer)) in cases.iter().zip(&answers).enumerate() {
        let (asked, code, stdout, stderr) = case;
        let [stdout, stderr] = [stdout, stderr].map(|said| String::from_utf8_lossy(said));
        let about = format!("{asked} {code}\n{stdout}\n{stderr}");
        recorded.check(&about, &plain(answer), || {
            plain(&expected.as_ref().unwrap()[at])
        });
    }
    answers
}

/// The same bytes from each builder and verifier.
fn by_all(code: i32, stdout: &[u8], stderr: &[u8]) -> [Case; 4] {
    [
        "claude builder",
        "claude verifier",
        "agy builder",
        "agy verifier",
    ]
    .map(|asked| (asked, code, stdout.to_vec(), stderr.to_vec()))
}

fn reason(answer: &Value) -> &str {
    answer["reason"].as_str().unwrap()
}

/// What `claude` writes after a failure. `said` is a part of its JSON, as it is.
fn claude_failure(said: &str) -> Vec<u8> {
    let answer = claude_result(json!({"is_error": true, "result": "HERE"}));
    answer.replace("HERE", said).into()
}

fn agy_failure(said: &str) -> Vec<u8> {
    let answer = agy_result(&json!(null)).replace("SUCCESS", "ERROR");
    answer
        .replace(
            "\"num_turns\"",
            &format!("\"error\":\"{said}\",\"num_turns\""),
        )
        .into()
}

#[test]
fn a_reason_shows_where_an_odd_character_was() {
    let shown = "nul \u{fffd}byte, half \u{fffd}, whole \u{1f389}";
    let odd = r"nul \u0000byte, half \ud83d, whole \ud83c\udf89";
    let halves = r"\uD83d\ud83c\uDF89\udf89 \udc00\ud800";
    let escaped = r"\\u0000 \\ud83d \\\u0000 \\\\u0000 \u00 \uD83";
    let mut cases = Vec::from(by_all(2, b"", "nul \0byte, whole \u{1f389}".as_bytes()));
    cases.extend(by_all(2, b"caf\xe9 \xf0\x9f\x8e \0", b"\xff\xed\xa0\x80\0"));
    cases.push(("claude builder", 0, claude_failure(odd), Vec::new()));
    cases.push(("agy builder", 2, agy_failure(odd), Vec::new()));
    for said in [
        halves,
        escaped,
        "a raw \0 one",
        r"\\u0000 \\\u0000 \\\\u0000",
    ] {
        cases.push(("claude builder", 0, claude_failure(said), Vec::new()));
        cases.push(("agy verifier", 0, agy_failure(said), Vec::new()));
    }
    // Such a character does not take the mask from the secret around it.
    let split = SECRET.replace("abc", r"\u0000abc");
    cases.push(("claude builder", 0, claude_failure(&split), Vec::new()));

    let answers = answers("odd_characters_in_a_reason", &cases);
    let reasons: Vec<&str> = answers.iter().map(reason).collect();
    let nul = "nul \u{fffd}byte, whole \u{1f389}";
    assert_eq!(
        reasons[0],
        format!("claude exited 2 without one result object: {nul}")
    );
    assert_eq!(reasons[3], format!("agy exited 2 without JSON: {nul}"));
    assert_eq!(
        reasons[8],
        format!("claude failed (exit 0, subtype success): {shown}")
    );
    assert_eq!(reasons[9], format!("agy exited 2: {shown}"));
    assert!(reasons[10].ends_with("\u{fffd}\u{1f389}\u{fffd} \u{fffd}\u{fffd}"));
    assert!(
        reasons[16].ends_with(r": \u0000 \� \\u0000"),
        "{}",
        reasons[16]
    );
    assert!(reasons.last().unwrap().ends_with(": [REDACTED]"));
}

#[test]
fn an_odd_character_spoils_a_fixed_word_but_not_a_free_text() {
    let nothing = Vec::new;
    let finding = json!({"severity": "non-blocking", "path": "src/\0a.ts", "line": 12,
        "message": "HERE"});
    let judged =
        |verdict: &str| json!({"verdict": verdict, "findings": [finding.clone()], "unchecked": []});
    let odd = |text: String| Vec::from(text.replace("HERE", r"half \ud83d, whole \ud83c\udf89"));
    let denied = json!([{"tool_name": "Ba\0sh", "action": "run\0_command",
        "tool_input": {"file_path": "aHERE.txt"}}, "Wri\0te", {"what": format!("x\0{SECRET}")}]);
    let claude = |more: Value| odd(claude_result(more));
    let agy = |answer: Value| odd(agy_result(&answer));
    let agy_denied = agy_result(&pass()).replace(
        "\"denied_actions\":[]",
        &format!("\"denied_actions\":{denied}"),
    );
    let mut cases = vec![
        (
            "claude builder",
            0,
            claude(json!({"session_id": "sess\0-1", "permission_denials": denied})),
            nothing(),
        ),
        (
            "claude verifier",
            0,
            claude(json!({"structured_output": judged("PASS")})),
            nothing(),
        ),
        ("agy verifier", 0, agy(judged("FAIL")), nothing()),
        ("agy builder", 0, odd(agy_denied.clone()), nothing()),
        ("agy verifier", 0, odd(agy_denied), nothing()),
    ];
    let good = cases.len();
    for (word, spoiled) in [
        ("PASS", r"PA\u0000SS"),
        ("PASS", r"PASS\ud83d"),
        ("PASS", "PASS\0"),
        ("non-blocking", r"non-blocking\u0000"),
        ("\"verdict\"", r#""verdict\u0000""#),
        ("\"unchecked\"", r#""unchecked":[],"verdict\u0000""#),
    ] {
        let spoil = |text: Vec<u8>| {
            let text = String::from_utf8(text).unwrap();
            assert!(text.contains(word));
            text.replacen(word, spoiled, 1).into_bytes()
        };
        cases.push((
            "claude verifier",
            0,
            spoil(claude(json!({"structured_output": judged("PASS")}))),
            nothing(),
        ));
        cases.push(("agy verifier", 0, spoil(agy(judged("PASS"))), nothing()));
    }
    let agy_spoiled =
        |word: &str, spoiled: &str| agy_result(&pass()).replacen(word, spoiled, 1).into_bytes();
    cases.push((
        "agy verifier",
        0,
        agy_spoiled("SUCCESS", r"SUCCESS\u0000"),
        nothing(),
    ));
    cases.push((
        "agy verifier",
        0,
        agy_spoiled("\"plan\"", r#""plan\u0000""#),
        nothing(),
    ));
    cases.push((
        "claude verifier",
        0,
        claude(json!({"type": "result\0", "structured_output": pass()})),
        nothing(),
    ));

    let answers = answers("odd_characters_in_an_answer", &cases);
    assert_eq!(answers[0]["status"], "done");
    assert_eq!(answers[0]["session_id"], "sess\u{fffd}-1");
    assert_eq!(
        answers[0]["denials"][0],
        "Ba\u{fffd}sh ahalf \u{fffd}, whole \u{1f389}.txt"
    );
    for (at, verdict) in [(1, "PASS"), (2, "FAIL")] {
        assert_eq!(answers[at]["verdict"], verdict);
        assert_eq!(answers[at]["findings"][0]["path"], "src/\u{fffd}a.ts");
    }
    assert_eq!(answers[4]["status"], "denied");
    for answer in &answers[good..] {
        assert_eq!(answer["status"], "failed", "{answer}");
        assert_eq!(answer["verdict"], Value::Null);
    }
}

#[test]
fn a_quota_is_only_used_up_if_the_tool_says_so() {
    let mut cases = Vec::new();
    // A name of a file is no message, and a run that ended well has no trouble with its quota.
    let not_said = [
        "open src/rate_limit",
        "open rate_limit.ts",
        "open rate_limit-test.py",
        "x-rate-limit",
        "myrate limit",
        "5rate limit",
        "a quota",
    ];
    let said = [
        "rate limit",
        "hit the rate limit.",
        "'rate_limits' are 5",
        "Usage Limit",
        "RATE L\u{130}M\u{131}T",
        "u\u{17f}age limit",
        "src/rate_limit.ts: rate limit",
        "rate_limit. Then",
        "too many requests",
    ];
    for text in not_said.into_iter().chain(said) {
        cases.extend(by_all(1, b"", text.as_bytes()));
    }
    cases.extend(by_all(0, b"", b"rate limit"));
    let answers = answers("quota_words", &cases);
    let is_quota = |answer: &Value| answer["status"] == "blocked";
    let (not_said, rest) = answers.split_at(4 * not_said.len());
    let (said, ended_well) = rest.split_at(4 * said.len());
    assert!(!not_said.iter().any(is_quota) && said.iter().all(is_quota));
    assert_eq!(
        ended_well.iter().map(is_quota).collect::<Vec<_>>(),
        [false, false, true, true]
    );

    let odd = r#"{"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini\ud83d-5h","remaining_fraction":0,"reset_time":"at \u0000"}]}]}}}"#;
    let quota: Case = ("agy quota", 0, odd.into(), Vec::new());
    assert_eq!(
        self::answers("quota_bucket", &[quota])[0][1],
        "gemini\u{fffd}-5h at 0%, resets at \u{fffd}"
    );
}

/// The conversation with the newest event is the one that the owner can open again.
#[test]
fn an_agy_without_an_id_in_its_result_has_that_of_its_newest_event() {
    let events = [
        json!({"event": "init", "conversation_id": "first"}),
        json!({"event": "step", "conversation_id": "", "session_id": "second"}),
        json!({"event": "step", "conversation_id": 7}),
        json!({"event": "result", "result": {"status": "SUCCESS"}}),
    ];
    let said = events.map(|event| format!("{event}\n")).concat();
    let answers = answers("newest_id", &[("agy builder", 0, said.into(), Vec::new())]);
    assert_eq!(answers[0]["session_id"], "second");
}

#[test]
fn an_event_can_come_in_two_parts_that_are_cut_anywhere() {
    let event = json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "name": "Read", "input": {"file_path": "src/\u{e9}\u{1f389}.py"}}]}});
    let event = format!("{event}\n");
    for at in 0..event.len() {
        let (start, end) = event.as_bytes().split_at(at);
        let mut activity = Activity::default();
        assert_eq!(activity.read(start), None);
        assert_eq!(activity.read(end), Some("Read src/\u{e9}\u{1f389}.py"));
    }
}

#[test]
fn a_reason_ends_with_the_last_words_of_a_tool() {
    let long = "\u{e9}".repeat(299);
    let texts = [
        String::new(),
        " \n\t\n".to_owned(),
        " a \t b \r\n\n c\u{1c}d\u{85}e\u{2028}f\u{a0}g\0h ".to_owned(),
        format!("ab{long}"),
        format!("{SECRET} {long}"),
        format!("{}{long}", &SECRET[..30]),
        "password=\"two\nlines here\" was refused".to_owned(),
        format!("field \0password\0: x\n{SECRET}\nlast"),
    ];
    let script = "import json, sys
from factory.drivers import _tail
print(json.dumps([_tail(text) for text in json.loads(sys.argv[1])]))";
    let shown: Vec<String> = texts.iter().map(|text| tail(text)).collect();
    let ask = || ask_python(script, &json!(texts));
    Recorded::of("answers/tails").check("the tails", &json!(shown), ask);
    assert_eq!(shown[2], "a b c d e f g\u{fffd}h");
    assert_eq!(shown[3], format!("b{long}"));
}
