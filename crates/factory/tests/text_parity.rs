//! Asks the hiding code each case that the Python factory has answered. See `tests/parity`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hstack_factory::text::private_paths::PathHider;
use hstack_factory::text::redact::{redact_command, redact_secrets};
use hstack_factory::types::Argv;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

#[cfg(test)]
mod environment {
    /// `ENV` in `oracle.py`.
    pub const HOME: &str = "/Users/robin";
    pub const TMPDIR: &str = "/var/folders/zz/robin/T/";
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The text that a form of `tests/parity/README.md` stands for.
fn text(form: &Value) -> String {
    if let Value::String(text) = form {
        return text.clone();
    }
    let (kind, held) = form
        .as_object()
        .and_then(|form| form.iter().next())
        .expect("a text is a string or a form");
    match (kind.as_str(), held) {
        ("$join", Value::Array(parts)) => parts.iter().map(text).collect(),
        ("$repeat", Value::Array(parts)) => {
            let count = parts[1].as_u64().expect("the form holds a count");
            text(&parts[0]).repeat(usize::try_from(count).expect("the count is small"))
        }
        ("$wtf8", Value::String(encoded)) => without_surrogates(&base64(encoded)),
        _ => panic!("no text: {form}"),
    }
}

fn base64(encoded: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let (mut bits, mut held) = (0_u32, 0);
    for ch in encoded.bytes().filter(|ch| *ch != b'=') {
        let value = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push((bits >> held) as u8);
            bits &= (1 << held) - 1;
        }
    }
    bytes
}

/// Reads WTF-8 with U+FFFD for each lone surrogate, which takes three bytes.
fn without_surrogates(bytes: &[u8]) -> String {
    let mut clean = Vec::new();
    let mut rest = bytes;
    while let Some(first) = rest.first() {
        if *first == 0xed && rest[1] >= 0xa0 {
            clean.extend("\u{fffd}".bytes());
            rest = &rest[3..];
        } else {
            clean.push(*first);
            rest = &rest[1..];
        }
    }
    String::from_utf8(clean).expect("the rest is UTF-8")
}

fn is_answer(shown: &str, answer: &Value) -> bool {
    match answer.get("$sha256") {
        Some(hash) => {
            let digest = Sha256::digest(shown);
            let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            hash == &Value::String(digest) && answer["characters"] == shown.chars().count()
        }
        None => shown == text(answer),
    }
}

/// Holds the hiders that the cases need, because each takes a moment to make.
#[derive(Default)]
struct Hiders(BTreeMap<[String; 3], PathHider>);

impl Hiders {
    fn get(&mut self, env: Option<&Map<String, Value>>, hstack_home: Option<String>) -> &PathHider {
        let read = |name| env.and_then(|env| env.get(name)).map(text);
        let home = read("HOME").unwrap_or_else(|| environment::HOME.to_owned());
        let temporary = read("TMPDIR").unwrap_or_else(|| environment::TMPDIR.to_owned());
        let hstack_home = hstack_home
            .or_else(|| read("HSTACK_HOME"))
            .unwrap_or_else(|| format!("{}/.hstack", home.trim_end_matches('/')));
        let key = [home, hstack_home, temporary];
        self.0.entry(key.clone()).or_insert_with(|| {
            let [home, hstack_home, temporary] = key.each_ref().map(Path::new);
            PathHider::for_folders(home, hstack_home, Some(temporary))
        })
    }
}

fn answer(case: &Value, hiders: &mut Hiders) -> String {
    let with = &case["with"];
    match case["call"].as_str() {
        Some("redact_secrets") => redact_secrets(&text(&with["text"])),
        Some("redact_command") => {
            let words = with["command"].as_array().expect("a command is a list");
            let words: Vec<String> = words.iter().map(text).collect();
            // `Argv` always has a program, so nobody can ask Rust about no words at all.
            Argv::try_from(words).map_or_else(|_| String::new(), |command| redact_command(&command))
        }
        Some("hide_private_paths") => {
            let hstack_home = with.get("hstack_home").map(text);
            let hider = hiders.get(case["env"].as_object(), hstack_home);
            hider.hide(&text(&with["text"]))
        }
        call => panic!("unknown call {call:?}"),
    }
}

fn read(folder: &Path, kind: &str, area: &str) -> String {
    let path = folder.join(kind).join(format!("{area}.jsonl"));
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Compares every case of an area. Gives how many there are, and the ids of those whose text holds
/// half of an emoji and whose answer differs, because a Rust text cannot hold such a character.
fn compare(folder: &Path, area: &str) -> (usize, Vec<String>) {
    let (cases, answers) = (read(folder, "cases", area), read(folder, "answers", area));
    let mut hiders = Hiders::default();
    let (mut count, mut halves, mut wrong) = (0, Vec::new(), Vec::new());
    let mut answers = answers.lines();
    for line in cases.lines() {
        let parse = |line: &str| serde_json::from_str::<Value>(line).expect("a line is JSON");
        let case = parse(line);
        let expected = parse(answers.next().expect("each case has an answer"));
        assert_eq!(case["id"], expected["id"]);
        count += 1;
        let shown = answer(&case, &mut hiders);
        if is_answer(&shown, &expected["ok"]) {
            continue;
        }
        let id = case["id"].to_string();
        if line.contains("$wtf8") {
            halves.push(id);
        } else {
            let shown: String = shown.chars().take(300).collect();
            let both = format!("{id}\n   rust {shown:?}\n python {}", expected["ok"]);
            wrong.push((id, both));
        }
    }
    assert!(
        answers.next().is_none(),
        "{area} has more answers than cases"
    );
    let ids: Vec<&str> = wrong.iter().map(|(id, _)| id.as_str()).collect();
    let details: Vec<&str> = wrong
        .iter()
        .take(20)
        .map(|(_, both)| both.as_str())
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {count} cases differ: {}\n{}",
        wrong.len(),
        ids.join(" "),
        details.join("\n")
    );
    (count, halves)
}

fn compare_committed(area: &str, at_least: usize) {
    let (count, halves) = compare(&repository().join("tests/parity"), area);
    assert!(count >= at_least, "only {count} cases");
    assert_eq!(halves, [""; 0]);
}

#[test]
fn redact_secrets_answers_as_python() {
    compare_committed("redact_secrets", 1880);
}

#[test]
fn redact_command_answers_as_python() {
    compare_committed("redact_command", 129);
}

#[test]
fn hide_private_paths_answers_as_python() {
    compare_committed("hide_private_paths", 535);
}

/// `HSTACK_PARITY` names another folder with `cases` and `answers`, for more texts than these.
#[test]
#[ignore = "needs the files that tests/parity/generate.py writes to target/parity"]
fn generated_texts_are_hidden_as_python_hides_them() {
    let folder = std::env::var_os("HSTACK_PARITY").map(PathBuf::from);
    let folder = folder.unwrap_or_else(|| repository().join("target/parity"));
    let (count, halves) = compare(&folder, "generated");
    println!(
        "{count} cases, {} differ in a lone surrogate alone",
        halves.len()
    );
}
