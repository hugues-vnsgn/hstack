//! Hiding secrets, before a text reaches the ledger, a file, a screen or GitHub.
//!
//! From `factory/drivers.py` up to `redact_command`. A secret becomes `[REDACTED]`. Every text that
//! a worker, a command or GitHub wrote goes through here, and so does each error message that the
//! command line prints.
//!
//! The patterns are those of 0.3.1, so that both programs hide the same. Where PCRE2 would need
//! memory for each character, a loop is possessive here. It then matches the same, because it could
//! never have given a character back.
//!
//! A place in a text is a number of bytes.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

use crate::pystr;
use crate::text::pattern::{A_TO_Z, GaveUp, Pattern, SPACE, WORD, any_case};
use crate::types::Argv;

/// What stands in the place of a secret.
pub const MASK: &str = "[REDACTED]";

/// What stands where a character could not be read.
pub(super) const ODD: &str = "\u{fffd}";

const QUOTES: [&str; 3] = ["\\\"", "\"", "'"];

/// How deep the brackets of a value may lie in each other for the pattern of a whole value.
const PATTERN_DEPTH: usize = 16;

/// How deep they may lie for [`Values`]. Of a deeper value nothing behind its start is shown.
const MAX_DEPTH: usize = 64;

/// Hides the secrets in a text.
///
/// U+FFFD can stand where a byte was lost, so it can split a secret. A line whose secret shows only
/// without its U+FFFD characters goes away as a whole. If a text is too much for the patterns, all
/// of it goes away.
pub fn redact_secrets(text: &str) -> String {
    redact_lines(&text.split('\n').collect::<Vec<_>>(), "\n")
}

/// Hides the secrets in lines that belong together, and joins them with `line_end`.
///
/// It reads them as one text. But a U+FFFD that splits a secret takes only its own line away.
pub fn redact_lines(lines: &[&str], line_end: &str) -> String {
    let lines: Vec<String> = lines.iter().map(|line| replace_odd(line)).collect();
    redact(&lines, line_end).unwrap_or_else(|GaveUp| MASK.to_owned())
}

/// A command as shell text without its secrets.
///
/// This is how 0.3.1 names a command in the ledger, so a run that it began compares equal.
///
/// Quoting can part a secret from the quotes around it, and a secret can stand in the word after
/// its name. So this looks at each word alone, at the plain text and at the quoted text. If a text
/// hides more of a word than the word alone does, the whole word goes away.
pub fn redact_command(command: &Argv) -> String {
    let words: Vec<String> = command
        .words()
        .iter()
        .map(|word| replace_odd(word))
        .collect();
    redact_words(&words).unwrap_or_else(|GaveUp| MASK.to_owned())
}

/// Puts U+FFFD in the place of each NUL character, because neither the ledger nor GitHub takes one.
pub fn replace_odd(text: &str) -> String {
    text.replace('\0', ODD)
}

/// What a program printed, as text. U+FFFD stands for each NUL and for all that is not UTF-8.
pub fn decode_output(output: &[u8]) -> String {
    replace_odd(&String::from_utf8_lossy(output))
}

fn redact_words(words: &[String]) -> Result<String, GaveUp> {
    let alone = words
        .iter()
        .map(|word| hidden_bytes(word))
        .collect::<Result<Vec<_>, _>>()?;
    let quoted: Vec<String> = words.iter().map(|word| pystr::shell_quote(word)).collect();
    let mut whole = BTreeSet::new();
    for parts in [words, &quoted] {
        let text = parts.join(" ");
        if text.contains(ODD) && redact_secrets(&text) != text {
            return Ok(MASK.to_owned());
        }
        let hidden = hidden_bytes(&text)?;
        let mut start = 0;
        for (number, (word, part)) in words.iter().zip(parts).enumerate() {
            let is_quoted = part != word;
            let mut at = start + usize::from(is_quoted);
            for (place, ch) in word.char_indices() {
                if ch == '\'' {
                    // In quoted text this is `'"'"'`, and no part of a secret.
                    at += if is_quoted { 5 } else { 1 };
                    continue;
                }
                if hidden[at] && !alone[number][place] {
                    whole.insert(number);
                }
                at += ch.len_utf8();
            }
            start += part.len() + 1;
        }
    }
    let shown = words.iter().enumerate().map(|(number, word)| {
        let shown = if whole.contains(&number) {
            MASK.to_owned()
        } else {
            redact_secrets(word)
        };
        if shown == MASK {
            shown
        } else {
            pystr::shell_quote(&shown)
        }
    });
    Ok(shown.collect::<Vec<_>>().join(" "))
}

