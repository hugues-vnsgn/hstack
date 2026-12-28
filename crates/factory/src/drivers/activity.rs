use std::mem;

use serde_json::Value;

use crate::drivers::OnBeat;
use crate::drivers::answer::{Object, field};
use crate::os::process::Watch;
use crate::pystr;
use crate::text::json;
use crate::text::redact::redact_secrets;
use crate::types::{ACTIVITY_LIMIT, WorkerBeat};

/// Finds the last tool that a worker used in what it writes while it works.
#[derive(Debug, Default)]
pub struct Activity {
    /// The start of a line whose end the worker did not write yet.
    partial: Vec<u8>,
    latest: Option<String>,
}

impl Activity {
    /// Takes the next part of the output, which can end anywhere, even inside a character. Gives
    /// the last tool so far with the path that it got, without secrets.
    pub fn read(&mut self, output: &[u8]) -> Option<&str> {
        let is_line_end = |byte: &u8| *byte == b'\n';
        let rest = match output.iter().rposition(is_line_end) {
            None => output,
            Some(end) => {
                let mut lines = mem::take(&mut self.partial);
                lines.extend_from_slice(&output[..end]);
                let newest = lines.rsplit(is_line_end).find_map(used_tool);
                if newest.is_some() {
                    self.latest = newest;
                }
                &output[end + 1..]
            }
        };
        self.partial.extend_from_slice(rest);
        self.latest.as_deref()
    }
}

/// The last tool that an event names, with its path.
fn used_tool(line: &[u8]) -> Option<String> {
    let Ok(Value::Object(event)) = json::parse(line) else {
        return None;
    };
    let (name, input) = tool_calls(&event)
        .into_iter()
        .rev()
        .find_map(|(name, input)| {
            Some((name.as_str().filter(|name| is_tool_name(name))?, input))
        })?;
    let path = ["file_path", "path", "Path"]
        .iter()
        .find_map(|key| input.get(key)?.as_str())
        .unwrap_or_default();
    let shown: String = format!("{name} {path}")
        .chars()
        .map(|ch| {
            if pystr::is_printable(ch) {
                ch
            } else {
                char::REPLACEMENT_CHARACTER
            }
        })
        .collect();
    let shown = redact_secrets(&shown);
    Some(pystr::strip(&shown).chars().take(ACTIVITY_LIMIT).collect())
}

/// The name and the input of each tool call in an event of `agy` or of `claude`.
fn tool_calls(event: &Object) -> Vec<(&Value, &Value)> {
    if let Value::Object(step) = field(Some(event), "step_update") {
        let input = &field(Some(step), "tool_info")["parameters"];
        return vec![(field(Some(step), "tool_name"), input)];
    }
    let blocks = field(Some(event), "message")["content"].as_array();
    blocks
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "tool_use")
        .map(|block| (&block["name"], &block["input"]))
        .collect()
}

fn is_tool_name(name: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"_-".contains(&byte);
    (1..=64).contains(&name.len()) && name.bytes().all(is_part)
}

/// Turns what a running tool writes into signs of life.
pub(super) struct Beats<'a> {
    on_beat: OnBeat<'a>,
    activity: Activity,
}

impl<'a> Beats<'a> {
    pub(super) fn new(on_beat: OnBeat<'a>) -> Self {
        Self {
            on_beat,
            activity: Activity::default(),
        }
    }
}

impl Watch for Beats<'_> {
    fn beat(&mut self, pid: u32, output: &[u8]) {
        let last_activity = self.activity.read(output).map(str::to_owned);
        (self.on_beat)(&WorkerBeat { pid, last_activity });
    }
}
