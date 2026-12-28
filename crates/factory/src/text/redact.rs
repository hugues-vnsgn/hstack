//! Hiding secrets, before a text reaches the ledger, a file, a screen or GitHub.
//!
//! From `factory/drivers.py` up to `redact_command`. A secret becomes `[REDACTED]`. Every text that
//! a worker, a command or GitHub wrote goes through here, and so does each error message that the
//! command line prints.

use crate::types::Argv;

/// What stands in the place of a secret.
pub const MASK: &str = "[REDACTED]";

/// Hides the secrets in a text.
///
/// U+FFFD can stand where a byte was lost, so it can split a secret. A line whose secret shows only
/// without its U+FFFD characters goes away as a whole.
pub fn redact_secrets(text: &str) -> String {
    let _ = text;
    todo!()
}

/// Hides the secrets in lines that belong together, and joins them with `line_end`.
///
/// It reads them as one text. But a U+FFFD that splits a secret takes only its own line away.
pub fn redact_lines(lines: &[&str], line_end: &str) -> String {
    let _ = (lines, line_end);
    todo!()
}

/// A command as shell text without its secrets.
///
/// This is how 0.3.1 names a command in the ledger, so a run that it began compares equal.
pub fn redact_command(command: &Argv) -> String {
    let _ = command;
    todo!()
}

/// Puts U+FFFD in the place of each NUL character, because neither the ledger nor GitHub takes one.
pub fn replace_odd(text: &str) -> String {
    text.replace('\0', "\u{fffd}")
}

/// What a program printed, as text. U+FFFD stands for each NUL and for all that is not UTF-8.
pub fn decode_output(output: &[u8]) -> String {
    replace_odd(&String::from_utf8_lossy(output))
}

/// Something that a pattern found: where it starts, where its hidden part starts and where it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) start: usize,
    pub(super) secret: usize,
    pub(super) end: usize,
}

/// The numbers of the lines that show a secret or a path only to a reader of their U+FFFD
/// characters.
///
/// One may split a word, so this reads the text without them. One may stand between two words, so
/// this reads each as a space too. `strict` finds what the mask hides. `loose` finds it in the
/// middle of a word too, which counts only where a U+FFFD stood in it.
#[expect(
    dead_code,
    reason = "redact_lines and private_paths call it once they have bodies"
)]
pub(super) fn lines_that_show(
    lines: &[&str],
    line_end: &str,
    strict: impl Fn(&str) -> Vec<Span>,
    loose: impl Fn(&str) -> Vec<Span>,
) -> std::collections::BTreeSet<usize> {
    let _ = (lines, line_end, strict, loose);
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_that_is_no_text_can_be_stored() {
        assert_eq!(decode_output(b"a\0b\xff c"), "a\u{fffd}b\u{fffd} c");
    }
}
