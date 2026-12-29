//! What a tool wrote, and what hStack makes of it.
//!
//! Nothing here starts a program. So a test can ask about every answer that a tool could give.

use std::path::Path;

use serde_json::{Map, Value};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::drivers::{agy, claude};
use crate::os::process::Exit;
use crate::pystr;
use crate::text::json;
pub(super) use crate::text::json::repr;
use crate::text::redact::{decode_output, redact_lines, redact_secrets};
use crate::types::{
    BuilderResult, DriverName, Ended, Severity, UncheckedRule, Verdict, VerifierFinding,
    VerifierResult,
};

/// How a tool ended, with all that it wrote as text.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub end: Ended,
    pub stdout: String,
    pub stderr: String,
    pub duration_s: f64,
}

impl From<Exit> for Output {
    fn from(exit: Exit) -> Self {
        Self {
            end: exit.end,
            stdout: without_odd_escapes(&decode_output(&exit.stdout)),
            stderr: decode_output(&exit.stderr),
            duration_s: exit.duration.as_secs_f64(),
        }
    }
}

/// What a builder's tool reported. Whatever is not exactly the asked form counts as failed.
pub fn builder_result(driver: DriverName, output: &Output, artifact_dir: &Path) -> BuilderResult {
    match driver {
        DriverName::Claude => claude::read_builder(output, artifact_dir),
        DriverName::Agy => agy::read_builder(output, artifact_dir),
    }
}

/// What a verifier's tool reported. Whatever is not exactly the asked form is no verdict.
pub fn verifier_result(driver: DriverName, output: &Output, artifact_dir: &Path) -> VerifierResult {
    match driver {
        DriverName::Claude => claude::read_verifier(output, artifact_dir),
        DriverName::Agy => agy::read_verifier(output, artifact_dir),
    }
}

/// Puts U+FFFD in the place of each JSON escape for a NUL and for half of an emoji.
///
/// It works on the text, because the evidence keeps the text and not the values in it.
fn without_odd_escapes(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        shown.push_str(&rest[..at]);
        rest = &rest[at..];
        let kept = match unit(rest) {
            Some(0xd800..=0xdbff) if matches!(unit(&rest[6..]), Some(0xdc00..=0xdfff)) => 12,
            Some(0 | 0xd800..=0xdfff) => {
                shown.push(char::REPLACEMENT_CHARACTER);
                rest = &rest[6..];
                continue;
            }
            // An escaped backslash, so what follows it is no escape.
            _ if rest.starts_with(r"\\") => 2,
            _ => 1,
        };
        shown.push_str(&rest[..kept]);
        rest = &rest[kept..];
    }
    shown + rest
}

/// The number in an escape such as `\u0041` that a text starts with.
fn unit(text: &str) -> Option<u16> {
    let digits = text.strip_prefix(r"\u")?.get(..4)?;
    let is_number = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_number.then(|| u16::from_str_radix(digits, 16).ok())?
}

pub(super) type Object = Map<String, Value>;

/// A field of an answer. A field that is not there counts as `null`.
pub(super) fn field<'a>(object: Option<&'a Object>, name: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    object.and_then(|object| object.get(name)).unwrap_or(&NULL)
}

/// Whether Python takes the value for true.
pub(super) fn is_true(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
    }
}

/// The value as Python's `str()` shows it, or nothing if Python does not take it for true.
pub(super) fn text_if_true(value: &Value) -> String {
    if is_true(value) {
        json::python_text(value)
    } else {
        String::new()
    }
}

