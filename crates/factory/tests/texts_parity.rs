//! Asks for the briefs and the texts of a pull request in each case that hStack 0.3.1 has
//! answered. See `tests/parity`.

use std::path::Path;
use std::str::FromStr;

use hstack_factory::draft::{DraftInput, private_draft_text, private_spec_text};
use hstack_factory::engine::briefs::{BuilderBrief, Task, VerifierBrief, review_feedback};
use hstack_factory::git::DiffEntry;
use hstack_factory::text::private_paths::PathHider;
use hstack_factory::types::{
    AllowedBaseFailure, Argv, CommitId, HoldoutPin, HstackHome, PrDraft, Reason, RepoPath,
    RunRecord, Severity, Timestamp, TypesError, UncheckedRule, Verdict, VerifierEnd,
    VerifierFinding, VerifierResult, WorkItemSpec,
};
use serde_json::{Value, json};

mod support;
use support::{arg, arg_str, optional_str};

fn parsed<T: FromStr<Err = TypesError>>(from: &Value, key: &str) -> T {
    let read = arg_str(from, key).parse();
    read.unwrap_or_else(|error| panic!("{key}: {error}"))
}

fn maybe<T: FromStr<Err = TypesError>>(from: &Value, key: &str) -> Option<T> {
    optional_str(from, key).map(|_| parsed(from, key))
}

/// Each item of a list that may be missing.
fn each<T>(from: &Value, key: &str, read: impl Fn(&Value) -> T) -> Vec<T> {
    let items = from.get(key).map(|items| items.as_array().expect("a list"));
    items.into_iter().flatten().map(read).collect()
}

fn owned(value: &Value) -> String {
    value.as_str().expect("a text").to_owned()
}

fn spec(with: &Value) -> WorkItemSpec {
    let spec = arg(with, "spec");
    WorkItemSpec {
        work_item_id: parsed(spec, "work_item_id"),
        repo_id: parsed(spec, "repo_id"),
        title: arg_str(spec, "title").to_owned(),
        base_branch: arg_str(spec, "base_branch").to_owned(),
        playbook: hstack_factory::types::Playbook::Feature,
        design: false,
        allowed_protected_paths: each(spec, "allowed_protected_paths", owned),
        body: arg_str(spec, "body").to_owned(),
        spec_path: arg_str(spec, "spec_path").into(),
        spec_sha256: arg_str(spec, "spec_sha256").to_owned(),
        source: maybe(spec, "source"),
        allowed_failing_base_commands: each(spec, "allowed_failing_base_commands", |command| {
            let words = command.as_array().expect("a command is a list");
            Argv::try_from(words.iter().map(owned).collect::<Vec<_>>()).expect("a command")
        }),
        holdouts: each(spec, "holdouts", |name| {
            owned(name).parse().expect("a slug")
        }),
    }
}

fn run(with: &Value) -> RunRecord {
    let run = arg(with, "run");
    RunRecord {
        run_id: parsed(run, "run_id"),
        work_item_id: parsed(run, "work_item_id"),
        repo_id: parsed(run, "repo_id"),
        spec_path: arg_str(run, "spec_path").to_owned(),
        spec_sha256: arg_str(run, "spec_sha256").to_owned(),
        base_branch: arg_str(run, "base_branch").to_owned(),
        base_sha: parsed(run, "base_sha"),
        branch_name: arg_str(run, "branch_name").to_owned(),
        clone_path: arg_str(run, "clone_path").to_owned(),
        head_sha: maybe(run, "head_sha"),
        builder_vendor: parsed(run, "builder_vendor"),
        verifier_vendor: parsed(run, "verifier_vendor"),
        state: parsed(run, "state"),
        block_reason: optional_str(run, "block_reason").map(str::to_owned),
        pending_action: maybe(run, "pending_action"),
        fix_rounds_used: arg(run, "fix_rounds_used").as_u64().expect("a count"),
        override_sha: maybe(run, "override_sha"),
        pr_number: arg(run, "pr_number").as_u64(),
        pr_url: optional_str(run, "pr_url").map(str::to_owned),
        // No text shows a time, and some cases hold one that is none.
        created_at: Timestamp::now(),
        updated_at: Timestamp::now(),
        allow_same_vendor_verifier: arg(run, "allow_same_vendor_verifier") == true,
        progress: None,
    }
}

