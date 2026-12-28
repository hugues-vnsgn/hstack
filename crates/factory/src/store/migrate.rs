use std::path::Path;

use crate::store::StoreError;

/// The schema that this program writes. It can read 1 to 3 too, and upgrades them.
pub const SCHEMA_VERSION: i64 = 4;

/// Gets a ledger that was just opened ready for use.
///
/// It sets what each connection needs, compares the schema with the one that it knows by its text,
/// and upgrades an older one. Before an upgrade it keeps a copy, `ledger.db.v<n>-backup`. If two
/// programs try at once, one upgrades and the other finds the work done.
///
/// # Errors
///
/// For a schema that it does not know, and for an older one if `read_only` is set.
#[expect(
    dead_code,
    reason = "each call of the ledger starts with it once they have bodies"
)]
pub(super) fn prepare(
    db: &rusqlite::Connection,
    ledger: &Path,
    read_only: bool,
) -> Result<(), StoreError> {
    let _ = (db, ledger, read_only);
    todo!()
}