/// For each byte of the text whether the mask hides it.
fn hidden_bytes(text: &str) -> Result<Vec<bool>, GaveUp> {
    let mut hidden = vec![false; text.len()];
    for span in strict_spans(text)? {
        hidden[span.secret..span.end].fill(true);
    }
    Ok(hidden)
}

// The patterns.

/// What a match of a rule means.
enum Secret {
    /// All of it is secret.
    Whole,
    /// The secret stands between `://` and `@`.
    Login,
    /// Group 1 is the word before the secret, and group 2 the secret.
    Bearer,
    /// Group 1 is all before the value, and group 2 the value.
    Value,
}

struct Rule {
    pattern: Pattern,
    secret: Secret,
}

/// Something that a rule hides.
struct Hit {
    start: usize,
    /// Where group 1 ends.
    name_end: usize,
    secret: usize,
    end: usize,
}

const ESCAPED_STRING: &str = r#"\\"(?:\\\\(?:\\[^\n]|[^"\\\r\n])|\\[^"\\\r\n]|[^"\\\r\n])*+\\""#;

/// A part of a value that is no bracket.
static ATOM: LazyLock<String> = LazyLock::new(|| {
    [
        r#"[^{}\[\]"'\\]++"#,
        r#""(?:[^"\\]|\\(?s:.))*+""#,
        r"'(?:[^'\\]|\\(?s:.))*+'",
        ESCAPED_STRING,
        r"\\(?s:.)",
    ]
    .join("|")
});

/// A pair of brackets with everything in it, up to `depth` pairs in each other.
fn nested(depth: usize) -> String {
    let atom = &*ATOM;
    let inner = match depth {
        1 => atom.clone(),
        _ => format!("{atom}|{}", nested(depth - 1)),
    };
    format!(r"[{{\[](?:{inner})*+[}}\]]")
}

