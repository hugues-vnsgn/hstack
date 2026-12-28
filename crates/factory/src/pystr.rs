//! The text rules of Python that messages and checks of 0.3.1 depend on.
//!
//! Rust's own rules differ in small ways, and each difference would change a message or a refusal.
//! Every module uses these instead of `str::trim`, `str::lines`, `str::split_whitespace` or `{:?}`.

use std::fmt::Write as _;

use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

/// `str.isspace` for one character.
pub fn is_space(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{1c}'..='\u{1f}')
}

/// `str.isprintable` for one character.
pub fn is_printable(ch: char) -> bool {
    use GeneralCategoryGroup::{Other, Separator};
    ch == ' ' || !matches!(ch.general_category_group(), Other | Separator)
}

/// `str.strip` with no argument.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `str.split` with no argument.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|word| !word.is_empty())
}

/// `str.splitlines`, which breaks at more characters than `\n`.
pub fn lines(text: &str) -> Vec<&str> {
    lines_with_ends(text)
        .into_iter()
        .map(|line| {
            line.strip_suffix("\r\n")
                .or_else(|| line.strip_suffix(is_line_break))
                .unwrap_or(line)
        })
        .collect()
}

/// `str.splitlines(keepends=True)`.
pub fn lines_with_ends(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((at, ch)) = rest.char_indices().find(|(_, ch)| is_line_break(*ch)) {
        let end = if rest[at..].starts_with("\r\n") {
            at + 2
        } else {
            at + ch.len_utf8()
        };
        let (line, after) = rest.split_at(end);
        found.push(line);
        rest = after;
    }
    if !rest.is_empty() {
        found.push(rest);
    }
    found
}

fn is_line_break(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// `str.casefold`.
pub fn casefold(text: &str) -> String {
    unicase::UniCase::unicode(text).to_folded_case()
}

/// `repr` of a text, which messages use to quote outside text.
pub fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut shown = String::from(quote);
    for ch in text.chars() {
        match ch {
            '\\' => shown.push_str("\\\\"),
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            '\t' => shown.push_str("\\t"),
            _ if ch == quote => shown.extend(['\\', ch]),
            _ if is_printable(ch) => shown.push(ch),
            _ => shown.push_str(&escape(ch)),
        }
    }
    shown.push(quote);
    shown
}

fn escape(ch: char) -> String {
    let code = u32::from(ch);
    let mut shown = String::new();
    let written = match code {
        0..=0xff => write!(shown, "\\x{code:02x}"),
        0x100..=0xffff => write!(shown, "\\u{code:04x}"),
        _ => write!(shown, "\\U{code:08x}"),
    };
    written.expect("a String takes every write");
    shown
}

/// `shlex.quote`.
pub fn shell_quote(word: &str) -> String {
    let is_plain = |ch: char| ch.is_ascii_alphanumeric() || "@%_-+=:,./".contains(ch);
    if !word.is_empty() && word.chars().all(is_plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    }
}

/// `shlex.join`.
pub fn shell_join<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let quoted: Vec<String> = words.into_iter().map(shell_quote).collect();
    quoted.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_are_those_of_python() {
        let spaces: Vec<u32> = (0..=0x10_ffff)
            .filter(|code| char::from_u32(*code).is_some_and(is_space))
            .collect();
        assert_eq!(
            spaces,
            [
                0x9, 0xa, 0xb, 0xc, 0xd, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x85, 0xa0, 0x1680, 0x2000,
                0x2001, 0x2002, 0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200a,
                0x2028, 0x2029, 0x202f, 0x205f, 0x3000
            ]
        );
    }

    #[test]
    fn printable_covers_each_kind_of_character() {
        for ch in [
            'a', ' ', '\'', '"', '\\', 'é', '\u{301}', '漢', '🎉', '\u{fffd}',
        ] {
            assert!(is_printable(ch), "{ch:?}");
        }
        for ch in [
            '\0',
            '\t',
            '\n',
            '\r',
            '\u{1b}',
            '\u{7f}',
            '\u{85}',
            '\u{a0}',
            '\u{ad}',
            '\u{200b}',
            '\u{202e}',
            '\u{2028}',
            '\u{3000}',
            '\u{e000}',
            '\u{ffff}',
            '\u{e0001}',
        ] {
            assert!(!is_printable(ch), "{ch:?}");
        }
    }

    #[test]
    fn strip_and_words_take_the_separators_that_rust_leaves() {
        assert_eq!(strip("\u{1f} a b\u{a0}\n"), "a b");
        assert_eq!(strip(" \t"), "");
        assert_eq!(
            words(" a\u{1c}b \n c ").collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        assert_eq!(words(" \n").count(), 0);
    }

    #[test]
    fn lines_break_where_splitlines_does() {
        assert_eq!(
            lines("a\nb\r\nc\rd\u{b}e\u{c}f\u{1c}g\u{1d}h\u{1e}i\u{85}j\u{2028}k\u{2029}l"),
            ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"]
        );
        assert_eq!(lines("a\n\nb\n"), ["a", "", "b"]);
        assert_eq!(lines("\n"), [""]);
        assert_eq!(lines("a\n\r"), ["a", ""]);
        assert!(lines("").is_empty());
        assert_eq!(lines_with_ends("a\r\nb\u{1f}c"), ["a\r\n", "b\u{1f}c"]);
    }

    #[test]
    fn repr_picks_its_quote_and_escapes_as_python_does() {
        for (text, shown) in [
            ("", "''"),
            ("plain é 漢 🎉", "'plain é 漢 🎉'"),
            ("it's", r#""it's""#),
            (r#"say "hi""#, r#"'say "hi"'"#),
            (r#"it's "both""#, r#"'it\'s "both"'"#),
            ("a\\b\t\r\n", r"'a\\b\t\r\n'"),
            ("\0\u{1b}\u{7f}\u{a0}", r"'\x00\x1b\x7f\xa0'"),
            ("\u{200b}\u{2028}\u{e000}", r"'\u200b\u2028\ue000'"),
            ("\u{e0001}", r"'\U000e0001'"),
            ("e\u{301}", "'e\u{301}'"),
        ] {
            assert_eq!(repr(text), shown);
        }
    }

    #[test]
    fn casefold_goes_further_than_lowercase() {
        assert_eq!(casefold("Straße/ΑΣ.TXT"), "strasse/ασ.txt");
    }

    #[test]
    fn shell_words_are_quoted_as_shlex_does() {
        assert_eq!(shell_quote("a_b-c@d%e+f=g:h,i./9"), "a_b-c@d%e+f=g:h,i./9");
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("é"), "'é'");
        assert_eq!(shell_quote("it's"), r#"'it'"'"'s'"#);
        assert_eq!(shell_join(["sh", "-c", "a b"]), "sh -c 'a b'");
    }
}
