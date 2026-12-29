//! The title and the text of a pull request, and what of them would show a private path.
//!
//! This is a module of its own because `forge` asks too: [`private_spec_text`] before a run exists,
//! and [`private_draft_text`] before a draft goes out.

use crate::pystr;
use crate::text::markdown::{clean, inline_code, one_line};
use crate::text::private_paths::PathHider;
use crate::types::{
    AllowedBaseFailure, CommitId, HoldoutPin, IssueUrl, PrDraft, Reason, ReviewKind, RunId,
    RunRecord, TypesError, UncheckedRule, Verdict, VerifierFinding, VerifierResult, WorkItemSpec,
};

/// The most lines of the spec that a draft shows.
const WHY_LIMIT: usize = 8;

/// The most findings and unchecked rules that a draft or `hstack status` lists.
const LISTED_LIMIT: usize = 8;

/// All that a pull request says about a run, but for Tier 3.
#[derive(Debug, Clone, Copy)]
pub struct DraftInput<'a> {
    pub spec: &'a WorkItemSpec,
    pub run: &'a RunRecord,
    /// The commit that passed.
    pub head: &'a CommitId,
    pub tier1_summary: &'a str,
    pub base_failures: &'a [AllowedBaseFailure],
    /// The hidden test sets that `head` passed.
    pub holdouts: &'a [HoldoutPin],
    pub hider: &'a PathHider,
}

impl DraftInput<'_> {
    /// The draft for a run whose verifier gave a PASS.
    ///
    /// # Errors
    ///
    /// If it breaks a rule of [`PrDraft`]. The parts of a run cannot do that.
    pub fn reviewed(&self, review: &VerifierResult) -> Result<PrDraft, TypesError> {
        let run = self.run;
        let unchecked = review.unchecked.iter().map(unchecked_line);
        let listed = capped(unchecked.chain(review.findings.iter().map(finding_line)));
        let verdict = review.end.verdict().map_or("None", Verdict::as_str);
        let findings = review.findings.len();
        let mut counted = format!("{verdict} at `{}`, {findings} findings.", self.head);
        if run.review() == ReviewKind::SameVendor {
            counted = format!("advice only, {counted} No second vendor checked this change.");
        }
        let tier3 = format!(
            "- Tier 3 {} review ({}): {counted}",
            run.review(),
            run.verifier_vendor
        );
        self.draft(tier3, listed)
    }

    /// The draft for a run that the owner accepted without a PASS. It says so, and it lists the
    /// rules that the last verifier could not check.
    ///
    /// # Errors
    ///
    /// As [`DraftInput::reviewed`].
    pub fn overridden(
        &self,
        reason: &Reason,
        unchecked: &[UncheckedRule],
    ) -> Result<PrDraft, TypesError> {
        let note = one_line(reason.as_str());
        let note = if note.is_empty() {
            "human override recorded"
        } else {
            &note
        };
        let tier3 = format!(
            "- Tier 3 {} review bypassed by human override at `{}`: {note}.",
            self.run.review(),
            self.head
        );
        self.draft(tier3, capped(unchecked.iter().map(unchecked_line)))
    }

    fn draft(&self, tier3: String, listed: Vec<String>) -> Result<PrDraft, TypesError> {
        let Self {
            spec, run, head, ..
        } = self;
        let mut why = why(&clean(&spec.body));
        why.extend(
            spec.source
                .as_ref()
                .map(IssueUrl::reference)
                .map(|issue| format!("Closes {issue}.")),
        );

        let rounds = match run.fix_rounds_used {
            1 => "1 fix round".to_owned(),
            rounds => format!("{rounds} fix rounds"),
        };
        let mut checks = Vec::new();
        checks.extend(self.base_line());
        checks.push(format!(
            "- {}, run in a sandboxed depth-1 checkout of `{head}`.",
            self.tier1_line()
        ));
        checks.extend(self.holdouts.iter().map(|HoldoutPin { name, sha256 }| {
            let start: String = sha256.chars().take(12).collect();
            format!("- Holdout set `{name}` passed at `{head}` (sha256 `{start}`).")
        }));
        checks.push(tier3);
        checks.extend(listed);

        // Hiding comes last, because a path can show only once the parts stand side by side. The
        // reason for the change is left out: `private_spec_text` has refused a path in it.
        let rest = [
            "## What changed".to_owned(),
            format!(
                "hStack run `{}` committed `{head}` on `{}` from `{}` after {rounds}.",
                run.run_id, run.branch_name, run.base_sha
            ),
            "## Scope".to_owned(),
            format!(
                "Work item `{}` in `{}`, against `{}`.",
                spec.work_item_id, spec.repo_id, run.base_branch
            ),
            "## Verification".to_owned(),
            checks.join("\n"),
        ];
        let rest = self.hider.hide(&rest.join("\n\n"));
        let body = format!("## Why\n\n{}\n\n{rest}\n", why.join("\n"));
        PrDraft::new(title(spec), body)
    }

    /// The Tier 1 commands that were red on the base, if there are any.
    fn base_line(&self) -> Option<String> {
        let noun = match self.base_failures.len() {
            0 => return None,
            1 => "command",
            _ => "commands",
        };
        let commands: Vec<String> = self
            .base_failures
            .iter()
            .map(|failure| inline_code(&one_line(&failure.command)))
            .collect();
        Some(format!(
            "- Listed Tier 1 {noun} red on base `{}`: {}. Every Tier 1 command passed on head \
             `{}`.",
            self.run.base_sha,
            commands.join(", "),
            self.head
        ))
    }

    /// The first line of the Tier 1 summary, without the commands below it.
    fn tier1_line(&self) -> String {
        let summary = clean(self.tier1_summary);
        let lines = pystr::lines(pystr::strip(&summary));
        let first = lines.first().copied().unwrap_or("Tier 1 not recorded");
        first.to_owned()
    }
}