/// Two cases have the severity `nit`, which no verifier can give and Rust cannot hold.
const NOT_A_SEVERITY: &str = "nit";

fn findings(with: &Value) -> Vec<VerifierFinding> {
    each(with, "findings", |finding| VerifierFinding {
        severity: match arg_str(finding, "severity") {
            NOT_A_SEVERITY => Severity::NonBlocking,
            _ => parsed(finding, "severity"),
        },
        path: arg_str(finding, "path").to_owned(),
        message: arg_str(finding, "message").to_owned(),
        line: arg(finding, "line").as_i64(),
        rule: None,
    })
}

fn unchecked(with: &Value) -> Vec<UncheckedRule> {
    each(with, "unchecked", |rule| UncheckedRule {
        rule: arg_str(rule, "rule").to_owned(),
        reason: arg_str(rule, "reason").to_owned(),
        concerns: parsed(rule, "concerns"),
    })
}

fn base_failures(with: &Value) -> Vec<AllowedBaseFailure> {
    each(with, "base_failures", |failure| AllowedBaseFailure {
        command: arg_str(failure, "command").to_owned(),
        output_tail: arg_str(failure, "output_tail").to_owned(),
    })
}

fn hider(with: &Value) -> PathHider {
    PathHider::new(&HstackHome::new(arg_str(with, "hstack_home").into()))
}

fn draft(with: &Value, is_reviewed: bool) -> Result<Value, String> {
    let (spec, run, base_failures) = (spec(with), run(with), base_failures(with));
    let holdouts = arg(with, "holdouts").as_object().expect("a table");
    let holdouts: Vec<HoldoutPin> = holdouts
        .iter()
        .map(|(name, sha256)| HoldoutPin {
            name: name.parse().expect("a slug"),
            sha256: owned(sha256),
        })
        .collect();
    let input = DraftInput {
        spec: &spec,
        run: &run,
        head: run
            .head_sha
            .as_ref()
            .expect("a run with a draft has a head"),
        tier1_summary: arg_str(with, "tier1_summary"),
        base_failures: &base_failures,
        holdouts: &holdouts,
        hider: &hider(with),
    };
    let unchecked = unchecked(with);
    let draft = if is_reviewed {
        input.reviewed(&VerifierResult {
            end: VerifierEnd::Judged(parsed::<Verdict>(with, "verdict")),
            findings: findings(with),
            reason: "ok".to_owned(),
            duration_s: 1.0,
            denials: vec![],
            session_id: None,
            artifact_dir: "/attempt".into(),
            cost_usd: None,
            unchecked,
        })
    } else {
        let reason: Reason = arg_str(with, "reason")
            .parse()
            .map_err(|error: TypesError| error.to_string())?;
        input.overridden(&reason, &unchecked)
    };
    let draft = draft.map_err(|error| error.to_string())?;
    let mut body = draft.body().to_owned();
    if with.to_string().contains(r#""severity":"nit""#) {
        body = body.replace("[non-blocking]", "[nit]");
    }
    Ok(json!({ "title": draft.title(), "body": body }))
}

