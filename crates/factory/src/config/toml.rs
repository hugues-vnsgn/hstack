//! TOML reading that matches Python's `tomllib` for the factory configs.

use std::collections::HashMap;

use num_bigint::BigInt;
use num_traits::ToPrimitive;
use toml_parser::decoder::ScalarKind;
use toml_parser::lexer::{Token, TokenKind};
use toml_parser::parser::{Event, EventKind, ValidateWhitespace};
use toml_parser::{ParseError, Source};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    String(String),
    Integer(BigInt),
    Float(f64),
    Boolean(bool),
    DateTime,
    Array(Vec<Value>),
    Table(Table),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Table {
    entries: Vec<(String, Value)>,
}

impl Table {
    pub(crate) fn new(entries: Vec<(String, Value)>) -> Self {
        Self { entries }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    pub(crate) fn contains_key(&self, key: &str) -> bool {
        self.entries.iter().any(|(name, _)| name == key)
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| name.as_str())
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }
}

pub(crate) fn parse_toml(text: &str) -> Result<Table, String> {
    if text.starts_with('\u{feff}') {
        return Err("BOM is not allowed at the start of a TOML document".to_string());
    }
    let source = Source::new(text);
    let tokens: Vec<Token> = source.lex().collect();
    validate_toml_10(&source, &tokens)?;

    let mut events: Vec<Event> = Vec::new();
    let mut parse_errors: Vec<ParseError> = Vec::new();
    {
        let mut receiver = ValidateWhitespace::new(&mut events, source);
        toml_parser::parser::parse_document(&tokens, &mut receiver, &mut parse_errors);
    }
    if let Some(error) = parse_errors.first() {
        return Err(error.description().to_string());
    }

    let mut replacements: Vec<(usize, usize, Replacement)> = Vec::new();
    for event in &events {
        if event.kind() == EventKind::SimpleKey
            && event.encoding().is_none()
            && let Some(raw) = source.get(event.span())
            && raw
                .as_str()
                .chars()
                .any(|ch| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
        {
            return Err("invalid bare key".to_string());
        }
        if event.kind() != EventKind::Scalar {
            continue;
        }
        if event.encoding().is_some() {
            continue;
        }
        let Some(raw) = source.get(event.span()) else {
            continue;
        };
        let mut decoded = String::new();
        let mut decode_errors: Vec<ParseError> = Vec::new();
        let kind = raw.decode_scalar(&mut decoded, &mut decode_errors);
        if let Some(error) = decode_errors.first() {
            return Err(error.description().to_string());
        }
        let span = event.span();
        match kind {
            ScalarKind::Integer(_) => {
                let Some(number) = parse_integer_literal(raw.as_str()) else {
                    continue;
                };
                if number.to_i64().is_some() {
                    continue;
                }
                let marker = format!("@hstack-bigint-{}@{}", replacements.len(), number);
                replacements.push((
                    span.start(),
                    span.end(),
                    Replacement::BigInt { marker, number },
                ));
            }
            ScalarKind::Float => {
                let cleaned: String = raw.as_str().chars().filter(|ch| *ch != '_').collect();
                if let Ok(number) = cleaned.parse::<f64>()
                    && number.is_infinite()
                {
                    let text = if number.is_sign_negative() {
                        "-inf".to_string()
                    } else {
                        "inf".to_string()
                    };
                    replacements.push((span.start(), span.end(), Replacement::Text(text)));
                }
            }
            ScalarKind::DateTime if !has_required_seconds(raw.as_str()) => {
                return Err("time is missing seconds".to_string());
            }
            _ => {}
        }
    }
    replacements.sort_by_key(|(start, _, _)| *start);

    let mut special: HashMap<String, BigInt> = HashMap::new();
    let rewritten = if replacements.is_empty() {
        text.to_string()
    } else {
        let mut out = String::with_capacity(text.len() + replacements.len() * 24);
        let mut last = 0;
        for (start, end, replacement) in replacements {
            out.push_str(&text[last..start]);
            match replacement {
                Replacement::BigInt { marker, number } => {
                    out.push('"');
                    out.push_str(&marker);
                    out.push('"');
                    special.insert(marker, number);
                }
                Replacement::Text(value) => out.push_str(&value),
            }
            last = end;
        }
        out.push_str(&text[last..]);
        out
    };

    let parsed: toml::Table = toml::from_str(&rewritten).map_err(|err| err.to_string())?;
    let mut entries = Vec::with_capacity(parsed.len());
    for (key, value) in &parsed {
        entries.push((key.clone(), convert_value(value, &special)));
    }
    Ok(Table::new(entries))
}

enum Replacement {
    BigInt { marker: String, number: BigInt },
    Text(String),
}

fn has_required_seconds(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let time_start = if bytes.len() > 10 && matches!(bytes[10], b'T' | b't' | b' ') {
        Some(11)
    } else if bytes.len() >= 3 && bytes[2] == b':' {
        Some(0)
    } else {
        None
    };
    match time_start {
        Some(start) => bytes.get(start + 5) == Some(&b':'),
        None => true,
    }
}

fn validate_toml_10(source: &Source<'_>, tokens: &[Token]) -> Result<(), String> {
    let mut contexts: Vec<TokenKind> = Vec::new();
    let mut previous_significant: Option<TokenKind> = None;
    for token in tokens {
        let kind = token.kind();
        match kind {
            TokenKind::LeftCurlyBracket | TokenKind::LeftSquareBracket => {
                contexts.push(kind);
            }
            TokenKind::RightCurlyBracket => {
                if contexts.last() == Some(&TokenKind::LeftCurlyBracket) {
                    if previous_significant == Some(TokenKind::Comma) {
                        return Err("trailing comma in inline table".to_string());
                    }
                    contexts.pop();
                }
            }
            TokenKind::RightSquareBracket => {
                if contexts.last() == Some(&TokenKind::LeftSquareBracket) {
                    contexts.pop();
                }
            }
            TokenKind::Newline => {
                if contexts.last() == Some(&TokenKind::LeftCurlyBracket) {
                    return Err("newline in inline table".to_string());
                }
                continue;
            }
            TokenKind::Whitespace | TokenKind::Comment => continue,
            TokenKind::BasicString => {
                if let Some(raw) = source.get(token.span()) {
                    let text = raw.as_str();
                    if let Some(content) = text.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                    {
                        check_basic_escapes(content)?;
                    }
                }
            }
            TokenKind::MlBasicString => {
                if let Some(raw) = source.get(token.span()) {
                    let text = raw.as_str();
                    if let Some(content) = text
                        .strip_prefix("\"\"\"")
                        .and_then(|s| s.strip_suffix("\"\"\""))
                    {
                        check_basic_escapes(content)?;
                    }
                }
            }
            TokenKind::Atom => {
                if let Some(raw) = source.get(token.span())
                    && !raw.as_str().is_ascii()
                {
                    return Err("invalid unquoted token".to_string());
                }
            }
            _ => {}
        }
        previous_significant = Some(kind);
    }
    Ok(())
}

fn check_basic_escapes(content: &str) -> Result<(), String> {
    let mut chars = content.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            continue;
        }
        if let Some(next) = chars.next()
            && (next == 'e' || next == 'x')
        {
            return Err(format!("unsupported escape \\{next}"));
        }
    }
    Ok(())
}