/// `start` stands before a word. `before_name` stands before the name of a secret. `more` repeats
/// a character of a value without quotes. `jwt` is all of a JWT behind its first part.
fn rules(start: &str, before_name: &str, more: &str, jwt: &str) -> [Rule; 6] {
    let name = any_case(
        "token|secret|password|passwd|api[_-]?key|access[_-]?key|client[_-]?secret|authorization",
    );
    let flag = any_case(&format!(
        "(?:[{A_TO_Z}0-9]+-)*(?:token|secret|password|passwd|api-key)"
    ));
    let bearer = any_case("bearer|basic");
    let token_characters = any_case(&format!("[{A_TO_Z}0-9._~+/=-]"));
    let masked = any_case(r"\[REDACTED\]");
    let unmasked = format!(r#"(?!(?:\\"|["'])?(?:{masked}|\x00|{bearer}[{SPACE}]))"#);
    let value = [
        &nested(PATTERN_DEPTH),
        r"[{\[]",
        r#""(?:\\[^\n]|[^"\\\r\n])*+""#,
        r"'(?:\\[^\n]|[^'\\\r\n])*+'",
        ESCAPED_STRING,
        &format!(
            r#"(?!{}(?![{WORD}]))(?:[^{SPACE}"'&,;\\]|\\[^"'{SPACE}]){more}"#,
            any_case("null|true|false")
        ),
    ]
    .join("|");
    let rule = |secret, pattern: &str| Rule {
        pattern: Pattern::new(pattern),
        secret,
    };
    [
        rule(
            Secret::Whole,
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?s:.*?)(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
        ),
        rule(Secret::Login, &format!("://[^/{SPACE}:@]+:[^/{SPACE}@]+@")),
        rule(
            Secret::Bearer,
            &format!("{start}({bearer})[{SPACE}]+({token_characters}{{8,}})"),
        ),
        rule(
            Secret::Value,
            &format!(
                r#"({before_name}{name}(?![{WORD}])(?:\\"|["'])?[{SPACE}]*[:=][{SPACE}]*){unmasked}({value})"#
            ),
        ),
        rule(
            Secret::Value,
            &format!("(--{flag}(?![{WORD}])(?:=|[{SPACE}]+)){unmasked}({value})"),
        ),
        rule(
            Secret::Whole,
            &format!(
                "{start}(?:gh[pousr]_[A-Za-z0-9]{{8,}}|github_pat_[A-Za-z0-9_]{{8,}}\
                 |sk-[A-Za-z0-9_-]{{8,}}|AIza[0-9A-Za-z_-]{{10,}}|AKIA[0-9A-Z]{{8,}}\
                 |xox[baprs]-[A-Za-z0-9-]{{8,}}|eyJ[A-Za-z0-9_-]{{8,}}{jwt})"
            ),
        ),
    ]
}

static STRICT: LazyLock<[Rule; 6]> = LazyLock::new(|| {
    let edge = format!("(?:(?<=[{WORD}])(?![{WORD}])|(?<![{WORD}])(?=[{WORD}]))");
    let first_words = any_case(&format!("(?:[{A_TO_Z}0-9_]*[_-])?"));
    rules(
        &format!("(?<![{WORD}])"),
        &format!("{edge}{first_words}"),
        "++",
        r"\.[A-Za-z0-9_-]{8,}(?:\.[A-Za-z0-9_-]+)?",
    )
});

/// The same secrets in the middle of a word too. An unquoted value is one character here, so that it
/// does not take the next name with it. A JWT needs no dot, because the search for one at each `eyJ`
/// of a long word takes too long.
static LOOSE: LazyLock<[Rule; 6]> = LazyLock::new(|| rules("", "", "", r"(?:\.[A-Za-z0-9_-]+)*"));

/// What [`Values`] needs to walk through brackets. Each but `atoms` matches where the search starts.
struct Brackets {
    atoms: Pattern,
    inside: Pattern,
    openers: Pattern,
    closers: Pattern,
    closer_step: Pattern,
}

static BRACKETS: LazyLock<Brackets> = LazyLock::new(|| {
    let atom = &*ATOM;
    let row = |bracket: &str| {
        Pattern::new(&format!(
            r"\G{bracket}(?:(?:{atom})*+{bracket}){{0,{MAX_DEPTH}}}+"
        ))
    };
    Brackets {
        atoms: Pattern::new(&format!("(?:{atom})++")),
        inside: Pattern::new(&format!(r"\G(?:{atom}|{})*+", nested(PATTERN_DEPTH))),
        openers: row(r"[{\[]"),
        closers: row(r"[}\]]"),
        closer_step: Pattern::new(&format!(r"\G(?:{atom})*+[}}\]]")),
    }
});

/// The brackets of a text that starts with one, without those in its strings.
fn brackets(text: &str) -> Result<Vec<u8>, GaveUp> {
    let mut found = Vec::new();
    let mut pos = 0;
    while let Some(atoms) = BRACKETS.atoms.find(text, pos)? {
        found.extend(&text.as_bytes()[pos..atoms.start]);
        pos = atoms.end;
    }
    found.extend(&text.as_bytes()[pos..]);
    Ok(found)
}

fn closer_of(opener: u8) -> u8 {
    if opener == b'{' { b'}' } else { b']' }
}

/// Whether each bracket is closed by one of its own kind. As many must open as close.
fn is_paired(text: &str) -> Result<bool, GaveUp> {
    if !text.contains(['{', '}']) || !text.contains(['[', ']']) {
        return Ok(true);
    }
    let mut expected = Vec::new();
    for bracket in brackets(text)? {
        if matches!(bracket, b'{' | b'[') {
            expected.push(closer_of(bracket));
        } else if expected.pop() != Some(bracket) {
            return Ok(false);
        }
    }
    Ok(expected.is_empty())
}

/// Finds the end of values whose brackets lie too deep for a pattern, or do not fit each other.
struct Values<'t> {
    text: &'t str,
    /// Before this place no bracket finds its partner, so that nothing is searched twice.
    broken_until: usize,
}