fn answer(call: &str, with: &Value) -> Result<Value, String> {
    let with = &one_mark_for_a_surrogate(with);
    // As `Path` of Python and the config reader do, which drop a `.` and a doubled slash.
    let read_only_dirs = each(with, "read_only_dirs", |folder| {
        Path::new(&owned(folder)).components().collect()
    });
    let shown = match call {
        "builder_brief" => BuilderBrief {
            spec: &spec(with),
            task: Task::BuildFeature { design: None },
            feedback: optional_str(with, "feedback"),
            base_failures: &base_failures(with),
            refused_tools: &each(with, "refused_tools", owned),
            read_only_dirs: &read_only_dirs,
            unfinished: &each(with, "unfinished", |edit| DiffEntry {
                status: owned(&edit[0]),
                path: RepoPath::new(owned(&edit[1])),
                new_path: None,
            }),
            rules: None,
        }
        .text()
        // 0.3.1 knew no steps. The section stands behind the spec, whose text can be anything.
        .replacen(
            &format!("{}\n\n", Task::BuildFeature { design: None }.text()),
            "",
            1,
        ),
        "verifier_brief" => VerifierBrief {
            spec: &spec(with),
            diff: arg_str(with, "diff"),
            tier1_summary: arg_str(with, "tier1_summary"),
            head: &parsed(with, "head_sha"),
            base_failures: &base_failures(with),
            review: parsed(with, "review"),
            reads_checkout: arg(with, "reads_checkout") == true,
            read_only_dirs: &read_only_dirs,
            rules: None,
            first_step: None,
        }
        .text(),
        "review_feedback" => review_feedback(
            run(with).review(),
            &parsed::<CommitId>(with, "head"),
            &findings(with),
            &unchecked(with),
            arg_str(with, "reason"),
        ),
        "pr_draft" => return draft(with, true),
        "override_pr_draft" => return draft(with, false),
        "check_draft" => {
            let run_id = run(with).run_id;
            let [title, body] = ["title", "body"].map(|part| arg_str(with, part).to_owned());
            let draft = PrDraft::new(title, body).map_err(|problem| {
                format!("run {run_id} PR draft {problem}; refusing to publish")
            })?;
            match private_draft_text(&run_id, &draft, &hider(with)) {
                Some(refusal) => return Err(refusal),
                None => "may be published".to_owned(),
            }
        }
        "private_spec_text" => {
            let spec = WorkItemSpec {
                work_item_id: parsed(with, "work_item_id"),
                repo_id: "demo-repo".parse().expect("a slug"),
                title: arg_str(with, "title").to_owned(),
                base_branch: "main".to_owned(),
                playbook: hstack_factory::types::Playbook::Feature,
                design: false,
                allowed_protected_paths: vec![],
                body: arg_str(with, "body").to_owned(),
                spec_path: "/specs/x.md".into(),
                spec_sha256: "0".repeat(64),
                source: None,
                allowed_failing_base_commands: vec![],
                holdouts: vec![],
            };
            let starts_at = arg(with, "body_starts_at").as_u64().expect("a line");
            let starts_at = usize::try_from(starts_at).expect("a small number");
            return Ok(json!(private_spec_text(&spec, &hider(with), starts_at)));
        }
        _ => panic!("unknown call {call}"),
    };
    Ok(Value::String(shown))
}

/// The reader gives three U+FFFD for a lone surrogate, one for each byte. Python has one character
/// there.
fn one_mark_for_a_surrogate(with: &Value) -> Value {
    let marked = with
        .to_string()
        .replace("\u{fffd}\u{fffd}\u{fffd}", "\u{fffd}");
    serde_json::from_str(&marked).expect("the arguments stay JSON")
}

fn compare(area: &str, overrides: &[(&str, Value)]) {
    let (report, _lock) = support::run_area_with(area, &[], overrides, &answer, &|_, _| None);
    eprintln!("{}", report.summary(area));
    report.assert_clean(area);
}

#[test]
fn briefs() {
    compare("briefs", &[]);
}

/// Three cases call Python with a reason that `hstack override` refuses. Here no draft can have one.
#[test]
fn pr_text() {
    let refused = |problem: &str| json!({ "error": format!("reason {problem}") });
    let two_lines = refused("must be one line with no NUL byte");
    compare(
        "pr_text",
        &[
            ("edge-override-reason-2", two_lines.clone()),
            ("edge-override-reason-6", refused("must not be empty")),
            ("edge-override-reason-8", two_lines),
        ],
    );
}

#[test]
fn private_spec_text_names_the_line() {
    compare("private_spec_text", &[]);
}
