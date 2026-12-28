//! The table. A probe that could not run is never shown as blocked.

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The attempt succeeded.
    Worked(String),
    /// Windows refused the attempt, or the cage undid it.
    Blocked(String),
    /// The attempt ran and ended in another error.
    Failed(String),
    NotRun(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Works,
    Blocked,
    ReportOnly,
}

pub struct Row {
    pub name: &'static str,
    pub wanted: Wanted,
    /// Without a cage, then one per cage.
    pub outcomes: Vec<Outcome>,
}

/// An attempt that fails without a cage proves nothing about the cage.
pub fn judge(control: &Outcome, caged: Outcome) -> Outcome {
    match control {
        Outcome::Worked(_) => caged,
        _ => Outcome::NotRun(format!(
            "the control without a cage did not work. In the cage: {}",
            text(&caged)
        )),
    }
}

fn text(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Worked(note) => format!("worked. {note}"),
        Outcome::Blocked(note) => format!("blocked. {note}"),
        Outcome::Failed(note) => format!("failed. {note}"),
        Outcome::NotRun(note) => format!("NOT RUN. {note}"),
    }
}

fn cell(wanted: Wanted, outcome: &Outcome) -> &'static str {
    match (wanted, outcome) {
        (_, Outcome::NotRun(_)) => "NOT RUN",
        (Wanted::Works, Outcome::Worked(_)) => "works, ok",
        (Wanted::Works, Outcome::Blocked(_)) => "blocked, **BAD**",
        (Wanted::Works, Outcome::Failed(_)) => "fails, **BAD**",
        (Wanted::Blocked, Outcome::Worked(_)) => "works, **BAD**",
        (Wanted::Blocked, Outcome::Blocked(_)) => "blocked, ok",
        (Wanted::Blocked, Outcome::Failed(_)) => "fails, **UNCLEAR**",
        (Wanted::ReportOnly, Outcome::Worked(_)) => "works",
        (Wanted::ReportOnly, Outcome::Blocked(_)) => "blocked",
        (Wanted::ReportOnly, Outcome::Failed(_)) => "fails",
    }
}

pub fn render(facts: &[String], cages: &[&str], rows: &[Row], closing: &[String]) -> String {
    let mut out = String::from("# What a cage protects on Windows\n\n");
    for fact in facts {
        let _ = writeln!(out, "- {fact}");
    }
    let _ = writeln!(out, "\n| Attempt | Wanted | {} |", cages.join(" | "));
    let _ = writeln!(out, "|---|---|{}", "---|".repeat(cages.len()));
    for row in rows {
        let wanted = match row.wanted {
            Wanted::Works => "works",
            Wanted::Blocked => "blocked",
            Wanted::ReportOnly => "report only",
        };
        let _ = write!(out, "| {} | {wanted} |", row.name);
        for (index, outcome) in row.outcomes.iter().enumerate() {
            let wanted = if index == 0 {
                Wanted::ReportOnly
            } else {
                row.wanted
            };
            let _ = write!(out, " {} |", cell(wanted, outcome));
        }
        out.push('\n');
    }
    out.push_str("\n## Details\n");
    for row in rows {
        let _ = writeln!(out, "\n**{}**\n", row.name);
        for (cage, outcome) in cages.iter().zip(&row.outcomes) {
            let _ = writeln!(out, "- {cage}: {}", text(outcome).replace('`', "'"));
        }
    }
    if !closing.is_empty() {
        out.push_str("\n## Afterwards\n\n");
        for line in closing {
            let _ = writeln!(out, "- {line}");
        }
    }
    out
}

/// The end of a program's output, on one line.
pub fn tail(output: &str) -> String {
    const LIMIT: usize = 400;
    let line = output.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = line.chars().count();
    if length <= LIMIT {
        return line;
    }
    let end: String = line.chars().skip(length - LIMIT).collect();
    format!("...{end}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worked() -> Outcome {
        Outcome::Worked(String::new())
    }

    fn blocked() -> Outcome {
        Outcome::Blocked("access denied".to_owned())
    }

    #[test]
    fn a_failed_control_turns_a_block_into_not_run() {
        for control in [
            blocked(),
            Outcome::Failed(String::new()),
            Outcome::NotRun(String::new()),
        ] {
            assert!(matches!(judge(&control, blocked()), Outcome::NotRun(_)));
        }
        assert_eq!(judge(&worked(), blocked()), blocked());
    }

    #[test]
    fn a_probe_that_did_not_run_is_shown_as_such() {
        let table = render(
            &[],
            &["none", "cage"],
            &[Row {
                name: "read a secret",
                wanted: Wanted::Blocked,
                outcomes: vec![worked(), Outcome::NotRun("no start".to_owned())],
            }],
            &[],
        );
        assert!(table.contains("| read a secret | blocked | works | NOT RUN |"));
    }

    #[test]
    fn only_a_refusal_counts_as_a_wanted_block() {
        assert_eq!(cell(Wanted::Blocked, &blocked()), "blocked, ok");
        assert_eq!(cell(Wanted::Blocked, &worked()), "works, **BAD**");
        assert_eq!(
            cell(Wanted::Blocked, &Outcome::Failed(String::new())),
            "fails, **UNCLEAR**"
        );
    }

    #[test]
    fn a_long_output_keeps_its_end() {
        let long = format!("{} end", "é".repeat(900));
        let short = tail(&long);
        assert!(short.starts_with("...") && short.ends_with(" end"));
        assert_eq!(tail("a\r\n b"), "a b");
    }
}