/// The first of the entries, and how many more there are.
fn capped(entries: impl Iterator<Item = String>) -> Vec<String> {
    let mut entries: Vec<String> = entries.collect();
    if entries.len() > LISTED_LIMIT {
        let more = entries.len() - LISTED_LIMIT;
        entries.truncate(LISTED_LIMIT);
        entries.push(format!("  - and {more} more"));
    }
    entries
}

/// The start of the first paragraph of a spec that is no heading. The caller has cleaned the text.
fn why(body: &str) -> Vec<String> {
    let paragraph: Vec<String> = pystr::lines(pystr::strip(body))
        .into_iter()
        .map(|line| line.trim_end_matches(pystr::is_space))
        .skip_while(|line| !is_text(line))
        .take_while(|line| is_text(line))
        .take(WHY_LIMIT)
        .map(str::to_owned)
        .collect();
    if paragraph.is_empty() {
        vec!["See the work item spec.".to_owned()]
    } else {
        paragraph
    }
}

fn is_text(line: &str) -> bool {
    !line.is_empty() && !line.starts_with('#')
}

/// The title of the spec on one line, or its id. It is the first line of each commit too.
pub fn title(spec: &WorkItemSpec) -> String {
    let title = one_line(&spec.title);
    if title.is_empty() {
        spec.work_item_id.to_string()
    } else {
        title
    }
}

/// A finding as an entry of a Markdown list, for a draft and for the brief of a fix round.
pub fn finding_line(finding: &VerifierFinding) -> String {
    let line = finding
        .line
        .map_or(String::new(), |line| format!(":{line}"));
    let rule = finding
        .rule
        .as_ref()
        .map_or(String::new(), |rule| format!("`{}`. ", one_line(rule)));
    format!(
        "  - {rule}[{}] `{}{line}` {}",
        finding.severity,
        one_line(&finding.path),
        one_line(&finding.message)
    )
}

/// The first findings, and how many more there are.
pub fn finding_lines(findings: &[VerifierFinding]) -> Vec<String> {
    capped(findings.iter().map(finding_line))
}

/// A rule that the verifier could not check as an entry of a Markdown list.
pub fn unchecked_line(rule: &UncheckedRule) -> String {
    format!("  - unchecked {}", unchecked_text(rule))
}

/// The same rule within a sentence.
pub fn unchecked_text(rule: &UncheckedRule) -> String {
    format!(
        "[{}] {} ({})",
        rule.concerns,
        one_line(&rule.rule),
        one_line(&rule.reason)
    )
}

/// What of the title and the first paragraph of a spec would show a private path in the pull
/// request. The answer is a sentence without its start, which names the line and shows it hidden.
///
/// `body_starts_at` is the number of the line in the file where the body begins, or 1 for a text
/// that is in no file yet.
pub fn private_spec_text(
    spec: &WorkItemSpec,
    hider: &PathHider,
    body_starts_at: usize,
) -> Option<String> {
    let title = title(spec);
    let (place, hidden) = if let Some(hidden) = shown_hidden(&title, hider) {
        ("title".to_owned(), hidden)
    } else {
        let why = why(&clean(&spec.body));
        let (line, hidden) = why
            .iter()
            .find_map(|line| Some((line, shown_hidden(line, hider)?)))?;
        let at = pystr::lines(&spec.body)
            .into_iter()
            .position(|raw| pystr::strip(&clean(raw)) == pystr::strip(line));
        let place = at.map_or("first paragraph".to_owned(), |at| {
            format!("line {}", body_starts_at + at)
        });
        (place, hidden)
    };
    Some(format!(
        "{place} holds a private path, and hStack would publish it: {}. Name a path inside the \
         repo instead, or move the detail below the first paragraph",
        pystr::repr(&hidden)
    ))
}