fn parse_integer_literal(raw: &str) -> Option<BigInt> {
    let (negative, body) = if let Some(rest) = raw.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix('+') {
        (false, rest)
    } else {
        (false, raw)
    };
    let (radix, digits) = if let Some(rest) = body.strip_prefix("0x") {
        (16, rest)
    } else if let Some(rest) = body.strip_prefix("0o") {
        (8, rest)
    } else if let Some(rest) = body.strip_prefix("0b") {
        (2, rest)
    } else {
        (10, body)
    };
    if digits.is_empty() {
        return None;
    }
    let digits: String = digits.chars().filter(|ch| *ch != '_').collect();
    let value = BigInt::parse_bytes(digits.as_bytes(), radix)?;
    Some(if negative { -value } else { value })
}

fn convert_value(value: &toml::Value, special: &HashMap<String, BigInt>) -> Value {
    match value {
        toml::Value::String(text) => match special.get(text) {
            Some(number) => Value::Integer(number.clone()),
            None => Value::String(text.clone()),
        },
        toml::Value::Integer(number) => Value::Integer(BigInt::from(*number)),
        toml::Value::Float(number) => Value::Float(*number),
        toml::Value::Boolean(flag) => Value::Boolean(*flag),
        toml::Value::Datetime(_) => Value::DateTime,
        toml::Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| convert_value(item, special))
                .collect(),
        ),
        toml::Value::Table(table) => Value::Table(convert_table(table, special)),
    }
}

