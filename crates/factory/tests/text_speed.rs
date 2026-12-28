//! The hiding code reads what a worker wrote, so no text may keep it busy for long.
//!
//! From the tests of `test_drivers.py` that count time. What the same texts become is asked in
//! `text_parity.rs`.

use std::time::{Duration, Instant};

use hstack_factory::text::redact::redact_secrets;

/// How long one text may take that is not linear, before the test says so.
const PATIENCE: Duration = Duration::from_secs(10);

/// Compares four texts with one that is four times as long. Linear code needs the same for both.
///
/// A busy computer can only add time, so the best run of each side counts.
fn is_linear(text: impl Fn(usize) -> String) -> bool {
    let (small, large) = (text(1), text(4));
    let (mut four_small, mut one_large) = (Duration::MAX, Duration::MAX);
    let started = Instant::now();
    let mut rounds = 0;
    while rounds < 5 || one_large >= 2 * four_small {
        if started.elapsed() > PATIENCE {
            return false;
        }
        let begin = Instant::now();
        for _ in 0..4 {
            redact_secrets(&small);
        }
        let middle = Instant::now();
        redact_secrets(&large);
        four_small = four_small.min(middle - begin);
        one_large = one_large.min(middle.elapsed());
        rounds += 1;
    }
    true
}

/// The texts whose time grows faster than their length.
fn slow(texts: &[(&str, &str, &str)], characters: usize) -> Vec<String> {
    let build = |(head, unit, tail): (&str, &str, &str), times: usize| {
        let count = characters / 4 / unit.chars().count() * times;
        format!("{head}{}{tail}", unit.repeat(count))
    };
    let slow = texts
        .iter()
        .filter(|text| !is_linear(|times| build(**text, times)));
    slow.map(|(head, unit, tail)| format!("{head} {unit} {tail}"))
        .collect()
}

const NONE: [String; 0] = [];

#[test]
fn long_runs_take_linear_time() {
    let runs = [
        "-",
        "--a",
        "_",
        "\\\"",
        "\\",
        "\"",
        "'",
        "\"'\\",
        "a_",
        "a-",
        "bearer ",
        "://a:",
        "-----END ",
    ];
    assert_eq!(slow(&runs.map(|run| ("", run, "")), 200_000), NONE);
    assert_eq!(slow(&[("://", "a:", "")], 200_000), NONE);
}

#[test]
fn a_long_value_after_a_name_takes_linear_time() {
    let texts = [
        ("token=\"", "\\\"", ""),
        ("token=\\\"", "\\\\", ""),
        ("token=\\\"", "\\\\\\\"", ""),
        ("token='", "\\'", ""),
        ("\"token\": \"", "a", ""),
        ("", "token=\"", ""),
        ("", "token=\\\"", ""),
        ("", "--token ", ""),
        ("--api-key \"", "\\\"", ""),
        ("--token", " ", ""),
        ("token=", "a", ""),
    ];
    assert_eq!(slow(&texts, 200_000), NONE);
}

#[test]
fn many_odd_characters_take_linear_time() {
    let units = [
        "\u{fffd}",
        "eyJ\u{fffd}",
        "ghp_\u{fffd}abcdefgh ",
        "token\u{fffd}=[",
        "a\u{fffd}\n",
    ];
    assert_eq!(slow(&units.map(|unit| ("", unit, "")), 200_000), NONE);
}

#[test]
fn nested_values_take_linear_time() {
    let deep = |inside: &str| format!("token={}{inside}\n", "[".repeat(17));
    let (open, closed) = (deep(""), deep(&"]".repeat(16)));
    let (quoted, lettered) = (deep("\""), format!("token={}\"a\n", "[".repeat(18)));
    let head = format!("token={}", "[".repeat(17));
    let pairs = format!("{}{}", "[".repeat(15), "]".repeat(15));
    let texts = [
        ("{\"token\": ", "[", ""),
        ("{\"token\": ", "{", ""),
        ("{\"token\": [", "\"a\",", "\"a\"]}"),
        ("{\"token\": [", "\"a\",", ""),
        ("", "{\"token\": [", ""),
        ("{\"token\": [", "{\"a\":1},", "{}]}"),
        ("{\"token\": ", "[[],", "]}"),
        ("{\"token\": [", "\\\"", ""),
        ("{\"token\": [\\\"", "a", ""),
        ("{\"token\": [\"", "a", ""),
        ("{'token': [", "'\\'", ""),
        ("token=", "{[", ""),
        ("token=", "[}", ""),
        ("token=", "[a", ""),
        ("token=[", "{]", ""),
        ("", "token=[aaa", ""),
        ("", &open, ""),
        ("", &closed, ""),
        ("", &quoted, ""),
        ("", &lettered, ""),
        ("", "token={\"\n", ""),
        ("", "token={\n", ""),
        ("", "token={] ", ""),
        ("", "token=[ ", ""),
        ("{\"token\": {", "\"a\": {\"b\": [1]}, ", ""),
        (&head, "{\"a\": [1]}, ", ""),
        ("token=[", &pairs, "]"),
    ];
    assert_eq!(slow(&texts, 200_000), NONE);

    let opened_and_closed = |open: &str, close: &str, count: usize| {
        is_linear(|times| {
            let (open, close) = (open.repeat(count * times), close.repeat(count * times));
            format!("{{\"token\": {open}{close}}}")
        })
    };
    assert!(opened_and_closed("[", "]", 25_000));
    assert!(opened_and_closed("{[", "]}", 12_500));
}

#[test]
fn many_values_take_linear_time_and_each_goes_away() {
    let around = |open: &str, close: &str, count: usize, inside: &str| {
        format!("{}{inside}{}", open.repeat(count), close.repeat(count))
    };
    for unit in [
        format!("\"token\": {}, ", around("[", "]", 16, "")),
        "\"token\": {\"a\": 1}, ".to_owned(),
        format!("\"token\": {}, ", around("[", "]", 17, "\"s\"")),
        format!("token={} ", around("[a", "a]", 17, "")),
        format!("token={}\n", around("[a", "a]", 63, "")),
        "token=[] ".to_owned(),
        "token={} ".to_owned(),
        "--token [x] ".to_owned(),
        "token=abc ".to_owned(),
    ] {
        let count = 200_000 / unit.len();
        let hidden = redact_secrets(&unit);
        assert!(hidden.contains("[REDACTED]"), "{hidden}");
        assert!(
            redact_secrets(&unit.repeat(count)) == hidden.repeat(count),
            "{unit}"
        );
        assert!(is_linear(|times| unit.repeat(count / 4 * times)), "{unit}");
    }
}
