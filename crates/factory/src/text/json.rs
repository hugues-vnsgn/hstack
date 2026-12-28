//! JSON as 0.3.1 reads and writes it.
//!
//! The bytes count: a hash of this text names a folder of the dependency cache, and a run that one
//! program began can go on in the other.
//!
//! The reader is our own, because `serde_json` calls itself for each level. At 1000 levels it takes
//! more than half a megabyte of stack, and the main thread on Windows has only one.

use std::borrow::Cow;
use std::io;

use serde::Serialize;
use serde_json::ser::{Formatter, PrettyFormatter, Serializer};
use serde_json::{Map, Number, Value};

use crate::pystr;

/// Python could not print a value with more levels. A text or a number is a level too.
const MAX_LEVELS: usize = 1000;

/// Python gives up here while it reads, so it does not look for the end of such a value.
const MAX_OPEN: usize = 9998;

/// Why a text is no JSON value that hStack takes.
#[derive(Debug, thiserror::Error)]
pub enum JsonError {
    #[error("{problem} at byte {at}")]
    Syntax { problem: &'static str, at: usize },
    /// A thousand objects or lists in each other. Python could not print such a value.
    #[error("JSON is nested too deeply")]
    TooDeep,
    #[error("duplicate key {}", crate::pystr::repr(.0))]
    DuplicateKey(String),
}

/// Reads one value from a text that a program or a worker wrote. Of two equal keys the last counts.
///
/// Half of an emoji, such as `"\ud83d"`, is no error but becomes U+FFFD. `NaN` and `Infinity` are
/// refused, and so is a number that is too large, because a [`Value`] cannot hold them. 0.3.1 took
/// them, but nothing writes them.
///
/// # Errors
///
/// If the text is not exactly one value, and if it is nested more than 1000 deep.
pub fn parse(text: &[u8]) -> Result<Value, JsonError> {
    parse_whole(utf8(text)?, EqualKeys::LastCounts)
}

/// Reads one value as [`parse`] does, and refuses an object with two equal keys.
///
/// The Diff Gate reads `package.json` with it, and the ledger all of its own JSON. A file may start
/// with a byte order mark and may be UTF-16, so this takes both.
///
/// # Errors
///
/// As [`parse`], and for a key that an object has twice.
pub fn parse_unique(text: &[u8]) -> Result<Value, JsonError> {
    let utf16 = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let (units, rest) = bytes.as_chunks::<2>();
        if !rest.is_empty() {
            return Err(syntax("half of a UTF-16 character", text.len()));
        }
        let units: Vec<u16> = units.iter().map(|unit| read(*unit)).collect();
        Ok(Cow::Owned(String::from_utf16_lossy(&units)))
    };
    let text = match text {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes)?,
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes)?,
        [0xef, 0xbb, 0xbf, rest @ ..] | rest => Cow::Borrowed(utf8(rest)?),
    };
    parse_whole(&text, EqualKeys::Refused)
}

/// Reads the values that stand one after the other in a text, as a program prints them that logs
/// other lines too. What is no value costs the rest of its line. Gives only the objects.
pub fn parse_objects(text: &str) -> Vec<Map<String, Value>> {
    let mut found = Vec::new();
    let mut pos = 0;
    while let Some(ch) = text[pos..].chars().next() {
        if pystr::is_space(ch) {
            pos += ch.len_utf8();
            continue;
        }
        let mut reader = Reader::new(text, pos, EqualKeys::LastCounts);
        let value = reader.value();
        if value.is_ok() || reader.is_at_end {
            pos = reader.pos;
        }
        match value {
            Ok(Value::Object(object)) => found.push(object),
            Ok(_) => {}
            Err(_) => pos = text[pos..].find('\n').map_or(text.len(), |at| pos + at + 1),
        }
    }
    found
}

