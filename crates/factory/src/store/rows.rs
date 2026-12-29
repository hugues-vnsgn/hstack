//! Records out of rows of the ledger and out of the JSON files before it, and what each must obey.
//!
//! A row becomes a JSON object first, so one reader checks both.

use std::str::FromStr;

use rusqlite::types::Value as SqlValue;
use serde_json::Value;

use crate::pystr;
use crate::store::{StoreError, file};
use crate::text::json;
use crate::types::{
    AttemptLiveness, AttemptOutcome, AttemptRecord, AttemptRole, AttemptStatus, Detail, EndStatus,
    EventRecord, Progress, ReviewKind, RulesStamp, RunId, RunRecord, TypesError,
};

pub(super) const RUN_COLUMNS: [&str; 25] = [
    "run_id",
    "work_item_id",
    "repo_id",
    "spec_path",
    "spec_sha256",
    "base_branch",
    "base_sha",
    "branch_name",
    "clone_path",
    "head_sha",
    "builder_vendor",
    "verifier_vendor",
    "state",
    "block_reason",
    "pending_action",
    "fix_rounds_used",
    "override_sha",
    "pr_number",
    "pr_url",
    "created_at",
    "updated_at",
    "allow_same_vendor_verifier",
    "playbook",
    "step",
    "step_sha",
];

/// Those of a run in a JSON file from before the ledger. The others came with 0.12.0.
pub(super) const RUN_COLUMNS_IN_JSON: &[&str] = RUN_COLUMNS.split_at(22).0;

/// Without the signs of life, which only [`parse_liveness`] reads.
pub(super) const ATTEMPT_COLUMNS: [&str; 18] = [
    "attempt_id",
    "run_id",
    "role",
    "driver",
    "vendor",
    "model",
    "effort",
    "head_sha",
    "status",
    "verdict",
    "cost_usd",
    "duration_s",
    "artifact_dir",
    "started_at",
    "finished_at",
    "step",
    "hstack_version",
    "rules_sha256",
];

/// Those of an attempt in a JSON file from before the ledger.
pub(super) const ATTEMPT_COLUMNS_IN_JSON: &[&str] = ATTEMPT_COLUMNS.split_at(15).0;

pub(super) const LIVENESS_COLUMNS: [&str; 4] =
    ["attempt_id", "pid", "heartbeat_at", "last_activity"];

pub(super) const EVENT_COLUMNS: [&str; 8] = [
    "event_id",
    "run_id",
    "kind",
    "head_sha",
    "from_state",
    "to_state",
    "detail_json",
    "created_at",
];

const EVENT_FIELDS: [&str; 8] = [
    "event_id",
    "run_id",
    "kind",
    "head_sha",
    "from_state",
    "to_state",
    "detail",
    "created_at",
];

/// A row as a JSON object with a key for each column.
pub(super) fn object(row: &rusqlite::Row<'_>) -> rusqlite::Result<Detail> {
    let mut object = Detail::new();
    for (at, name) in row.as_ref().column_names().enumerate() {
        let value = match row.get(at)? {
            SqlValue::Null => Value::Null,
            SqlValue::Integer(number) => number.into(),
            // JSON has no infinity. As a text it is refused where a number must be.
            SqlValue::Real(number) if !number.is_finite() => number.to_string().into(),
            SqlValue::Real(number) => number.into(),
            SqlValue::Text(text) => text.into(),
            SqlValue::Blob(bytes) => bytes.into(),
        };
        object.insert(name.to_owned(), value);
    }
    Ok(object)
}

/// The fields of one record. Each call takes a field out, by its name.
struct Fields<'a> {
    left: Detail,
    /// Where the record stands, for messages.
    place: &'a str,
}

impl<'a> Fields<'a> {
    fn new(raw: Value, names: &[&str], place: &'a str) -> Result<Self, StoreError> {
        let left = object_in(raw, place)?;
        let listed = |mut names: Vec<&str>| {
            names.sort_unstable();
            let shown: Vec<String> = names.into_iter().map(pystr::repr).collect();
            format!("[{}]", shown.join(", "))
        };
        let missing: Vec<&str> = names
            .iter()
            .copied()
            .filter(|name| !left.contains_key(*name))
            .collect();
        let unknown: Vec<&str> = left
            .keys()
            .map(String::as_str)
            .filter(|name| !names.contains(name))
            .collect();
        if missing.is_empty() && unknown.is_empty() {
            return Ok(Self { left, place });
        }
        Err(StoreError::Refused(format!(
            "{place}: missing keys {}, unknown keys {}",
            listed(missing),
            listed(unknown)
        )))
    }

