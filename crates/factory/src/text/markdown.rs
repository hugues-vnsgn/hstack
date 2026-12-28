//! Putting a text from outside into a brief or a pull request, so that it cannot break out.
//!
//! From the end of `factory/engine.py`. All of these hide secrets first.

/// The text without secrets and without lines that would name a second author of a commit.
pub fn clean(text: &str) -> String {
    let _ = text;
    todo!()
}

/// The [`clean`] text on one line, with one space between two words.
pub fn one_line(text: &str) -> String {
    let _ = text;
    todo!()
}

/// The text without secrets, with an escape such as `\n` for each character that does not print.
pub fn visible(text: &str) -> String {
    let _ = text;
    todo!()
}

/// The text between as many backticks as it needs. The caller has hidden its secrets.
pub fn inline_code(text: &str) -> String {
    let _ = text;
    todo!()
}

/// The text in a code block with a fence as long as it needs. The caller has hidden its secrets.
pub fn fenced(text: &str, language: &str) -> String {
    let _ = (text, language);
    todo!()
}