fn utf8(text: &[u8]) -> Result<&str, JsonError> {
    str::from_utf8(text).map_err(|error| syntax("no UTF-8", error.valid_up_to()))
}

fn syntax(problem: &'static str, at: usize) -> JsonError {
    JsonError::Syntax { problem, at }
}

fn parse_whole(text: &str, equal_keys: EqualKeys) -> Result<Value, JsonError> {
    let mut reader = Reader::new(text, 0, equal_keys);
    reader.skip_space();
    let value = reader.value()?;
    reader.skip_space();
    match reader.peek() {
        Some(_) => Err(reader.problem("more text after the value")),
        None => Ok(value),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EqualKeys {
    LastCounts,
    Refused,
}

/// An object or a list whose end was not read yet.
enum Open {
    Object {
        read: Map<String, Value>,
        key: String,
    },
    List(Vec<Value>),
}

struct Reader<'t> {
    text: &'t str,
    pos: usize,
    equal_keys: EqualKeys,
    /// Whether `pos` stands behind a whole value, even if that one is refused.
    is_at_end: bool,
}

impl<'t> Reader<'t> {
    fn new(text: &'t str, pos: usize, equal_keys: EqualKeys) -> Self {
        Self {
            text,
            pos,
            equal_keys,
            is_at_end: false,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    /// Goes on by one if that byte comes next.
    fn take(&mut self, byte: u8) -> bool {
        let is_next = self.peek() == Some(byte);
        self.pos += usize::from(is_next);
        is_next
    }

    fn skip_space(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.pos += 1;
        }
    }

    fn problem(&self, problem: &'static str) -> JsonError {
        syntax(problem, self.pos)
    }

    /// Reads the value that starts here. If it is nested too deeply or has a key twice, this still
    /// goes on to its end, because [`parse_objects`] continues behind it.
    fn value(&mut self) -> Result<Value, JsonError> {
        let mut open: Vec<Open> = Vec::new();
        let mut fault = None;
        loop {
            let mut value = match self.peek() {
                Some(b'{') => {
                    self.pos += 1;
                    self.skip_space();
                    if self.take(b'}') {
                        Value::Object(Map::new())
                    } else {
                        let key = self.key()?;
                        let read = Map::new();
                        open.push(Open::Object { read, key });
                        if open.len() > MAX_OPEN {
                            return Err(JsonError::TooDeep);
                        }
                        continue;
                    }
                }
                Some(b'[') => {
                    self.pos += 1;
                    self.skip_space();
                    if self.take(b']') {
                        Value::Array(Vec::new())
                    } else {
                        open.push(Open::List(Vec::new()));
                        if open.len() > MAX_OPEN {
                            return Err(JsonError::TooDeep);
                        }
                        continue;
                    }
                }
                Some(b'"') => Value::String(self.string()?),
                _ => self.scalar()?,
            };
            // Closes what ends behind this value.
            loop {
                if open.len() >= MAX_LEVELS {
                    fault = Some(JsonError::TooDeep);
                    // It is refused anyway, and to drop a deep value needs a deep stack.
                    value = Value::Null;
                }
                let Some(last) = open.last_mut() else {
                    self.is_at_end = true;
                    return fault.map_or(Ok(value), Err);
                };
                self.skip_space();
                let is_more = self.take(b',');
                match last {
                    Open::List(items) => {
                        items.push(value);
                        if is_more {
                            self.skip_space();
                            break;
                        }
                        if !self.take(b']') {
                            return Err(self.problem("no comma and no end of the list"));
                        }
                        value = Value::Array(std::mem::take(items));
                    }
                    Open::Object { read, key } => {
                        let name = std::mem::take(key);
                        let is_twice = read.contains_key(&name);
                        if is_twice && self.equal_keys == EqualKeys::Refused && fault.is_none() {
                            fault = Some(JsonError::DuplicateKey(name.clone()));
                        }
                        read.insert(name, value);
                        if is_more {
                            self.skip_space();
                            *key = self.key()?;
                            break;
                        }
                        if !self.take(b'}') {
                            return Err(self.problem("no comma and no end of the object"));
                        }
                        value = Value::Object(std::mem::take(read));
                    }
                }
                open.pop();
            }
        }
    }

    /// Reads a key and all up to its value.
    fn key(&mut self) -> Result<String, JsonError> {
        if self.peek() != Some(b'"') {
            return Err(self.problem("no key"));
        }
        let key = self.string()?;
        self.skip_space();
        if !self.take(b':') {
            return Err(self.problem("no colon after the key"));
        }
        self.skip_space();
        Ok(key)
    }

    fn scalar(&mut self) -> Result<Value, JsonError> {
        for (word, value) in [
            ("null", Value::Null),
            ("true", Value::Bool(true)),
            ("false", Value::Bool(false)),
        ] {
            if self.text[self.pos..].starts_with(word) {
                self.pos += word.len();
                return Ok(value);
            }
        }
        self.number()
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Result<Value, JsonError> {
        let start = self.pos;
        self.take(b'-');
        if !self.take(b'0') && self.digits() == 0 {
            self.pos = start;
            return Err(self.problem("no value"));
        }
        let whole_end = self.pos;
        // Without a digit behind it, a dot or an `e` is no part of the number.
        if self.take(b'.') && self.digits() == 0 {
            self.pos = whole_end;
        }
        let fraction_end = self.pos;
        if self.take(b'e') || self.take(b'E') {
            let _ = self.take(b'-') || self.take(b'+');
            if self.digits() == 0 {
                self.pos = fraction_end;
            }
        }
        let shown = &self.text[start..self.pos];
        if self.pos == whole_end {
            if let Ok(number) = shown.parse::<i64>() {
                return Ok(number.into());
            }
            if let Ok(number) = shown.parse::<u64>() {
                return Ok(number.into());
            }
        }
        let number = shown.parse().ok().and_then(Number::from_f64);
        let number = number.ok_or(syntax("a number that is too large", start))?;
        Ok(Value::Number(number))
    }

    /// Reads the text whose first quote stands here.
    fn string(&mut self) -> Result<String, JsonError> {
        let start = self.pos;
        self.pos += 1;
        let mut read = String::new();
        loop {
            let rest = &self.text[self.pos..];
            let is_special = |byte: u8| matches!(byte, b'"' | b'\\' | 0..=0x1f);
            let Some(plain) = rest.bytes().position(is_special) else {
                return Err(syntax("a text without an end", start));
            };
            read.push_str(&rest[..plain]);
            self.pos += plain;
            if self.take(b'"') {
                return Ok(read);
            }
            if !self.take(b'\\') {
                return Err(self.problem("a control character in a text"));
            }
            read.push(self.escaped()?);
        }
    }

    /// Reads what stands behind a backslash.
    fn escaped(&mut self) -> Result<char, JsonError> {
        let Some(kind) = self.peek() else {
            return Err(self.problem("a text without an end"));
        };
        let plain = match kind {
            b'"' | b'\\' | b'/' => char::from(kind),
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => return self.escaped_unit(),
            _ => return Err(self.problem("an unknown escape")),
        };
        self.pos += 1;
        Ok(plain)
    }

    fn escaped_unit(&mut self) -> Result<char, JsonError> {
        let first = self.unit().ok_or(self.problem("a broken escape"))?;
        let after = self.pos;
        if matches!(first, 0xd800..=0xdbff)
            && self.take(b'\\')
            && let Some(second @ 0xdc00..=0xdfff) = self.unit()
        {
            let both = char::decode_utf16([first, second]).next();
            return Ok(both
                .and_then(Result::ok)
                .unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        self.pos = after;
        Ok(char::from_u32(first.into()).unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    /// Reads `u` and four digits.
    fn unit(&mut self) -> Option<u16> {
        let digits = self.text.get(self.pos..self.pos + 5)?.strip_prefix('u')?;
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        self.pos += 5;
        u16::from_str_radix(digits, 16).ok()
    }
}

/// The value on one line, exactly as Python's `json.dumps` writes it: `", "` and `": "` between the
/// parts, and an escape for each character that is not ASCII.
///
/// # Panics
///
/// If the value holds a map whose keys are no text. No type of this crate does.
pub fn dump(value: &impl Serialize) -> String {
    write(value, OneLine { is_ascii: true })
}

/// The value on one line with the keys of each object in order and every character as it is, as
/// Python's `json.dumps(value, sort_keys=True, ensure_ascii=False)` writes it.
pub fn dump_sorted(value: &Value) -> String {
    let mut value = value.clone();
    value.sort_all_objects();
    write(&value, OneLine { is_ascii: false })
}

/// The value on many lines, as Python's `json.dumps(value, indent=2)` writes it. No line end.
///
/// # Panics
///
/// As [`dump`].
pub fn dump_pretty(value: &impl Serialize) -> String {
    write(value, ManyLines(PrettyFormatter::new()))
}

fn write(value: &impl Serialize, formatter: impl Formatter) -> String {
    let mut written = Vec::new();
    value
        .serialize(&mut Serializer::with_formatter(&mut written, formatter))
        .expect("each key is a text, and a Vec takes every write");
    String::from_utf8(written).expect("only whole characters are written")
}

struct OneLine {
    /// Whether each other character becomes an escape.
    is_ascii: bool,
}

struct ManyLines(PrettyFormatter<'static>);

/// The characters of a text that Python does not write as they are.
fn write_ascii<W: ?Sized + io::Write>(writer: &mut W, fragment: &str) -> io::Result<()> {
    for ch in fragment.chars() {
        if matches!(ch, ' '..='~') {
            writer.write_all(&[ch as u8])?;
        } else {
            for unit in ch.encode_utf16(&mut [0; 2]) {
                write!(writer, "\\u{unit:04x}")?;
            }
        }
    }
    Ok(())
}

impl Formatter for OneLine {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(float(value).as_bytes())
    }

    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        if self.is_ascii {
            write_ascii(writer, fragment)
        } else {
            writer.write_all(fragment.as_bytes())
        }
    }

    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        writer.write_all(if first { b"" } else { b", " })
    }

    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        writer.write_all(if first { b"" } else { b", " })
    }

    fn begin_object_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }
}

impl Formatter for ManyLines {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(float(value).as_bytes())
    }

    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        write_ascii(writer, fragment)
    }

    fn begin_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_array(writer)
    }

    fn end_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_array(writer)
    }

    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_array_value(writer, first)
    }

    fn end_array_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_array_value(writer)
    }

    fn begin_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_object(writer)
    }

    fn end_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_object(writer)
    }

    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_object_key(writer, first)
    }

    fn begin_object_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_object_value(writer)
    }

    fn end_object_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_object_value(writer)
    }
}