    fn take(&mut self, name: &str) -> Value {
        self.left.remove(name).unwrap_or_default()
    }

    fn wrong(&self, name: &str, kind: &str, value: &Value) -> StoreError {
        let shown = match value {
            Value::String(text) => pystr::repr(text),
            other => json::python_text(other),
        };
        refused(self.place, name, &format!("must be {kind}, got {shown}"))
    }

    fn optional<T>(
        &mut self,
        name: &str,
        read: fn(&mut Self, &str) -> Result<T, StoreError>,
    ) -> Result<Option<T>, StoreError> {
        if self.left.get(name).is_none_or(Value::is_null) {
            return Ok(None);
        }
        read(self, name).map(Some)
    }

    fn text(&mut self, name: &str) -> Result<String, StoreError> {
        match self.take(name) {
            Value::String(text) => Ok(text),
            other => Err(self.wrong(name, "str", &other)),
        }
    }

    fn parsed<T: FromStr<Err = TypesError>>(&mut self, name: &str) -> Result<T, StoreError> {
        let text = self.text(name)?;
        text.parse().map_err(|source| StoreError::Value {
            place: format!("{}.{name}", self.place),
            source,
        })
    }

    fn count(&mut self, name: &str) -> Result<u64, StoreError> {
        let value = self.take(name);
        value.as_u64().ok_or_else(|| {
            if value.is_i64() {
                refused(self.place, name, "must be >= 0")
            } else {
                self.wrong(name, "int", &value)
            }
        })
    }

    fn number(&mut self, name: &str) -> Result<f64, StoreError> {
        let value = self.take(name);
        value
            .as_f64()
            .ok_or_else(|| self.wrong(name, "float", &value))
    }

    fn flag(&mut self, name: &str) -> Result<bool, StoreError> {
        match self.take(name) {
            Value::Bool(flag) => Ok(flag),
            value => match value.as_u64() {
                Some(number @ 0..=1) => Ok(number == 1),
                _ => Err(self.wrong(name, "bool", &value)),
            },
        }
    }
}

fn refused(place: &str, name: &str, rule: &str) -> StoreError {
    StoreError::Refused(format!("{place}.{name} {rule}"))
}

pub(super) fn object_in(raw: Value, place: &str) -> Result<Detail, StoreError> {
    match raw {
        Value::Object(map) => Ok(map),
        _ => Err(StoreError::Refused(format!(
            "{place} must be a JSON object"
        ))),
    }
}

/// Refuses a text without words and one with a NUL byte.
fn check_filled(place: &str, name: &str, text: &str) -> Result<(), StoreError> {
    check_no_nul(place, name, Some(text))?;
    if pystr::strip(text).is_empty() {
        return Err(refused(place, name, "must not be empty"));
    }
    Ok(())
}

fn check_no_nul(place: &str, name: &str, text: Option<&str>) -> Result<(), StoreError> {
    if text.is_some_and(|text| text.contains('\0')) {
        return Err(refused(place, name, "must not contain a NUL byte"));
    }
    Ok(())
}

/// Reads a run that must have exactly these of the [`RUN_COLUMNS`].
pub(super) fn parse_run(
    raw: Value,
    columns: &[&str],
    place: &str,
) -> Result<RunRecord, StoreError> {
    let mut fields = Fields::new(raw, columns, place)?;
    let run = RunRecord {
        run_id: fields.parsed("run_id")?,
        work_item_id: fields.parsed("work_item_id")?,
        repo_id: fields.parsed("repo_id")?,
        spec_path: fields.text("spec_path")?,
        spec_sha256: fields.text("spec_sha256")?,
        base_branch: fields.text("base_branch")?,
        base_sha: fields.parsed("base_sha")?,
        branch_name: fields.text("branch_name")?,
        clone_path: fields.text("clone_path")?,
        head_sha: fields.optional("head_sha", Fields::parsed)?,
        builder_vendor: fields.parsed("builder_vendor")?,
        verifier_vendor: fields.parsed("verifier_vendor")?,
        state: fields.parsed("state")?,
        block_reason: fields.optional("block_reason", Fields::text)?,
        pending_action: fields.optional("pending_action", Fields::parsed)?,
        fix_rounds_used: fields.count("fix_rounds_used")?,
        override_sha: fields.optional("override_sha", Fields::parsed)?,
        pr_number: fields.optional("pr_number", Fields::count)?,
        pr_url: fields.optional("pr_url", Fields::text)?,
        created_at: fields.parsed("created_at")?,
        updated_at: fields.parsed("updated_at")?,
        allow_same_vendor_verifier: fields.flag("allow_same_vendor_verifier")?,
        progress: parse_progress(&mut fields)?,
    };
    check_run(&run, place)?;
    Ok(run)
}