/// The last 300 characters that a tool said, on one line and without secrets.
pub(super) fn tail(said: &str) -> String {
    let lines: Vec<String> = pystr::lines(said)
        .into_iter()
        .map(|line| pystr::words(line).collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect();
    // The masks read all of it. But a U+FFFD that splits a secret takes only its own line away.
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let shown = redact_lines(&lines, " ");
    let start = shown.char_indices().rev().nth(299).map_or(0, |(at, _)| at);
    shown[start..].to_owned()
}

/// A tool call that was refused, without secrets. `names` are the fields that can name the tool.
pub(super) fn denial(item: &Value, names: &[&str]) -> String {
    let Value::Object(call) = item else {
        return redact_secrets(&json::python_text(item));
    };
    let Some(name) = names.iter().find_map(|name| call.get(*name)?.as_str()) else {
        return redact_secrets(&json::dump_sorted(item));
    };
    match item["tool_input"]["file_path"].as_str() {
        Some(target) => redact_secrets(&format!("{name} {target}")),
        None => redact_secrets(name),
    }
}

/// All refused tool calls of an answer, or `None` if they are no list.
pub(super) fn denials(items: &Value, names: &[&str]) -> Option<Vec<String>> {
    match items {
        Value::Null => Some(Vec::new()),
        Value::Array(items) => Some(items.iter().map(|item| denial(item, names)).collect()),
        _ => None,
    }
}

/// How a vendor says that an account has nothing left for now.
const QUOTA_WORDS: [&str; 15] = [
    "rate limit",
    "rate_limit",
    "rate-limit",
    "ratelimit",
    "usage limit",
    "too many requests",
    "resource exhausted",
    "resource_exhausted",
    "quota exceeded",
    "quota exhausted",
    "quota reached",
    "out of quota",
    "insufficient quota",
    "exceeded your quota",
    "exceeded your current quota",
];

/// How `claude` says that a run has used up its money.
const BUDGET_WORDS: [&str; 8] = [
    "max budget",
    "max_budget",
    "max-budget",
    "maxbudget",
    "budget exceeded",
    "budget reached",
    "budget limit exceeded",
    "budget limit reached",
];

/// Whether a text says that the quota is used up. The name of a file, such as `src/rate_limit.ts`,
/// does not say so.
pub(super) fn names_quota(text: &str) -> bool {
    let text = any_case(text);
    let is_said = |(at, words): (usize, &str)| {
        let before = text[..at].chars().next_back();
        if before.is_some_and(|ch| is_word(ch) || "/.-".contains(ch)) {
            return false;
        }
        let after = text[at + words.len()..].trim_start_matches(|ch| is_word(ch) || ch == '-');
        let ending = after.strip_prefix('.').and_then(|rest| rest.chars().next());
        !ending.is_some_and(is_word)
    };
    let mut places = QUOTA_WORDS
        .iter()
        .flat_map(|words| text.match_indices(words));
    places.any(is_said)
}

pub(super) fn names_budget(text: &str) -> bool {
    let text = any_case(text);
    BUDGET_WORDS.iter().any(|words| text.contains(words))
}

/// The text with the small letter for each one that `(?i)` of Python takes for a letter of the words
/// above.
fn any_case(text: &str) -> String {
    let small = |ch: char| match ch {
        'İ' | 'ı' => 'i',
        'ſ' => 's',
        _ => ch.to_ascii_lowercase(),
    };
    text.chars().map(small).collect()
}

/// `\w` of Python.
fn is_word(ch: char) -> bool {
    use GeneralCategoryGroup::{Letter, Number};
    ch == '_' || matches!(ch.general_category_group(), Letter | Number)
}

/// The answer of a verifier in exactly the form that [`super::verdict_schema`] asks for.
pub(super) struct Judgement {
    pub(super) verdict: Verdict,
    pub(super) findings: Vec<VerifierFinding>,
    pub(super) unchecked: Vec<UncheckedRule>,
}

impl Judgement {
    /// Refuses every other form, and a PASS with a blocking finding. The text says why.
    pub(super) fn read(answer: &Value) -> Result<Self, String> {
        let Value::Object(fields) = answer else {
            return Err("structured_output is not an object".to_owned());
        };
        if !has_exactly(fields, &["verdict", "findings", "unchecked"]) {
            let mut names: Vec<&String> = fields.keys().collect();
            names.sort();
            return Err(format!(
                "structured_output keys are {}, not verdict, findings and unchecked",
                list(&names)
            ));
        }
        let verdict = &fields["verdict"];
        let verdict: Verdict = word(verdict)
            .ok_or_else(|| format!("verdict {} is not PASS or FAIL", repr(verdict)))?;
        let Value::Array(findings) = &fields["findings"] else {
            return Err("findings is not a list".to_owned());
        };
        let findings = findings
            .iter()
            .enumerate()
            .map(|(at, item)| finding(item).map_err(|problem| format!("finding {at} {problem}")))
            .collect::<Result<Vec<_>, _>>()?;
        let is_blocked = findings
            .iter()
            .any(|finding| finding.severity == Severity::Blocking);
        if verdict == Verdict::Pass && is_blocked {
            return Err("verdict PASS contradicts a blocking finding".to_owned());
        }
        let Value::Array(unchecked) = &fields["unchecked"] else {
            return Err("unchecked is not a list".to_owned());
        };
        let unchecked = unchecked
            .iter()
            .enumerate()
            .map(|(at, item)| {
                unchecked_rule(item).map_err(|problem| format!("unchecked rule {at} {problem}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            verdict,
            findings,
            unchecked,
        })
    }
}

fn finding(item: &Value) -> Result<VerifierFinding, String> {
    const NEEDED: [&str; 3] = ["severity", "path", "message"];
    const OPTIONAL: [&str; 2] = ["line", "rule"];
    let fields = item
        .as_object()
        .filter(|fields| NEEDED.iter().all(|name| fields.contains_key(*name)))
        .ok_or("lacks severity, path or message")?;
    let mut unknown: Vec<&String> = fields
        .keys()
        .filter(|name| !NEEDED.contains(&name.as_str()) && !OPTIONAL.contains(&name.as_str()))
        .collect();
    if !unknown.is_empty() {
        unknown.sort();
        return Err(format!("has unknown keys {}", list(&unknown)));
    }
    let severity = &fields["severity"];
    let severity =
        word(severity).ok_or_else(|| format!("severity {} is invalid", repr(severity)))?;
    let (Value::String(path), Value::String(message)) = (&fields["path"], &fields["message"])
    else {
        return Err("path and message must be strings".to_owned());
    };
    let line = field(Some(fields), "line");
    if !line.is_null() && line.as_i64().is_none() {
        return Err(format!("line {} is not an integer", repr(line)));
    }
    let rule = field(Some(fields), "rule");
    if !rule.is_null() && !rule.is_string() {
        return Err("rule must be a string".to_owned());
    }
    Ok(VerifierFinding {
        severity,
        path: path.clone(),
        message: message.clone(),
        line: line.as_i64(),
        rule: rule.as_str().map(str::to_owned),
    })
}

fn unchecked_rule(item: &Value) -> Result<UncheckedRule, String> {
    let fields = item
        .as_object()
        .filter(|fields| has_exactly(fields, &["rule", "reason", "concerns"]))
        .ok_or("does not have rule, reason and concerns only")?;
    let (Value::String(rule), Value::String(reason)) = (&fields["rule"], &fields["reason"]) else {
        return Err("rule and reason must be strings".to_owned());
    };
    let concerns = &fields["concerns"];
    Ok(UncheckedRule {
        rule: rule.clone(),
        reason: reason.clone(),
        concerns: word(concerns)
            .ok_or_else(|| format!("concerns {} is invalid", repr(concerns)))?,
    })
}

pub(super) fn has_exactly(fields: &Object, names: &[&str]) -> bool {
    fields.len() == names.len() && names.iter().all(|name| fields.contains_key(*name))
}

/// A word of a closed set. Only a text that is exactly this word counts.
pub(super) fn word<T: std::str::FromStr>(value: &Value) -> Option<T> {
    value.as_str()?.parse().ok()
}

/// Names as Python shows a list of them.
fn list(names: &[&String]) -> String {
    json::python_text(
        &names
            .iter()
            .map(|name| Value::from(name.as_str()))
            .collect(),
    )
}
