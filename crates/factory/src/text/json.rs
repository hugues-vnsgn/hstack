//! JSON as 0.3.1 reads and writes it.
//!
//! The bytes count: a hash of this text names a folder of the dependency cache, and a run that one
//! program began can go on in the other.

use serde::Serialize;
use serde_json::Value;

/// Why a text is no JSON value that hStack takes.
#[derive(Debug, thiserror::Error)]
pub enum JsonError {
    #[error("{0}")]
    Syntax(#[from] serde_json::Error),
    /// A thousand objects or lists in each other. Python could not print such a value.
    #[error("JSON is nested too deeply")]
    TooDeep,
    #[error("duplicate key {}", crate::pystr::repr(.0))]
    DuplicateKey(String),
}

/// Reads one value from a text that a program or a worker wrote. Of two equal keys the last counts.
///
/// Half of an emoji, such as `"\ud83d"`, is no error but becomes U+FFFD. `NaN` and `Infinity` are
/// refused, because a [`Value`] cannot hold them. 0.3.1 took them, but nothing writes them.
///
/// # Errors
///
/// If the text is not exactly one value, and if it is nested more than 1000 deep.
pub fn parse(text: &[u8]) -> Result<Value, JsonError> {
    let _ = text;
    todo!()
}

/// Reads one value as [`parse`] does, and refuses an object with two equal keys.
///
/// The Diff Gate reads `package.json` with it, and the ledger all of its own JSON.
///
/// # Errors
///
/// As [`parse`], and for a key that an object has twice.
pub fn parse_unique(text: &[u8]) -> Result<Value, JsonError> {
    let _ = text;
    todo!()
}

/// Reads the values that stand one after the other in a text, as a program prints them that logs
/// other lines too. What is no value costs the rest of its line. Gives only the objects.
pub fn parse_objects(text: &str) -> Vec<serde_json::Map<String, Value>> {
    let _ = text;
    todo!()
}

/// The value on one line, exactly as Python's `json.dumps` writes it: `", "` and `": "` between the
/// parts, and an escape for each character that is not ASCII.
///
/// # Panics
///
/// If the value holds a map whose keys are no text. No type of this crate does.
pub fn dump(value: &impl Serialize) -> String {
    let _ = value;
    todo!()
}

/// The value on many lines, as Python's `json.dumps(value, indent=2)` writes it. No line end.
///
/// # Panics
///
/// As [`dump`].
pub fn dump_pretty(value: &impl Serialize) -> String {
    let _ = value;
    todo!()
}

/// The value as Python's `str()` shows it, such as `{'a': None}`. Messages for a person hold it.
pub fn python_text(value: &Value) -> String {
    let _ = value;
    todo!()
}
