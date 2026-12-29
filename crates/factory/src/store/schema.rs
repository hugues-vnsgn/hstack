//! The text of each schema that a ledger can have.
//!
//! Every hStack compares this text letter by letter before it touches a ledger, so a change to one
//! letter shuts it out. It stands here and not in SQL files, because Git may give
//! those other line ends.

/// The schema that this program writes. It upgrades 1 to 4.
pub const SCHEMA_VERSION: i64 = 5;

/// `runs`, with the rule for the two vendors and the columns that came later.
macro_rules! runs {
    ($vendor_rule:literal, $more:literal) => {
        concat!(
            "CREATE TABLE runs (
    run_id TEXT NOT NULL PRIMARY KEY CHECK (
        length(run_id) <= 64
        AND run_id GLOB '[A-Za-z0-9]*'
        AND run_id NOT GLOB '*[^A-Za-z0-9_-]*'
        AND instr(run_id, char(0)) = 0
    ),
    work_item_id TEXT NOT NULL CHECK ((trim(work_item_id, char(9, 10, 11, 12, 13, 32)) != '' AND instr(work_item_id, char(0)) = 0)),
    repo_id TEXT NOT NULL CHECK ((trim(repo_id, char(9, 10, 11, 12, 13, 32)) != '' AND instr(repo_id, char(0)) = 0)),
    spec_path TEXT NOT NULL CHECK ((trim(spec_path, char(9, 10, 11, 12, 13, 32)) != '' AND instr(spec_path, char(0)) = 0)),
    spec_sha256 TEXT NOT NULL CHECK ((trim(spec_sha256, char(9, 10, 11, 12, 13, 32)) != '' AND instr(spec_sha256, char(0)) = 0)),
    base_branch TEXT NOT NULL CHECK ((trim(base_branch, char(9, 10, 11, 12, 13, 32)) != '' AND instr(base_branch, char(0)) = 0)),
    base_sha TEXT NOT NULL CHECK ((trim(base_sha, char(9, 10, 11, 12, 13, 32)) != '' AND instr(base_sha, char(0)) = 0)),
    branch_name TEXT NOT NULL CHECK ((trim(branch_name, char(9, 10, 11, 12, 13, 32)) != '' AND instr(branch_name, char(0)) = 0)),
    clone_path TEXT NOT NULL CHECK ((trim(clone_path, char(9, 10, 11, 12, 13, 32)) != '' AND instr(clone_path, char(0)) = 0)),
    head_sha TEXT CHECK (head_sha IS NULL OR (trim(head_sha, char(9, 10, 11, 12, 13, 32)) != '' AND instr(head_sha, char(0)) = 0)),
    builder_vendor TEXT NOT NULL CHECK (builder_vendor IN ('anthropic', 'google')),
    verifier_vendor TEXT NOT NULL CHECK (
        verifier_vendor IN ('anthropic', 'google') AND ",
        $vendor_rule,
        "
    ),
    state TEXT NOT NULL CHECK (state IN ('INTAKE', 'BASELINE_CHECKING', 'EXECUTING', 'DIFF_GATE', 'TIER1_CHECKING', 'TIER3_REVIEWING', 'VERIFIED', 'PR_OPENED', 'MERGED', 'BLOCKED_BASELINE', 'BLOCKED_BUILDER_QUOTA', 'BLOCKED_DIFF_GATE', 'BLOCKED_CIRCUIT_BREAKER', 'BLOCKED_VERIFIER_UNAVAILABLE', 'BLOCKED_PR_DRIFTED', 'FAILED_WORKER', 'ABORTED')),
    block_reason TEXT CHECK (block_reason IS NULL OR instr(block_reason, char(0)) = 0),
    pending_action TEXT CHECK (pending_action IN ('push', 'pr_create', 'pr_merge')),
    fix_rounds_used INTEGER NOT NULL DEFAULT 0 CHECK (fix_rounds_used >= 0),
    override_sha TEXT CHECK (override_sha IS NULL OR (trim(override_sha, char(9, 10, 11, 12, 13, 32)) != '' AND instr(override_sha, char(0)) = 0)),
    pr_number INTEGER CHECK (pr_number IS NULL OR pr_number >= 1),
    pr_url TEXT CHECK (pr_url IS NULL OR instr(pr_url, char(0)) = 0),
    created_at TEXT NOT NULL CHECK ((trim(created_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(created_at, char(0)) = 0)),
    updated_at TEXT NOT NULL CHECK ((trim(updated_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(updated_at, char(0)) = 0))",
        $more,
        "
) STRICT"
        )
    };
}

/// `attempts`, with the rule for tools and vendors and the columns that came later.
macro_rules! attempts {
    ($driver_rule:literal, $more:literal) => {
        concat!(
            "CREATE TABLE attempts (
    attempt_id INTEGER NOT NULL CHECK (attempt_id >= 1),
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    role TEXT NOT NULL CHECK (role IN ('builder', 'verifier')),
    driver TEXT NOT NULL CHECK (driver IN ('claude', 'agy')),
    vendor TEXT NOT NULL CHECK (vendor IN ('anthropic', 'google')),
    model TEXT NOT NULL CHECK ((trim(model, char(9, 10, 11, 12, 13, 32)) != '' AND instr(model, char(0)) = 0)),
    effort TEXT NOT NULL CHECK (effort IN ('low', 'medium', 'high', 'xhigh')),
    head_sha TEXT CHECK (head_sha IS NULL OR (trim(head_sha, char(9, 10, 11, 12, 13, 32)) != '' AND instr(head_sha, char(0)) = 0)),
    status TEXT NOT NULL CHECK (status IN ('running', 'done', 'blocked', 'denied', 'failed', 'timeout')),
    verdict TEXT CHECK (
        verdict IS NULL
        OR (role = 'verifier' AND status = 'done'
            AND verdict IN ('PASS', 'FAIL') AND head_sha IS NOT NULL)
    ),
    cost_usd REAL CHECK (cost_usd IS NULL OR (cost_usd >= 0.0 AND cost_usd < 9e999)),
    duration_s REAL CHECK (duration_s IS NULL OR (duration_s >= 0.0 AND duration_s < 9e999)),
    artifact_dir TEXT NOT NULL CHECK ((trim(artifact_dir, char(9, 10, 11, 12, 13, 32)) != '' AND instr(artifact_dir, char(0)) = 0)),
    started_at TEXT NOT NULL CHECK ((trim(started_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(started_at, char(0)) = 0)),
    finished_at TEXT CHECK (finished_at IS NULL OR (trim(finished_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(finished_at, char(0)) = 0)),",
        $more,
        "
    CHECK (",
        $driver_rule,
        "),
    CHECK ((status = 'running') = (finished_at IS NULL))
) STRICT"
        )
    };
}

/// The rule that an attempt has the vendor that its run names for the role.
macro_rules! vendor_trigger {
    ($name:literal, $event:literal) => {
        concat!(
            "CREATE TRIGGER ",
            $name,
            " BEFORE ",
            $event,
            " ON attempts BEGIN
    SELECT RAISE(ABORT, 'attempt vendor must match run role vendor')
    FROM runs WHERE run_id = NEW.run_id
      AND ((NEW.role = 'builder' AND NEW.vendor != builder_vendor)
        OR (NEW.role = 'verifier' AND NEW.vendor != verifier_vendor));
END"
        )
    };
}

const RUNS_1: &str = runs!("verifier_vendor != builder_vendor", "");
const RUNS_4: &str = runs!(
    "(
            verifier_vendor != builder_vendor OR allow_same_vendor_verifier = 1
        )",
    ",
    allow_same_vendor_verifier INTEGER NOT NULL DEFAULT 0
        CHECK (allow_same_vendor_verifier IN (0, 1))"
);
// SQLite takes a rule that gives NULL as kept. In the last one `step` is not NULL, because the rule
// before it says so.
pub(super) const RUNS: &str = runs!(
    "(
            verifier_vendor != builder_vendor OR allow_same_vendor_verifier = 1
        )",
    ",
    allow_same_vendor_verifier INTEGER NOT NULL DEFAULT 0
        CHECK (allow_same_vendor_verifier IN (0, 1)),
    playbook TEXT CHECK (playbook IN ('feature', 'bug-fix', 'refactoring')),
    step TEXT CHECK (step IN ('design', 'test', 'build')),
    step_sha TEXT CHECK (step_sha IS NULL OR (trim(step_sha, char(9, 10, 11, 12, 13, 32)) != '' AND instr(step_sha, char(0)) = 0)),
    CHECK ((playbook IS NULL) = (step IS NULL)),
    CHECK (CASE
        WHEN playbook IS NULL THEN step_sha IS NULL
        WHEN playbook = 'feature' THEN step != 'test' AND step_sha IS NULL
        ELSE step != 'design' AND (step = 'build') = (step_sha IS NOT NULL)
    END)"
);

const ATTEMPTS_1: &str = attempts!(
    "(driver = 'claude' AND vendor = 'anthropic') OR (driver = 'agy' AND vendor = 'google')",
    ""
);
const ATTEMPTS_2: &str = attempts!(
    "(driver = 'claude' AND vendor = 'anthropic') OR (driver = 'agy' AND vendor IN ('anthropic', 'google'))",
    ""
);
const ATTEMPTS_3: &str = attempts!("(driver = 'claude' AND vendor = 'anthropic') OR (driver = 'agy' AND vendor IN ('anthropic', 'google'))", "
    pid INTEGER CHECK (pid IS NULL OR pid >= 1),
    heartbeat_at TEXT CHECK (heartbeat_at IS NULL OR (trim(heartbeat_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(heartbeat_at, char(0)) = 0)),
    last_activity TEXT CHECK (
        last_activity IS NULL
        OR (length(last_activity) <= 200 AND instr(last_activity, char(0)) = 0)
    ),");
pub(super) const ATTEMPTS: &str = attempts!("(driver = 'claude' AND vendor = 'anthropic') OR (driver = 'agy' AND vendor IN ('anthropic', 'google'))", "
    pid INTEGER CHECK (pid IS NULL OR pid >= 1),
    heartbeat_at TEXT CHECK (heartbeat_at IS NULL OR (trim(heartbeat_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(heartbeat_at, char(0)) = 0)),
    last_activity TEXT CHECK (
        last_activity IS NULL
        OR (length(last_activity) <= 200 AND instr(last_activity, char(0)) = 0)
    ),
    step TEXT CHECK (step IN ('design', 'test', 'build')),
    hstack_version TEXT CHECK (hstack_version IS NULL OR (trim(hstack_version, char(9, 10, 11, 12, 13, 32)) != '' AND instr(hstack_version, char(0)) = 0)),
    rules_sha256 TEXT CHECK (
        rules_sha256 IS NULL
        OR (length(rules_sha256) = 64 AND rules_sha256 NOT GLOB '*[^0-9a-f]*'
            AND instr(rules_sha256, char(0)) = 0)
    ),
    CHECK ((hstack_version IS NULL) = (rules_sha256 IS NULL)),
    CHECK ((step IS NOT NULL) = (role = 'builder' AND hstack_version IS NOT NULL)),");

const EVENTS: &str = "CREATE TABLE events (
    event_id INTEGER NOT NULL CHECK (event_id >= 1),
    run_id TEXT NOT NULL REFERENCES runs (run_id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('gate_result', 'override', 'safe_output_done', 'safe_output_failed', 'safe_output_intent', 'transition')),
    head_sha TEXT CHECK (head_sha IS NULL OR (trim(head_sha, char(9, 10, 11, 12, 13, 32)) != '' AND instr(head_sha, char(0)) = 0)),
    from_state TEXT CHECK (from_state IN ('INTAKE', 'BASELINE_CHECKING', 'EXECUTING', 'DIFF_GATE', 'TIER1_CHECKING', 'TIER3_REVIEWING', 'VERIFIED', 'PR_OPENED', 'MERGED', 'BLOCKED_BASELINE', 'BLOCKED_BUILDER_QUOTA', 'BLOCKED_DIFF_GATE', 'BLOCKED_CIRCUIT_BREAKER', 'BLOCKED_VERIFIER_UNAVAILABLE', 'BLOCKED_PR_DRIFTED', 'FAILED_WORKER', 'ABORTED')),
    to_state TEXT CHECK (to_state IN ('INTAKE', 'BASELINE_CHECKING', 'EXECUTING', 'DIFF_GATE', 'TIER1_CHECKING', 'TIER3_REVIEWING', 'VERIFIED', 'PR_OPENED', 'MERGED', 'BLOCKED_BASELINE', 'BLOCKED_BUILDER_QUOTA', 'BLOCKED_DIFF_GATE', 'BLOCKED_CIRCUIT_BREAKER', 'BLOCKED_VERIFIER_UNAVAILABLE', 'BLOCKED_PR_DRIFTED', 'FAILED_WORKER', 'ABORTED')),
    detail_json TEXT NOT NULL CHECK (
        json_valid(detail_json) AND json_type(detail_json) = 'object' AND instr(detail_json, char(0)) = 0
    ),
    created_at TEXT NOT NULL CHECK ((trim(created_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(created_at, char(0)) = 0))
) STRICT";

pub(super) const RUNS_INDEX: &str =
    "CREATE INDEX idx_runs_created_at ON runs (created_at DESC, run_id DESC)";
pub(super) const RUN_VENDOR_TRIGGER: &str =
    "CREATE TRIGGER trg_run_vendor BEFORE UPDATE OF builder_vendor, verifier_vendor ON runs BEGIN
    SELECT RAISE(ABORT, 'run vendor must match its attempts')
    WHERE EXISTS (
        SELECT 1 FROM attempts WHERE run_id = NEW.run_id AND vendor != CASE role
            WHEN 'builder' THEN NEW.builder_vendor ELSE NEW.verifier_vendor END
    );
END";

/// The indexes and triggers of `attempts`.
pub(super) const AROUND_ATTEMPTS: [&str; 4] = [
    "CREATE UNIQUE INDEX idx_attempts_run_id ON attempts (run_id, attempt_id)",
    "CREATE UNIQUE INDEX idx_one_verdict_per_sha ON attempts (run_id, head_sha) \
     WHERE role = 'verifier' AND verdict IS NOT NULL",
    vendor_trigger!("trg_attempt_vendor", "INSERT"),
    vendor_trigger!("trg_attempt_vendor_update", "UPDATE"),
];

/// Every statement that makes an empty ledger of a schema, or `None` if no hStack wrote it.
pub(super) fn statements(version: i64) -> Option<[&'static str; 10]> {
    let (runs, attempts) = match version {
        1 => (RUNS_1, ATTEMPTS_1),
        2 => (RUNS_1, ATTEMPTS_2),
        3 => (RUNS_1, ATTEMPTS_3),
        4 => (RUNS_4, ATTEMPTS_3),
        SCHEMA_VERSION => (RUNS, ATTEMPTS),
        _ => return None,
    };
    let [by_run, one_verdict, on_insert, on_update] = AROUND_ATTEMPTS;
    Some([
        runs,
        attempts,
        EVENTS,
        RUNS_INDEX,
        by_run,
        one_verdict,
        "CREATE UNIQUE INDEX idx_events_run_id ON events (run_id, event_id)",
        on_insert,
        on_update,
        RUN_VENDOR_TRIGGER,
    ])
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    #[test]
    fn a_released_schema_never_changes() {
        for (version, hash) in [
            (
                1,
                "31814ae2691febd4240584fe1eae11086ce728a3b17bf8a5c13710de06cc6234",
            ),
            (
                2,
                "c7b4047159938398582ba5e3cf757ce2b4e598a5519ee6822d8462e9f9e8674a",
            ),
            (
                3,
                "cd18044736823af7ef5d26e61b61549b4b1ed414d9a66914f738f8ecb59e7418",
            ),
            (
                4,
                "1596470af5fe901d3be1ca931acb483ca14262ed1050c0ce3373665e41563dee",
            ),
            (
                5,
                "fe3b4b7064c7d730871c611163a183f0832a19a4c2fc8e9dde4e4d5f75bea36f",
            ),
        ] {
            let text = statements(version).unwrap().join("\n");
            let found: String = Sha256::digest(text)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(found, hash, "schema {version}");
        }
    }
}