impl Values<'_> {
    /// The end of the value that starts here. If it has none, the end of its line.
    fn end(&mut self, start: usize) -> Result<usize, GaveUp> {
        if start >= self.broken_until
            && let Some(closed) = self.scan(start)?
        {
            return Ok(closed);
        }
        let line = self.text[start..].find(['\r', '\n']);
        Ok(line.map_or(self.text.len(), |length| start + length))
    }

    fn scan(&mut self, start: usize) -> Result<Option<usize>, GaveUp> {
        let text = self.text;
        let mut open = Vec::new();
        let mut pos = start;
        while let Some(bracket @ (b'{' | b'[' | b'}' | b']')) = text.as_bytes().get(pos) {
            let end;
            if matches!(bracket, b'{' | b'[') {
                end = BRACKETS.openers.end(text, pos)?;
                open.extend(brackets(&text[pos..end])?);
                if open.len() > MAX_DEPTH {
                    return Ok(Some(text.len()));
                }
            } else {
                end = BRACKETS.closers.end(text, pos)?;
                let closers = brackets(&text[pos..end])?;
                let expected = open.iter().rev().map(|opener| closer_of(*opener));
                if !closers.iter().copied().zip(expected).all(|(a, b)| a == b) {
                    break;
                }
                if closers.len() == open.len() {
                    return Ok(Some(end));
                }
                if closers.len() > open.len() {
                    for _ in &open {
                        pos = BRACKETS.closer_step.end(text, pos)?;
                    }
                    return Ok(Some(pos));
                }
                open.truncate(open.len() - closers.len());
            }
            pos = BRACKETS.inside.end(text, end)?;
            if pos == text.len() || !is_paired(&text[end..pos])? {
                break;
            }
        }
        self.broken_until = pos;
        Ok(None)
    }
}

impl Rule {
    /// All that the rule hides, one after the other.
    fn hits(&self, text: &str) -> Result<Vec<Hit>, GaveUp> {
        let mut hits = Vec::new();
        let mut values = Values {
            text,
            broken_until: 0,
        };
        let mut groups = self.pattern.groups();
        let mut pos = 0;
        while let Some(found) = groups.find(text, pos)? {
            let mut hit = Hit {
                start: found.start,
                name_end: found.start,
                secret: found.start,
                end: found.end,
            };
            match self.secret {
                Secret::Whole => {}
                Secret::Login => hit.secret += "://".len(),
                Secret::Bearer | Secret::Value => {
                    let group = |number| groups.get(number).ok_or(GaveUp);
                    hit.name_end = group(1)?.end;
                    hit.secret = group(2)?.start;
                }
            }
            if matches!(self.secret, Secret::Value) {
                let value = &text[hit.secret..hit.end];
                if value.starts_with(['{', '[']) && (value.len() == 1 || !is_paired(value)?) {
                    hit.end = values.end(hit.secret)?;
                }
            }
            pos = hit.end;
            hits.push(hit);
        }
        Ok(hits)
    }

    fn mask(&self, text: &str) -> Result<String, GaveUp> {
        let mut masked = String::with_capacity(text.len());
        let mut pos = 0;
        for hit in self.hits(text)? {
            masked.push_str(&text[pos..hit.start]);
            match self.secret {
                Secret::Whole => masked.push_str(MASK),
                Secret::Login => masked.extend(["://", MASK, "@"]),
                Secret::Bearer => masked.extend([&text[hit.start..hit.name_end], " ", MASK]),
                Secret::Value => {
                    let prefix = &text[hit.start..hit.secret];
                    let value = &text[hit.secret..hit.end];
                    let quote = if value.starts_with(['{', '[']) {
                        let name = prefix.trim_end_matches(pystr::is_space);
                        let name = name.trim_end_matches([':', '=']);
                        let name = name.trim_end_matches(pystr::is_space);
                        QUOTES.into_iter().find(|quote| name.ends_with(quote))
                    } else {
                        quote_at_start(value)
                    };
                    let quote = quote.unwrap_or_default();
                    masked.extend([prefix, quote, MASK, quote]);
                }
            }
            pos = hit.end;
        }
        masked.push_str(&text[pos..]);
        Ok(masked)
    }
}

fn quote_at_start(value: &str) -> Option<&'static str> {
    QUOTES.into_iter().find(|quote| value.starts_with(quote))
}

fn mask(text: &str) -> Result<String, GaveUp> {
    let mut masked = text.to_owned();
    for rule in &*STRICT {
        masked = rule.mask(&masked)?;
    }
    Ok(masked)
}

// Secrets that a U+FFFD splits.

/// Something that a pattern found: where it starts, where its hidden part starts and where it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) start: usize,
    pub(super) secret: usize,
    pub(super) end: usize,
}

