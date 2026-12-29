//! Putting a text from outside into a brief or a pull request, so that it cannot break out.
//!
//! All but the last two hide secrets first.

use crate::pystr;
use crate::text::redact::redact_secrets;

/// The text without secrets and without lines that would name a second author of a commit.
pub fn clean(text: &str) -> String {
    let hidden = redact_secrets(text);
    let mut lines = pystr::lines(&hidden);
    lines.retain(|line| !names_an_author(line));
    lines.join("\n")
}

/// Whether a line starts as `Co-authored-by:` does, in any case.
fn names_an_author(line: &str) -> bool {
    const NAME: &str = "co-authored-by";
    let line = line.trim_start_matches(pystr::is_space);
    let (Some(name), Some(rest)) = (line.get(..NAME.len()), line.get(NAME.len()..)) else {
        return false;
    };
    name.eq_ignore_ascii_case(NAME) && rest.trim_start_matches(pystr::is_space).starts_with(':')
}

/// The [`clean`] text on one line, with one space between two words.
pub fn one_line(text: &str) -> String {
    pystr::words(&clean(text)).collect::<Vec<_>>().join(" ")
}

/// The [`one_line`] text with a space for each control character. For the reason of a tool, which can
/// hold the name of a file.
pub fn printable_line(text: &str) -> String {
    one_line(&text.replace(char::is_control, " "))
}

/// The text without secrets, with an escape such as `\n` for each character that does not print.
pub fn visible(text: &str) -> String {
    let mut shown = String::new();
    for ch in redact_secrets(text).chars() {
        if pystr::is_printable(ch) {
            shown.push(ch);
        } else {
            shown.push_str(pystr::repr(&ch.to_string()).trim_matches('\''));
        }
    }
    shown
}

/// The text between as many backticks as it needs. The caller has hidden its secrets.
pub fn inline_code(text: &str) -> String {
    let ticks = "`".repeat(longest_ticks(text) + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{text}{pad}{ticks}")
}

/// The text in a code block with a fence as long as it needs. The caller has hidden its secrets.
pub fn fenced(text: &str, language: &str) -> String {
    let fence = "`".repeat((longest_ticks(text) + 1).max(3));
    format!("{fence}{language}\n{text}\n{fence}")
}

/// How many backticks stand in a row at most.
fn longest_ticks(text: &str) -> usize {
    let rows = text.split(|ch| ch != '`');
    rows.map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_has_no_secret_and_no_second_author() {
        for (text, cleaned) in [
            ("a\r\nb\u{2028}c\n", "a\nb\nc"),
            (
                " CO-Authored-By : x\nkept Co-authored-by: y\nCo-authored-by\u{a0}:z\n",
                "kept Co-authored-by: y",
            ),
            (
                "token=abc\nco-authored-by x",
                "token=[REDACTED]\nco-authored-by x",
            ),
            ("co-authored-b\u{e9}: x", "co-authored-b\u{e9}: x"),
        ] {
            assert_eq!(clean(text), cleaned);
        }
        assert_eq!(
            one_line("  a \n\n b\u{a0}c\u{1c}d token=abc "),
            "a b c d token=[REDACTED]"
        );
        assert_eq!(one_line("Co-authored-by: x"), "");
    }

    #[test]
    fn visible_text_escapes_what_does_not_print() {
        let text = "a\n\t\u{1b}[31m'\"\\é\u{2028}\u{e0001} token=abc";
        let shown = r#"a\n\t\x1b[31m'"\é\u2028\U000e0001 token=[REDACTED]"#;
        assert_eq!(visible(text), shown);
        assert_eq!(visible("x\0y"), "x\u{fffd}y");
    }

    #[test]
    fn backticks_never_close_the_code_around_them() {
        for (text, code) in [
            ("a", "`a`"),
            ("a`b", "``a`b``"),
            ("`a``", "``` `a`` ```"),
            ("", "``"),
        ] {
            assert_eq!(inline_code(text), code);
        }
        assert_eq!(fenced("a", "text"), "```text\na\n```");
        assert_eq!(
            fenced("a```b\n````", "text"),
            "`````text\na```b\n````\n`````"
        );
    }
}
