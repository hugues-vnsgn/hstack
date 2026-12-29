CREATE TABLE runs (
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
        verifier_vendor IN ('anthropic', 'google') AND (
            verifier_vendor != builder_vendor OR allow_same_vendor_verifier = 1
        )
    ),
    state TEXT NOT NULL CHECK (state IN ('INTAKE', 'BASELINE_CHECKING', 'EXECUTING', 'DIFF_GATE', 'TIER1_CHECKING', 'TIER3_REVIEWING', 'VERIFIED', 'PR_OPENED', 'MERGED', 'BLOCKED_BASELINE', 'BLOCKED_BUILDER_QUOTA', 'BLOCKED_DIFF_GATE', 'BLOCKED_CIRCUIT_BREAKER', 'BLOCKED_VERIFIER_UNAVAILABLE', 'BLOCKED_PR_DRIFTED', 'FAILED_WORKER', 'ABORTED')),
    block_reason TEXT CHECK (block_reason IS NULL OR instr(block_reason, char(0)) = 0),
    pending_action TEXT CHECK (pending_action IN ('push', 'pr_create', 'pr_merge')),
    fix_rounds_used INTEGER NOT NULL DEFAULT 0 CHECK (fix_rounds_used >= 0),
    override_sha TEXT CHECK (override_sha IS NULL OR (trim(override_sha, char(9, 10, 11, 12, 13, 32)) != '' AND instr(override_sha, char(0)) = 0)),
    pr_number INTEGER CHECK (pr_number IS NULL OR pr_number >= 1),
    pr_url TEXT CHECK (pr_url IS NULL OR instr(pr_url, char(0)) = 0),
    created_at TEXT NOT NULL CHECK ((trim(created_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(created_at, char(0)) = 0)),
    updated_at TEXT NOT NULL CHECK ((trim(updated_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(updated_at, char(0)) = 0)),
    allow_same_vendor_verifier INTEGER NOT NULL DEFAULT 0
        CHECK (allow_same_vendor_verifier IN (0, 1))
) STRICT;

CREATE TABLE attempts (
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
    finished_at TEXT CHECK (finished_at IS NULL OR (trim(finished_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(finished_at, char(0)) = 0)),
    pid INTEGER CHECK (pid IS NULL OR pid >= 1),
    heartbeat_at TEXT CHECK (heartbeat_at IS NULL OR (trim(heartbeat_at, char(9, 10, 11, 12, 13, 32)) != '' AND instr(heartbeat_at, char(0)) = 0)),
    last_activity TEXT CHECK (
        last_activity IS NULL
        OR (length(last_activity) <= 200 AND instr(last_activity, char(0)) = 0)
    ),
    CHECK ((driver = 'claude' AND vendor = 'anthropic') OR (driver = 'agy' AND vendor IN ('anthropic', 'google'))),
    CHECK ((status = 'running') = (finished_at IS NULL))
) STRICT;

CREATE TABLE events (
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
) STRICT;

CREATE INDEX idx_runs_created_at ON runs (created_at DESC, run_id DESC);

CREATE UNIQUE INDEX idx_attempts_run_id ON attempts (run_id, attempt_id);

CREATE UNIQUE INDEX idx_one_verdict_per_sha ON attempts (run_id, head_sha) WHERE role = 'verifier' AND verdict IS NOT NULL;

CREATE UNIQUE INDEX idx_events_run_id ON events (run_id, event_id);

CREATE TRIGGER trg_attempt_vendor BEFORE INSERT ON attempts BEGIN
    SELECT RAISE(ABORT, 'attempt vendor must match run role vendor')
    FROM runs WHERE run_id = NEW.run_id
      AND ((NEW.role = 'builder' AND NEW.vendor != builder_vendor)
        OR (NEW.role = 'verifier' AND NEW.vendor != verifier_vendor));
END;

CREATE TRIGGER trg_attempt_vendor_update BEFORE UPDATE ON attempts BEGIN
    SELECT RAISE(ABORT, 'attempt vendor must match run role vendor')
    FROM runs WHERE run_id = NEW.run_id
      AND ((NEW.role = 'builder' AND NEW.vendor != builder_vendor)
        OR (NEW.role = 'verifier' AND NEW.vendor != verifier_vendor));
END;

CREATE TRIGGER trg_run_vendor BEFORE UPDATE OF builder_vendor, verifier_vendor ON runs BEGIN
    SELECT RAISE(ABORT, 'run vendor must match its attempts')
    WHERE EXISTS (
        SELECT 1 FROM attempts WHERE run_id = NEW.run_id AND vendor != CASE role
            WHEN 'builder' THEN NEW.builder_vendor ELSE NEW.verifier_vendor END
    );
END;

INSERT INTO runs (run_id, work_item_id, repo_id, spec_path, spec_sha256, base_branch, base_sha, branch_name, clone_path, head_sha, builder_vendor, verifier_vendor, state, block_reason, pending_action, fix_rounds_used, override_sha, pr_number, pr_url, created_at, updated_at) VALUES ('old-run', 'wi-old', 'widgets', '/old/specs/wi-old.md', 'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc', 'main', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'hstack/wi-old-old-run', '/old/home/work/old-run', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'anthropic', 'google', 'VERIFIED', NULL, NULL, 0, NULL, NULL, NULL, '2026-10-01T08:00:00.000000+00:00', '2026-10-05T08:00:00.000000+00:00');
INSERT INTO attempts (attempt_id, run_id, role, driver, vendor, model, effort, head_sha, status, verdict, cost_usd, duration_s, artifact_dir, started_at, finished_at, pid, heartbeat_at, last_activity) VALUES (1, 'old-run', 'builder', 'claude', 'anthropic', 'claude-opus-5-6', 'high', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'done', NULL, 0.5, 12.5, '/old/home/runs/old-run/attempts/builder-1', '2026-10-01T08:00:00.000000+00:00', '2026-10-02T08:00:00.000000+00:00', 4711, '2026-10-02T08:00:00.000000+00:00', 'Edit app.txt');
INSERT INTO attempts (attempt_id, run_id, role, driver, vendor, model, effort, head_sha, status, verdict, cost_usd, duration_s, artifact_dir, started_at, finished_at, pid, heartbeat_at, last_activity) VALUES (2, 'old-run', 'verifier', 'agy', 'google', 'gemini-4-neon', 'high', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'done', 'PASS', NULL, 12.5, '/old/home/runs/old-run/attempts/verifier-1', '2026-10-02T08:00:00.000000+00:00', '2026-10-03T08:00:00.000000+00:00', 4711, '2026-10-02T08:00:00.000000+00:00', 'Edit app.txt');
INSERT INTO events (event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at) VALUES (1, 'old-run', 'transition', NULL, 'INTAKE', 'BASELINE_CHECKING', '{}', '2026-10-01T08:00:00.000000+00:00');
INSERT INTO events (event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at) VALUES (2, 'old-run', 'transition', NULL, 'BASELINE_CHECKING', 'EXECUTING', '{}', '2026-10-02T08:00:00.000000+00:00');
INSERT INTO events (event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at) VALUES (3, 'old-run', 'transition', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'EXECUTING', 'DIFF_GATE', '{}', '2026-10-02T08:00:00.000000+00:00');
INSERT INTO events (event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at) VALUES (4, 'old-run', 'transition', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'DIFF_GATE', 'TIER1_CHECKING', '{}', '2026-10-03T08:00:00.000000+00:00');
INSERT INTO events (event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at) VALUES (5, 'old-run', 'transition', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'TIER1_CHECKING', 'TIER3_REVIEWING', '{}', '2026-10-03T08:00:00.000000+00:00');
INSERT INTO events (event_id, run_id, kind, head_sha, from_state, to_state, detail_json, created_at) VALUES (6, 'old-run', 'transition', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'TIER3_REVIEWING', 'VERIFIED', '{}', '2026-10-04T08:00:00.000000+00:00');

PRAGMA user_version = 4;
