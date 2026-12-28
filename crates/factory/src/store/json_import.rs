use crate::store::StoreError;
use crate::types::{AttemptRecord, EventRecord, HstackHome, RunRecord};

/// A run as `status.json` holds it. Before the ledger, each run had such a file.
#[expect(
    dead_code,
    reason = "Ledger::open writes its parts to the ledger once it has a body"
)]
#[derive(Debug, Clone, PartialEq)]
pub(super) struct JsonRun {
    pub(super) run: RunRecord,
    pub(super) attempts: Vec<AttemptRecord>,
    pub(super) events: Vec<EventRecord>,
}

/// Reads every `runs/<run id>/status.json`. Changes none of them, so an import can run twice.
///
/// # Errors
///
/// If a file is damaged. Then no run is imported.
#[expect(dead_code, reason = "Ledger::open calls it once it has a body")]
pub(super) fn read_runs(home: &HstackHome) -> Result<Vec<JsonRun>, StoreError> {
    let _ = home;
    todo!()
}
