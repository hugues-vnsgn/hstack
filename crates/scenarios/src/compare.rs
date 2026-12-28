//! Writes an answer down, and finds where two answers differ.

use serde_json::Value;

const LINE: usize = 100;

/// Write JSON with each value on one line if it fits there.
pub(crate) fn render(value: &Value, indent: usize) -> String {
    let short = value.to_string();
    let inner = "  ".repeat(indent + 1);
    let line = |text: String| format!("{inner}{text}");
    let (open, items, close) = match value {
        Value::Array(items) if short.len() + 2 * indent > LINE => (
            '[',
            items
                .iter()
                .map(|item| line(render(item, indent + 1)))
                .collect::<Vec<_>>(),
            ']',
        ),
        Value::Object(fields) if short.len() + 2 * indent > LINE => {
            let field = |(key, item): (&String, &Value)| {
                line(format!(
                    "{}: {}",
                    Value::from(key.as_str()),
                    render(item, indent + 1)
                ))
            };
            ('{', fields.iter().map(field).collect(), '}')
        }
        _ => return short,
    };
    format!(
        "{open}\n{}\n{}{close}",
        items.join(",\n"),
        "  ".repeat(indent)
    )
}

pub(crate) fn differences(wanted: &Value, got: &Value) -> Vec<String> {
    let mut found = Vec::new();
    walk("", wanted, got, &mut found);
    found
}

fn walk(path: &str, wanted: &Value, got: &Value, found: &mut Vec<String>) {
    match (wanted, got) {
        (Value::Object(wanted), Value::Object(got)) => {
            for (key, value) in wanted {
                match got.get(key) {
                    Some(other) => walk(&format!("{path}.{key}"), value, other, found),
                    None => {
                        found.push(format!("{path}.{key}\n    wanted {value}\n    got nothing"))
                    }
                }
            }
            for (key, value) in got.iter().filter(|(key, _)| !wanted.contains_key(*key)) {
                found.push(format!("{path}.{key}\n    wanted nothing\n    got {value}"));
            }
        }
        (Value::Array(wanted), Value::Array(got)) => {
            for (at, pair) in wanted.iter().zip(got).enumerate() {
                walk(&format!("{path}[{at}]"), pair.0, pair.1, found);
            }
            for (at, value) in wanted.iter().enumerate().skip(got.len()) {
                found.push(format!("{path}[{at}]\n    wanted {value}\n    got nothing"));
            }
            for (at, value) in got.iter().enumerate().skip(wanted.len()) {
                found.push(format!("{path}[{at}]\n    wanted nothing\n    got {value}"));
            }
        }
        _ if wanted == got => {}
        _ => found.push(format!("{path}\n    wanted {wanted}\n    got    {got}")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{differences, render};

    #[test]
    fn a_written_answer_reads_back_as_the_same_value() {
        let long = "x".repeat(90);
        let value = json!({"a": [1, {"b": long}], "c": {"d": [long, null]}, "e": {}});
        let text = render(&value, 0);
        assert!(text.lines().count() > 5, "{text}");
        let back: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(back, value);
    }

    #[test]
    fn numbers_compare_as_values_and_key_order_does_not_count() {
        let wanted: serde_json::Value = serde_json::from_str(r#"{"a": 1, "b": [1.50]}"#).expect("");
        let got: serde_json::Value = serde_json::from_str(r#"{"b": [1.5], "a": 1}"#).expect("");
        assert_eq!(differences(&wanted, &got), Vec::<String>::new());
    }

    #[test]
    fn each_place_that_differs_is_named_once() {
        let wanted = json!({"runs": [{"state": "VERIFIED"}, 2], "gone": 1});
        let got = json!({"runs": [{"state": "ABORTED"}], "new": 1});
        let mut places: Vec<String> = differences(&wanted, &got)
            .iter()
            .filter_map(|text| text.lines().next().map(str::to_owned))
            .collect();
        places.sort();
        assert_eq!(places, [".gone", ".new", ".runs[0].state", ".runs[1]"]);
    }
}