/// A finite number as Python's `repr` shows it, such as `1.0`, `1e-07` and `1e+16`.
///
/// `serde_json` finds the same digits. Rust's own `{}` does not, because it rounds a half up.
fn float(value: f64) -> String {
    let number = Number::from_f64(value).expect("no caller has a number that is not finite");
    let shown = number.to_string();
    if let Some((digits, exponent)) = shown.split_once('e') {
        let (sign, power) = exponent.split_at(1);
        return format!("{digits}e{sign}{power:0>2}");
    }
    // Here Python already writes an exponent.
    match shown.split_once("0.0000") {
        Some((sign @ ("" | "-"), digits)) => {
            let (first, rest) = digits.split_at(1);
            let dot = if rest.is_empty() { "" } else { "." };
            format!("{sign}{first}{dot}{rest}e-05")
        }
        _ => shown,
    }
}

/// The value as Python's `str()` shows it, such as `{'a': None}`. Messages for a person hold it.
pub fn python_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => {
            let mut shown = String::new();
            push_repr(&mut shown, value);
            shown
        }
    }
}

/// The value as Python's `repr()` shows it, such as `'a'` or `{'a': None}`.
pub fn repr(value: &Value) -> String {
    match value {
        Value::String(text) => pystr::repr(text),
        _ => python_text(value),
    }
}

