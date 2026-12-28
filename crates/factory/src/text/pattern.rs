//! Patterns with look-around for PCRE2, which read a text as Python's `re` does.
//!
//! PCRE2 knows other letters and spaces than Python. So a pattern here never says `\w`, `\s` or
//! `\b`, but uses [`WORD`], [`SPACE`] and [`any_case`].

use std::ops::Range;

use pcre2::bytes::{CaptureLocations, Regex, RegexBuilder};

/// What `\w` holds in Python, for use inside of `[...]`.
pub(crate) const WORD: &str = r"\p{L}\p{N}_";

/// What `\s` holds in Python, for use inside of `[...]`.
pub(crate) const SPACE: &str = concat!(
    r"\x{9}-\x{d}\x{1c}-\x{20}\x{85}\x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}",
    r"\x{202f}\x{205f}\x{3000}"
);

/// The letters from a to z, for use inside of `[...]` in [`any_case`].
pub(super) const A_TO_Z: &str = "a-zİı";

/// Only addresses are reserved for it. It takes memory once a match needs it.
const JIT_STACK_BYTES: usize = 8 << 20;

/// The pattern for each case of its letters, as `(?i:...)` in Python.
///
/// Both engines read `ſ` as an `s` and the Kelvin sign as a `k`, but only Python reads the Turkish
/// `İ` and `ı` as an `i`.
pub(super) fn any_case(pattern: &str) -> String {
    format!("(?i:{})", pattern.replace('i', "[iİı]"))
}

/// PCRE2 reached one of its limits, so nobody knows what the text holds.
///
/// Whoever gets this hides the whole text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GaveUp;

#[derive(Debug, Clone)]
pub(crate) struct Pattern(Regex);

impl Pattern {
    /// # Panics
    ///
    /// If PCRE2 refuses the pattern. Each one is written in this crate, and a name in it is escaped.
    pub(crate) fn new(pattern: &str) -> Self {
        let regex = RegexBuilder::new()
            .utf(true)
            .ucp(true)
            .jit_if_available(true)
            .max_jit_stack_size(Some(JIT_STACK_BYTES))
            .build(pattern);
        Self(regex.expect("this crate holds only patterns that PCRE2 takes"))
    }

    /// The first match that starts at `from` or later. A look-behind sees what stands before.
    pub(crate) fn find(&self, text: &str, from: usize) -> Result<Option<Range<usize>>, GaveUp> {
        match self.0.find_at(text.as_bytes(), from) {
            Ok(found) => Ok(found.map(|found| found.start()..found.end())),
            Err(_) => Err(GaveUp),
        }
    }

    /// Where the match ends that starts at `at`, or `at` if there is none. For a pattern with `\G`.
    pub(crate) fn end(&self, text: &str, at: usize) -> Result<usize, GaveUp> {
        Ok(self.find(text, at)?.map_or(at, |found| found.end))
    }

    pub(crate) fn groups(&self) -> Groups<'_> {
        Groups {
            pattern: self,
            found: None,
        }
    }
}

/// Finds matches together with their groups.
pub(crate) struct Groups<'p> {
    pattern: &'p Pattern,
    /// Costly to make, so it waits for the first match and serves all others.
    found: Option<CaptureLocations>,
}