/// What the rules hide, one after the other, as [`mask`] does.
fn spans(rules: &[Rule], text: &str) -> Result<Vec<Span>, GaveUp> {
    let mut found = Vec::new();
    let mut text = text.to_owned();
    for rule in rules {
        let mut masked = String::with_capacity(text.len());
        let mut pos = 0;
        for hit in rule.hits(&text)? {
            let quote = quote_at_start(&text[hit.secret..]).map_or(0, str::len);
            let span = Span {
                start: hit.start,
                secret: hit.secret + quote,
                end: hit.end - quote,
            };
            // A NUL stands for each hidden byte, so that each place in the text stays the same.
            masked.push_str(&text[pos..span.secret]);
            masked.extend(std::iter::repeat_n('\0', span.end - span.secret));
            pos = span.end;
            found.push(span);
        }
        masked.push_str(&text[pos..]);
        text = masked;
    }
    Ok(found)
}

fn strict_spans(text: &str) -> Result<Vec<Span>, GaveUp> {
    spans(&*STRICT, text)
}

fn loose_spans(text: &str) -> Result<Vec<Span>, GaveUp> {
    let mut found = Vec::new();
    for rule in LOOSE.chunks(1) {
        found.extend(spans(rule, text)?);
    }
    Ok(found)
}

/// The ranges in order, with those joined that touch each other.
fn merged(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// How many of the sorted places lie before this one.
fn count_before(places: &[usize], place: usize) -> usize {
    places.partition_point(|each| *each < place)
}

/// The first and the last line that each span touches.
fn touched(lines: &[String], line_end: &str, spans: &[Span]) -> Vec<(usize, usize)> {
    let mut starts = vec![0];
    let mut next = 0;
    for line in lines {
        next += line.len() + line_end.len();
        starts.push(next);
    }
    let line_of = |place: usize| count_before(&starts, place + 1) - 1;
    spans
        .iter()
        .map(|span| (line_of(span.start), line_of(span.end - 1)))
        .collect()
}

fn with_odd_as(lines: &[String], with: &str) -> Vec<String> {
    lines.iter().map(|line| line.replace(ODD, with)).collect()
}

/// The numbers of the lines that show a secret or a path only to a reader of their U+FFFD
/// characters.
///
/// One may split a word, so this reads the text without them. One may stand between two words, so
/// this reads each as a space too. `strict` finds what the mask hides. `loose` finds it in the
/// middle of a word too, which counts only where a U+FFFD stood in it, because the word may have
/// started there.
pub(super) fn lines_that_show(
    lines: &[String],
    line_end: &str,
    strict: impl Fn(&str) -> Result<Vec<Span>, GaveUp>,
    loose: impl Fn(&str) -> Result<Vec<Span>, GaveUp>,
) -> Result<BTreeSet<usize>, GaveUp> {
    let text = lines.join(line_end);
    let plain = with_odd_as(lines, "");
    let joined = plain.join(line_end);
    // Where the U+FFFD characters stood in the joined text.
    let odd: Vec<usize> = text
        .match_indices(ODD)
        .enumerate()
        .map(|(count, (at, _))| at - count * ODD.len())
        .collect();
    // Moves spans of a text that has `width` bytes for each U+FFFD to the joined text.
    let without_odd = |spans: Vec<Span>, width: usize| {
        let marks: Vec<usize> = odd.iter().zip(0..).map(|(at, n)| at + n * width).collect();
        let moved = move |place: usize| place - width * count_before(&marks, place);
        spans.into_iter().map(move |span| Span {
            start: moved(span.start),
            secret: moved(span.secret),
            end: moved(span.end),
        })
    };
    let hidden = without_odd(strict(&text)?, ODD.len());
    let hidden = merged(hidden.map(|span| (span.secret, span.end)).collect());
    let is_shown = |span: &Span| {
        let before = hidden.partition_point(|(start, _)| *start <= span.secret);
        before == 0 || hidden[before - 1].1 < span.end
    };
    let is_odd = |span: &Span| count_before(&odd, span.start) < count_before(&odd, span.end);
    let mut found = strict(&joined)?;
    found.extend(without_odd(strict(&text.replace(ODD, " "))?, 1));
    found.extend(loose(&joined)?.into_iter().filter(is_odd));
    found.retain(is_shown);
    Ok(touched(&plain, line_end, &found)
        .into_iter()
        .flat_map(|(first, last)| first..=last)
        .collect())
}

/// [`super::private_paths`] reads a path after a tag or a star in another way when nothing closes it.
static WRAPPED: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(&format!(
        r"<([{WORD}.-]+)>[^<]*</\1>|\*(?=[^{SPACE}*])[^*]*\*"
    ))
});