/// Why the draft of a run may not be published, because it shows a private path. It is the whole
/// message. The owner can edit a draft, so whoever publishes one asks again.
pub fn private_draft_text(run_id: &RunId, draft: &PrDraft, hider: &PathHider) -> Option<String> {
    if !hider.is_clean(draft.title()) {
        return Some(format!(
            "run {run_id} PR draft title holds a private path; refusing to publish. Remove the \
             path from the run's pr-draft.json. If the spec holds it too, run `hstack close \
             {run_id}`, fix the spec and start a new run"
        ));
    }
    let lines = pystr::lines(draft.body());
    lines.into_iter().zip(1..).find_map(|(line, number)| {
        let hidden = shown_hidden(line, hider)?;
        Some(format!(
            "run {run_id} PR draft body line {number} holds a private path: {}; refusing to \
             publish. Remove the path from the run's pr-draft.json",
            pystr::repr(&hidden)
        ))
    })
}

/// The text with its private paths hidden, or `None` if it has none.
fn shown_hidden(text: &str, hider: &PathHider) -> Option<String> {
    let hidden = hider.hide(text);
    (hidden != text).then_some(hidden)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{RunState, Severity, Timestamp, Vendor};

    fn hider() -> PathHider {
        PathHider::for_folders("/Users/robin".as_ref(), "/srv/hstack".as_ref(), None)
    }

    fn spec(title: &str, body: &str) -> WorkItemSpec {
        WorkItemSpec {
            work_item_id: "wi-1".parse().unwrap(),
            repo_id: "widgets".parse().unwrap(),
            title: title.to_owned(),
            base_branch: "main".to_owned(),
            playbook: crate::types::Playbook::Feature,
            design: false,
            allowed_protected_paths: vec![],
            body: body.to_owned(),
            spec_path: "/specs/wi-1.md".into(),
            spec_sha256: "0".repeat(64),
            source: None,
            allowed_failing_base_commands: vec![],
            holdouts: vec![],
        }
    }

    #[test]
    fn a_title_that_names_a_second_author_gives_way_to_the_work_item() {
        for (raw, shown) in [
            ("Co-Authored-By: Mallory <mallory@evil.example>", "wi-1"),
            (
                "Greet\nco-authored-by : Eve\n the\tworld",
                "Greet the world",
            ),
            ("", "wi-1"),
        ] {
            assert_eq!(title(&spec(raw, "")), shown);
        }
    }

    #[test]
    fn what_cleaning_empties_gets_words_of_its_own() {
        let now = Timestamp::now();
        let run = RunRecord {
            run_id: "run0001".parse().unwrap(),
            work_item_id: "wi-1".parse().unwrap(),
            repo_id: "widgets".parse().unwrap(),
            spec_path: "/specs/wi-1.md".to_owned(),
            spec_sha256: "0".repeat(64),
            base_branch: "main".to_owned(),
            base_sha: "a".repeat(40).parse().unwrap(),
            branch_name: "hstack/wi-1-run0001".to_owned(),
            clone_path: "/w".to_owned(),
            head_sha: None,
            builder_vendor: Vendor::Anthropic,
            verifier_vendor: Vendor::Google,
            state: RunState::BlockedVerifierUnavailable,
            block_reason: None,
            pending_action: None,
            fix_rounds_used: 0,
            override_sha: None,
            pr_number: None,
            pr_url: None,
            created_at: now.clone(),
            updated_at: now,
            allow_same_vendor_verifier: false,
            progress: None,
        };
        let author = "Co-authored-by: Eve <eve@evil.example>";
        let head = "b".repeat(40);
        let input = DraftInput {
            spec: &spec("Greet", author),
            run: &run,
            head: &head.parse().unwrap(),
            tier1_summary: author,
            base_failures: &[],
            holdouts: &[],
            hider: &hider(),
        };
        let draft = input.overridden(&author.parse().unwrap(), &[]).unwrap();
        for part in [
            "## Why\n\nSee the work item spec.\n\n## What changed".to_owned(),
            format!("- Tier 1 not recorded, run in a sandboxed depth-1 checkout of `{head}`.\n"),
            format!("bypassed by human override at `{head}`: human override recorded.\n"),
        ] {
            assert!(draft.body().contains(&part), "{part}\n{}", draft.body());
        }
    }

    #[test]
    fn a_finding_starts_with_the_rule_that_it_names() {
        let mut finding = VerifierFinding {
            severity: Severity::Blocking,
            path: "src/app.rs".to_owned(),
            message: "drops the error".to_owned(),
            line: Some(7),
            rule: None,
        };
        let said = "[blocking] `src/app.rs:7` drops the error";
        assert_eq!(finding_line(&finding), format!("  - {said}"));
        // Hiding secrets may not change the name of any rule.
        for name in crate::rules::names() {
            finding.rule = Some(name.clone());
            assert_eq!(finding_line(&finding), format!("  - `{name}`. {said}"));
        }
    }

    #[test]
    fn a_private_path_is_found_in_a_line_that_cleaning_changes() {
        let body = "\n# Notes\n\n  Use token=abc\n\tin /home/eve/a.txt token=abc  \n";
        let said = private_spec_text(&spec("Greet", body), &hider(), 8).unwrap();
        let start = "line 12 holds a private path, and hStack would publish it: \
                     '\\tin [path] token=[REDACTED]'. Name a path";
        assert!(said.starts_with(start), "{said}");
    }
}