impl Groups<'_> {
    /// As [`Pattern::find`]. After it, [`Groups::get`] tells about the same match.
    pub(crate) fn find(&mut self, text: &str, from: usize) -> Result<Option<Range<usize>>, GaveUp> {
        let Some(whole) = self.pattern.find(text, from)? else {
            return Ok(None);
        };
        let regex = &self.pattern.0;
        let groups = self.found.get_or_insert_with(|| regex.capture_locations());
        match regex.captures_read_at(groups, text.as_bytes(), whole.start) {
            Ok(_) => Ok(Some(whole)),
            Err(_) => Err(GaveUp),
        }
    }

    /// The place of a group of the last match, if it took part.
    pub(crate) fn get(&self, group: usize) -> Option<Range<usize>> {
        let (start, end) = self.found.as_ref()?.get(group)?;
        Some(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character that the pattern matches. It must match one at a time.
    fn all_matches(pattern: &str) -> Vec<char> {
        let pattern = Pattern::new(pattern);
        let all: String = (0..=0x10_ffff).filter_map(char::from_u32).collect();
        let (mut found, mut pos) = (Vec::new(), 0);
        while let Some(place) = pattern.find(&all, pos).unwrap() {
            pos = place.end;
            found.extend(all[place].chars());
        }
        found
    }

    #[test]
    fn the_engine_is_the_one_that_answered_all_cases() {
        // `pcre2::version` names what the crate was written for. Only a pattern can ask the library.
        let version = Pattern::new("(?(VERSION=10.46)this|other)");
        assert_eq!(
            version.find("other this", 0),
            Ok(Some(6..10)),
            "Either a PCRE2 of this system was linked, then build with PCRE2_SYS_STATIC=1. Or the \
             crate brought a new one, then ask all cases of tests/parity again and change this."
        );
    }

    #[test]
    fn a_space_is_what_python_takes_for_one() {
        let spaces: Vec<char> = (0..=0x10_ffff)
            .filter_map(char::from_u32)
            .filter(|ch| crate::pystr::is_space(*ch))
            .collect();
        assert_eq!(all_matches(&format!("[{SPACE}]")), spaces);
    }

    #[test]
    fn a_word_holds_letters_and_digits_of_each_script_but_no_accent() {
        let word = Pattern::new(&format!("[{WORD}]"));
        let is_word = |text: &str| word.find(text, 0).unwrap().is_some();
        for text in [
            "a", "Z", "0", "_", "é", "ı", "ſ", "\u{212a}", "漢", "٣", "०", "²", "½", "Ⅷ",
        ] {
            assert!(is_word(text), "{text}");
        }
        for text in ["-", " ", "\u{301}", "\u{203f}", "\u{200d}", "€", "🎉", "\0"] {
            assert!(!is_word(text), "{text:?}");
        }
    }

    #[test]
    fn a_letter_in_any_case_has_the_relatives_that_python_knows() {
        for letter in 'a'..='z' {
            let mut expected = vec![letter.to_ascii_uppercase(), letter];
            expected.extend(
                match letter {
                    'i' => "İı",
                    's' => "ſ",
                    'k' => "\u{212a}",
                    _ => "",
                }
                .chars(),
            );
            assert_eq!(all_matches(&any_case(&letter.to_string())), expected);
        }
        let mut letters: Vec<char> = ('A'..='Z').chain('a'..='z').collect();
        letters.extend("İıſ\u{212a}".chars());
        assert_eq!(all_matches(&any_case(&format!("[{A_TO_Z}]"))), letters);
    }

    #[test]
    fn a_limit_is_no_answer() {
        let limited = Pattern::new("(*LIMIT_MATCH=5)(?:a+b|c)*d");
        let long = format!("{}d", "ab".repeat(20));
        assert_eq!(limited.find("abd", 0), Ok(Some(0..3)));
        assert_eq!(limited.find(&long, 0), Err(GaveUp));
        assert_eq!(limited.end(&long, 0), Err(GaveUp));
        assert_eq!(limited.groups().find(&long, 0), Err(GaveUp));
    }

    #[test]
    fn groups_tell_about_the_last_match() {
        let pattern = Pattern::new("(a)|(b)");
        let mut groups = pattern.groups();
        assert_eq!(groups.get(1), None);
        assert_eq!(groups.find("xab", 0), Ok(Some(1..2)));
        assert_eq!((groups.get(1), groups.get(2)), (Some(1..2), None));
        assert_eq!(groups.find("xab", 2), Ok(Some(2..3)));
        assert_eq!((groups.get(1), groups.get(2)), (None, Some(2..3)));
        assert_eq!(groups.find("xab", 3), Ok(None));
    }
}