fn wrapped_spans(text: &str) -> Result<Vec<Span>, GaveUp> {
    let mut found = Vec::new();
    let mut pos = 0;
    while let Some(Range { start, end }) = WRAPPED.find(text, pos)? {
        found.push(Span {
            start,
            secret: start,
            end,
        });
        pos = end;
    }
    Ok(found)
}

/// Whether the span takes with it the start of something that stands behind a U+FFFD.
///
/// A value without quotes goes on to the next space. The rest of what it cut, such as `Support/x`,
/// then stays readable.
fn cuts_the_next(text: &str, span: &Span) -> bool {
    let secret = &text[span.secret..span.end];
    // As in 0.3.1, the last character of the text counts as the one before the first.
    let before = text[..span.secret].chars().next_back();
    let before = before.or_else(|| text.chars().next_back());
    let after = &text[span.end..];
    secret.contains(ODD)
        && !matches!(before, Some('"' | '\''))
        && !secret.starts_with(['{', '['])
        && !(after.is_empty() || after.starts_with('\n'))
}

fn redact(lines: &[String], line_end: &str) -> Result<String, GaveUp> {
    let text = lines.join(line_end);
    if !text.contains(ODD) {
        return mask(&text);
    }
    let mut shown = lines_that_show(lines, line_end, strict_spans, loose_spans)?;
    let mut cut = strict_spans(&text)?;
    cut.retain(|span| cuts_the_next(&text, span));
    for (first, last) in touched(lines, line_end, &cut) {
        shown.extend(first..=last);
    }
    if shown.is_empty() {
        return mask(&text);
    }
    // A line that goes away can hold what a later mask needs to hide something in the next line,
    // such as the name of a secret. Then both go. A later mask may read all lines as one.
    let mut together = Vec::new();
    for odd in [ODD, "", " "] {
        let each = with_odd_as(lines, odd);
        let joined = each.join(line_end);
        let mut readings = vec![joined.replace(['\r', '\n'], " "), joined];
        readings.dedup();
        for reading in &readings {
            let mut spans = strict_spans(reading)?;
            spans.extend(loose_spans(reading)?);
            spans.extend(wrapped_spans(reading)?);
            together.extend(touched(&each, line_end, &spans));
        }
    }
    for (first, last) in merged(together) {
        if shown.range(first..=last).next().is_some() {
            shown.extend(first..=last);
        }
    }
    let mut kept = Vec::new();
    let mut from = 0;
    let numbered: Vec<bool> = (0..lines.len()).map(|line| shown.contains(&line)).collect();
    for run in numbered.chunk_by(|one, next| one == next) {
        let to = from + run.len();
        kept.push(if run[0] {
            MASK.to_owned()
        } else {
            mask(&lines[from..to].join(line_end))?
        });
        from = to;
    }
    Ok(kept.join(line_end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_that_is_no_text_can_be_stored() {
        assert_eq!(decode_output(b"a\0b\xff c"), "a\u{fffd}b\u{fffd} c");
    }

    #[test]
    fn a_nul_never_shows_the_secret_behind_it() {
        assert_eq!(redact_lines(&["token=\0hunter2 x"], " "), MASK);
        assert_eq!(redact_secrets("token=\0hunter2 x"), MASK);
    }

    #[test]
    fn lines_are_read_as_one_text_but_go_away_alone() {
        let lines = ["password:", "hunter2", "a gh\u{fffd}p_abcdefgh1234", "end"];
        assert_eq!(
            redact_lines(&lines, " "),
            "password: [REDACTED] [REDACTED] end"
        );
        assert_eq!(redact_lines(&[], " "), "");
    }

    #[test]
    fn a_text_that_is_too_much_goes_away_whole() {
        let key = |length: usize| format!("see -----BEGIN PRIVATE KEY-----{}", "a".repeat(length));
        assert_eq!(redact_secrets(&key(1_000_000)), "see [REDACTED]");
        assert_eq!(redact_secrets(&key(11_000_000)), MASK);
        let command = Argv::try_from(vec!["echo".to_owned(), key(11_000_000)]);
        assert_eq!(redact_command(&command.unwrap()), MASK);
    }
}