fn push_repr(shown: &mut String, value: &Value) {
    match value {
        Value::Null => shown.push_str("None"),
        Value::Bool(true) => shown.push_str("True"),
        Value::Bool(false) => shown.push_str("False"),
        Value::Number(number) => match number.as_f64() {
            Some(value) if number.is_f64() => shown.push_str(&float(value)),
            _ => shown.push_str(&number.to_string()),
        },
        Value::String(text) => shown.push_str(&pystr::repr(text)),
        Value::Array(items) => {
            shown.push('[');
            for (number, item) in items.iter().enumerate() {
                shown.push_str(if number == 0 { "" } else { ", " });
                push_repr(shown, item);
            }
            shown.push(']');
        }
        Value::Object(items) => {
            shown.push('{');
            for (number, (key, item)) in items.iter().enumerate() {
                shown.push_str(if number == 0 { "" } else { ", " });
                shown.push_str(&pystr::repr(key));
                shown.push_str(": ");
                push_repr(shown, item);
            }
            shown.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(text: &str) -> Option<Value> {
        parse(text.as_bytes()).ok()
    }

    #[test]
    fn one_whole_value_is_read() {
        for (text, value) in [
            (
                " {\"a\": [1, -2.5e3, true, false, null]}\r\n\t",
                json!({"a": [1, -2500.0, true, false, null]}),
            ),
            ("[]", json!([])),
            ("{ }", json!({})),
            ("-0", json!(0)),
            ("18446744073709551615", json!(u64::MAX)),
            ("18446744073709551616", json!(18_446_744_073_709_551_616.0)),
            (
                r#""\"\\\/\b\f\n\r\t\u0041é🎉""#,
                json!("\"\\/\u{8}\u{c}\n\r\tAé🎉"),
            ),
            ("\"\u{7f}\"", json!("\u{7f}")),
        ] {
            assert_eq!(read(text), Some(value), "{text}");
        }
    }

    #[test]
    fn what_is_not_one_value_is_refused() {
        for text in [
            "",
            " ",
            "nul",
            "1 2",
            "{} x",
            "01",
            "1.",
            "1.e5",
            ".5",
            "+1",
            "-",
            "1e",
            "[1,]",
            "[1 2]",
            "[",
            "{\"a\":1,}",
            "{\"a\" 1}",
            "{a:1}",
            "{\"a\":1",
            "{,}",
            "\"a",
            "\"a\\",
            "\"\n\"",
            "\"\\x\"",
            "\"\\u12\"",
            "\"\\u+123\"",
            "'a'",
            "\u{a0}1",
            "\u{feff}1",
            "NaN",
            "Infinity",
            "-Infinity",
            "1e400",
        ] {
            assert!(
                matches!(parse(text.as_bytes()), Err(JsonError::Syntax { .. })),
                "{text:?}"
            );
        }
        assert!(parse(b"\"\xff\"").is_err());
    }

    #[test]
    fn half_of_an_emoji_becomes_a_replacement_character() {
        for (text, value) in [
            (r#""\ud83d\ude00""#, "😀"),
            (r#""\ud83d""#, "\u{fffd}"),
            (r#""\udc80.txt""#, "\u{fffd}.txt"),
            (r#""\ud83dA""#, "\u{fffd}A"),
            (r#""\ud83d\n""#, "\u{fffd}\n"),
            (r#""\ud83d\ud83d\ude00""#, "\u{fffd}😀"),
            (r#""\ude00\ud83d""#, "\u{fffd}\u{fffd}"),
        ] {
            assert_eq!(read(text), Some(json!(value)), "{text}");
        }
        assert_eq!(read(r#"{"\ud83d": 1}"#), Some(json!({"\u{fffd}": 1})));
        assert_eq!(read(r#""\ud83d\u12""#), None);
    }

    #[test]
    fn only_the_strict_reader_refuses_equal_keys() {
        for text in [
            r#"{"a": 1, "b": 2, "a": 3}"#,
            r#"[{"x": {"a": 1, "\u0061": 3}}]"#,
        ] {
            assert!(parse(text.as_bytes()).is_ok());
            let refused = parse_unique(text.as_bytes()).unwrap_err();
            assert_eq!(refused.to_string(), "duplicate key 'a'");
        }
        let last = dump(&read(r#"{"a": 1, "b": 2, "a": 3}"#));
        assert_eq!(last, r#"{"a": 3, "b": 2}"#);
        assert!(parse_unique(br#"[{"a": 1}, {"a": 1}]"#).is_ok());
    }

    #[test]
    fn only_the_strict_reader_takes_the_marks_of_a_file() {
        let text = "{\"a\": \"é🎉\"}";
        let bytes = |mark: u16, write: fn(u16) -> [u8; 2]| -> Vec<u8> {
            let units = std::iter::once(mark).chain(text.encode_utf16());
            units.flat_map(write).collect()
        };
        for file in [
            text.as_bytes().to_vec(),
            format!("\u{feff}{text}").into_bytes(),
            bytes(0xfeff, u16::to_le_bytes),
            bytes(0xfeff, u16::to_be_bytes),
        ] {
            assert_eq!(parse_unique(&file).unwrap(), json!({"a": "é🎉"}));
            assert_eq!(parse(&file).is_ok(), file == text.as_bytes());
        }
        let mut cut = bytes(0xfeff, u16::to_le_bytes);
        cut.pop();
        assert!(parse_unique(&cut).is_err());
    }

    /// Runs with a stack that is too small to go down one call per level.
    fn on_a_small_stack(check: fn()) {
        let thread = std::thread::Builder::new().stack_size(512 << 10);
        thread.spawn(check).unwrap().join().unwrap();
    }

    #[test]
    fn depth_is_refused_and_not_followed() {
        on_a_small_stack(|| {
            let lists = |depth: usize, inner: &str| {
                format!("{}{inner}{}", "[".repeat(depth), "]".repeat(depth)).into_bytes()
            };
            assert!(parse(&lists(1000, "")).is_ok());
            assert!(parse(&lists(999, "1")).is_ok());
            for text in [
                lists(1001, ""),
                lists(1000, "1"),
                // Python reads this one to its end, so the reader does too.
                lists(9_000, ""),
                lists(200_000, ""),
                "[".repeat(200_000).into_bytes(),
                format!("{}1{}", "{\"a\":".repeat(50_000), "}".repeat(50_000)).into_bytes(),
            ] {
                assert!(matches!(parse(&text), Err(JsonError::TooDeep)));
                assert!(matches!(parse_unique(&text), Err(JsonError::TooDeep)));
            }
        });
    }

    #[test]
    fn objects_are_found_between_other_lines() {
        for (text, objects) in [
            (
                "log {\"a\":1}\n{\"a\":2} {\"b\":{}}junk {\"c\":3}\n 12 {\"d\":4}\n[1\n{\"e\":5}",
                json!([{"a": 2}, {"b": {}}, {"d": 4}, {"e": 5}]),
            ),
            ("\u{2028}{\"a\":1}", json!([{"a": 1}])),
            ("{\"a\":1", json!([])),
            ("[\"x\"]{\"a\":1}", json!([{"a": 1}])),
            ("", json!([])),
        ] {
            assert_eq!(json!(parse_objects(text)), objects, "{text}");
        }
    }

    #[test]
    fn an_object_inside_of_a_value_that_is_too_deep_is_not_found() {
        on_a_small_stack(|| {
            let deep = format!(
                "{{\"x\":{}{{\"in\":1}}\n{}}}",
                "[\n".repeat(1000),
                "]\n".repeat(1000)
            );
            let found = parse_objects(&format!("{deep} {{\"same\":1}}\n{{\"next\":1}}"));
            assert_eq!(json!(found), json!([{"next": 1}]));
            assert!(parse_objects(&"[\n".repeat(20_000)).is_empty());
        });
    }

    #[test]
    fn a_value_is_written_as_python_writes_it() {
        let value = json!({
            "a": [1, -0.0, 1e-7, 1e16, true, null],
            "é\u{7f}🎉\"\\\n\u{1}": {},
            "l": [],
            "s": "it's",
        });
        assert_eq!(
            dump(&value),
            r#"{"a": [1, -0.0, 1e-07, 1e+16, true, null], "\u00e9\u007f\ud83c\udf89\"\\\n\u0001": {}, "l": [], "s": "it's"}"#
        );
        assert_eq!(
            dump_pretty(&value),
            r#"{
  "a": [
    1,
    -0.0,
    1e-07,
    1e+16,
    true,
    null
  ],
  "\u00e9\u007f\ud83c\udf89\"\\\n\u0001": {},
  "l": [],
  "s": "it's"
}"#
        );
        assert_eq!(
            python_text(&value),
            r#"{'a': [1, -0.0, 1e-07, 1e+16, True, None], 'é\x7f🎉"\\\n\x01': {}, 'l': [], 's': "it's"}"#
        );
        assert_eq!(python_text(&json!("it's")), "it's");
        assert_eq!(python_text(&Value::Null), "None");
        assert_eq!(repr(&json!("it's")), "\"it's\"");
        assert_eq!(repr(&json!(1e-7)), "1e-07");
    }

    #[test]
    fn a_value_with_its_keys_in_order_is_written_as_python_writes_it() {
        let values = json!([
            {"b": [1, -0.0, 1e-7, 1e16, true, null], "a": {"d": "x", "c": {}}, "": []},
            {"é\u{7f}🎉\"\\/": "\n\r\t\u{8}\u{c}\u{1}\u{1f}\u{85}\u{2028}\u{feff}", "Z": 0, "z": 0},
            {"\u{fffd}": 1, "\u{ffff}": 2, "\u{10000}": 3, "10": 4, "9": 5},
            [[{"b": 1, "a": [{"d": 1, "c": 2}]}], u64::MAX, i64::MIN],
            "it's",
        ]);
        let script = "import json, sys
print(json.dumps([json.dumps(value, sort_keys=True, ensure_ascii=False)
    for value in json.loads(sys.argv[1])]))";
        let written = values.as_array().unwrap().iter().map(dump_sorted);
        let ask = || crate::os::testing::ask_python(script, &values);
        let recorded = crate::os::testing::Recorded::of("sorted_json");
        recorded.check("the values", &json!(written.collect::<Vec<_>>()), ask);
    }

    #[test]
    fn a_float_looks_as_in_python() {
        for (number, shown) in [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (0.0001, "0.0001"),
            (0.000_012_5, "1.25e-05"),
            (-0.000_01, "-1e-05"),
            (10.000_01, "10.00001"),
            (1.5e-10, "1.5e-10"),
            (123_456_789_012_345_680.0, "1.2345678901234568e+17"),
            (9_999_999_999_999_998.0, "9999999999999998.0"),
            (1e100, "1e+100"),
            (5e-324, "5e-324"),
            // Half to even, where Rust alone would write a 3 at the end.
            (7_378_697_629_483_821.0 / 4.0, "1844674407370955.2"),
        ] {
            assert_eq!(dump(&number), shown);
        }
    }
}