fn convert_table(table: &toml::Table, special: &HashMap<String, BigInt>) -> Table {
    let mut entries = Vec::with_capacity(table.len());
    for (key, value) in table {
        entries.push((key.clone(), convert_value(value, special)));
    }
    Table::new(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_value(text: &str) -> Result<Value, String> {
        let table = parse_toml(text)?;
        table
            .get("x")
            .cloned()
            .ok_or_else(|| "missing x".to_string())
    }

    #[test]
    fn parses_big_integers_and_keeps_bools_separate() {
        let cases = [
            ("x = 9223372036854775808\n", "9223372036854775808"),
            (
                "x = 999999999999999999999999999999999\n",
                "999999999999999999999999999999999",
            ),
            ("x = -9223372036854775808\n", "-9223372036854775808"),
            ("x = -9223372036854775809\n", "-9223372036854775809"),
            ("x = 0xFFFFFFFFFFFFFFFFFFFF\n", "1208925819614629174706175"),
            ("x = 0o777777777777777777777777\n", "4722366482869645213695"),
            (
                "x = 0b1111111111111111111111111111111111111111111111111111111111111111\n",
                "18446744073709551615",
            ),
        ];
        for (text, expected) in cases {
            match parse_value(text) {
                Ok(Value::Integer(number)) => assert_eq!(number.to_string(), expected),
                other => panic!("{text:?} gave {other:?}"),
            }
        }
        match parse_value("x = true\n") {
            Ok(Value::Boolean(true)) => {}
            other => panic!("bool gave {other:?}"),
        }
    }

    #[test]
    fn rejects_toml_11_constructs_python_rejects() {
        for text in [
            "x = \"\\e\"\n",
            "x = \"\\x41\"\n",
            "x = { a = 1,\n b = 2 }\n",
            "x = { a = 1, }\n",
            "é = 1\n",
            "\u{feff}x = 1\n",
            "x = \"\\ \"\n",
            "x = \"a\x01b\"\n",
            "x = 'a\x01b'\n",
            "x = 1 # \x01\n",
            "x = 07:32\n",
            "x = 1979-05-27T07:32Z\n",
            "x = 0X1\n",
            "x = 1__0\n",
            "a+b = 1\n",
            "x = nan(1)\n",
            "x = 07:32:00Z\n",
            "x = 07:32:00+01:00\n",
        ] {
            let result = parse_toml(text);
            assert!(result.is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn accepts_toml_10_constructs_python_accepts() {
        for text in [
            "x = { a = [1,\n2] }\n",
            "x = { a = [1,] }\n",
            "x = [1,]\n",
            "x = \"\\u0000\"\n",
            "x = 1979-05-27T07:32:00Z\n",
            "x = +1\n",
            "x = inf\n",
            "x = -nan\n",
            "x = 1e400\n",
            "x = -1e400\n",
            "x = 1e-400\n",
            "x = \"a\tb\"\n",
            "x = 1 # \t ok\n",
            "x = 1979-05-27 07:32:00Z\n",
            "\"é\" = 1\n",
            "'a.b' = 1\n",
            "x = [{a=1}]\n",
            "x = \"\"\"a\"\"\"\"\n",
            "x = \"\"\"a\\\n   b\"\"\"\n",
            "a . b = 1\n",
            "x = { a = 1 } # ok\n",
            "\"\" = 1\n",
            "a-b_1 = 1\n",
            "x = 1979-05-27T07:32:00z\n",
            "x = 1979-05-27t07:32:00z\n",
            "x = 1979-05-27T07:32:00.123456789+01:00\n",
            "x = 1979-05-27\n",
            "x = \"\"\"a\\   \n   b\"\"\"\n",
        ] {
            let result = parse_toml(text);
            assert!(result.is_ok(), "{text:?} was rejected: {result:?}");
        }
    }
}