fn parse_progress(fields: &mut Fields<'_>) -> Result<Option<Progress>, StoreError> {
    let playbook = fields.optional("playbook", Fields::parsed)?;
    let step = fields.optional("step", Fields::parsed)?;
    let step_sha = fields.optional("step_sha", Fields::parsed)?;
    let progress = match (playbook, step, step_sha) {
        (None, None, None) => return Ok(None),
        (Some(playbook), Some(step), step_sha) => Progress::new(playbook, step, step_sha),
        _ => None,
    };
    let place = fields.place;
    progress.map(Some).ok_or_else(|| {
        StoreError::Refused(format!(
            "{place}: playbook, step and step_sha do not go together"
        ))
    })
}

/// The rules of a run that its type leaves open.
pub(super) fn check_run(run: &RunRecord, place: &str) -> Result<(), StoreError> {
    for (name, text) in [
        ("spec_path", &run.spec_path),
        ("spec_sha256", &run.spec_sha256),
        ("base_branch", &run.base_branch),
        ("branch_name", &run.branch_name),
        ("clone_path", &run.clone_path),
    ] {
        check_filled(place, name, text)?;
    }
    check_no_nul(place, "block_reason", run.block_reason.as_deref())?;
    check_no_nul(place, "pr_url", run.pr_url.as_deref())?;
    if run.pr_number == Some(0) {
        return Err(refused(place, "pr_number", "must be >= 1, got 0"));
    }
    if run.review() == ReviewKind::SameVendor && !run.allow_same_vendor_verifier {
        return Err(StoreError::Refused(format!(
            "{place}: builder and verifier share vendor '{}' without allow_same_vendor_verifier",
            run.builder_vendor
        )));
    }
    Ok(())
}

/// Reads an attempt that must have exactly these of the [`ATTEMPT_COLUMNS`].
pub(super) fn parse_attempt(
    raw: Value,
    columns: &[&str],
    run: &RunRecord,
    place: &str,
) -> Result<AttemptRecord, StoreError> {
    let mut fields = Fields::new(raw, columns, place)?;
    let status: AttemptStatus = fields.parsed("status")?;
    let verdict = fields.optional("verdict", Fields::parsed)?;
    let cost_usd = fields.optional("cost_usd", Fields::number)?;
    let duration_s = fields.optional("duration_s", Fields::number)?;
    let finished_at = fields.optional("finished_at", Fields::parsed)?;
    let wrong = |rule| Err(StoreError::Refused(format!("{place}: {rule}")));
    let outcome = match (status.as_str().parse::<EndStatus>().ok(), finished_at) {
        (None, None) => {
            if verdict.is_some() || cost_usd.is_some() || duration_s.is_some() {
                return wrong("a running attempt has no verdict, cost_usd or duration_s");
            }
            None
        }
        (Some(status), Some(finished_at)) => Some(AttemptOutcome {
            status,
            verdict,
            cost_usd,
            duration_s,
            finished_at,
        }),
        _ => return wrong("an attempt is running exactly when it has no finished_at"),
    };
    let hstack_version = fields.optional("hstack_version", Fields::text)?;
    let rules = match (
        hstack_version,
        fields.optional("rules_sha256", Fields::text)?,
    ) {
        (None, None) => None,
        (Some(hstack_version), Some(rules_sha256)) => Some(RulesStamp {
            hstack_version,
            rules_sha256,
        }),
        _ => return wrong("an attempt has either both hstack_version and rules_sha256 or neither"),
    };
    let attempt = AttemptRecord {
        attempt_id: fields.count("attempt_id")?,
        run_id: fields.parsed("run_id")?,
        role: fields.parsed("role")?,
        driver: fields.parsed("driver")?,
        vendor: fields.parsed("vendor")?,
        model: fields.text("model")?,
        effort: fields.parsed("effort")?,
        head_sha: fields.optional("head_sha", Fields::parsed)?,
        artifact_dir: fields.text("artifact_dir")?,
        started_at: fields.parsed("started_at")?,
        outcome,
        step: fields.optional("step", Fields::parsed)?,
        rules,
    };
    check_attempt(&attempt, run, place)?;
    Ok(attempt)
}

/// The rules of an attempt that its type leaves open.
pub(super) fn check_attempt(
    attempt: &AttemptRecord,
    run: &RunRecord,
    place: &str,
) -> Result<(), StoreError> {
    check_filled(place, "model", &attempt.model)?;
    check_filled(place, "artifact_dir", &attempt.artifact_dir)?;
    let wrong = |rule: String| Err(StoreError::Refused(format!("{place}: {rule}")));
    let (role, driver, vendor) = (attempt.role, attempt.driver, attempt.vendor);
    if !driver.supports(vendor) {
        return wrong(format!("driver {driver} cannot run vendor {vendor}"));
    }
    let named = match role {
        AttemptRole::Builder => run.builder_vendor,
        AttemptRole::Verifier => run.verifier_vendor,
    };
    if vendor != named {
        return wrong(format!("{role} vendor {vendor} is not the run's {named}"));
    }
    if let Some(rules) = &attempt.rules {
        check_filled(place, "hstack_version", &rules.hstack_version)?;
        let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        if rules.rules_sha256.len() != 64 || !rules.rules_sha256.bytes().all(is_digit) {
            let rule = "must be 64 lowercase hex digits";
            return Err(refused(place, "rules_sha256", rule));
        }
    }
    let has_step = role == AttemptRole::Builder && attempt.rules.is_some();
    if attempt.step.is_some() != has_step {
        return wrong("only a builder has a step, and since 0.12.0 each one has".to_owned());
    }
    let Some(outcome) = &attempt.outcome else {
        return Ok(());
    };
    let can_judge = role == AttemptRole::Verifier
        && outcome.status == EndStatus::Done
        && attempt.head_sha.is_some();
    if outcome.verdict.is_some() && !can_judge {
        return wrong("only a done verifier attempt on a head_sha has a verdict".to_owned());
    }
    for (name, number) in [
        ("cost_usd", outcome.cost_usd),
        ("duration_s", outcome.duration_s),
    ] {
        if let Some(number) = number
            && !(number.is_finite() && number >= 0.0)
        {
            let rule = format!("must be a finite number >= 0, got {number}");
            return Err(refused(place, name, &rule));
        }
    }
    Ok(())
}

pub(super) fn parse_liveness(
    raw: Value,
    place: &str,
) -> Result<(u64, AttemptLiveness), StoreError> {
    let mut fields = Fields::new(raw, &LIVENESS_COLUMNS, place)?;
    let pid = fields.optional("pid", Fields::count)?;
    let pid = pid.map(u32::try_from).transpose();
    let seen = AttemptLiveness {
        pid: pid.map_err(|_| refused(place, "pid", "is too large for a process"))?,
        heartbeat_at: fields.optional("heartbeat_at", Fields::parsed)?,
        last_activity: fields.optional("last_activity", Fields::text)?,
    };
    Ok((fields.count("attempt_id")?, seen))
}

/// Reads an event of a JSON file, which has its detail as an object.
pub(super) fn parse_event(raw: Value, place: &str) -> Result<EventRecord, StoreError> {
    let mut fields = Fields::new(raw, &EVENT_FIELDS, place)?;
    Ok(EventRecord {
        event_id: fields.count("event_id")?,
        run_id: fields.parsed("run_id")?,
        kind: fields.parsed("kind")?,
        head_sha: fields.optional("head_sha", Fields::parsed)?,
        from_state: fields.optional("from_state", Fields::parsed)?,
        to_state: fields.optional("to_state", Fields::parsed)?,
        detail: object_in(fields.take("detail"), &format!("{place}.detail"))?,
        created_at: fields.parsed("created_at")?,
    })
}

/// Reads an event of the ledger, which has its detail as a JSON text.
pub(super) fn parse_event_row(mut row: Detail, place: &str) -> Result<EventRecord, StoreError> {
    if let Some(Value::String(text)) = row.remove("detail_json") {
        row.insert(
            "detail".to_owned(),
            file::parse_json(text.as_bytes(), place)?,
        );
    }
    parse_event(row.into(), place)
}

/// Refuses an event that is not the one that must stand here.
pub(super) fn check_event(
    event: &EventRecord,
    number: u64,
    run_id: &RunId,
    place: &str,
) -> Result<(), StoreError> {
    if event.event_id != number {
        let found = event.event_id;
        return Err(StoreError::Refused(format!(
            "{place}: event_id must be {number}, got {found}"
        )));
    }
    if event.run_id != *run_id {
        return Err(StoreError::Refused(format!(
            "{place}: belongs to run '{}', not '{run_id}'",
            event.run_id
        )));
    }
    Ok(())
}
