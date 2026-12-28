use crate::engine::EngineError;
use crate::types::{DoctorReport, HstackHome, Slug};

/// Checks what a run needs: the repo configs, both tools, the quotas of `agy`, the forge accounts,
/// the cage and the ledger. Without `repo_id` it looks at every config.
///
/// Something that is wrong is a failed check. Without any config it checks both tools and one
/// default model.
///
/// # Errors
///
/// If hStack must end, and if there is no temporary folder to start a tool in.
pub fn run_doctor(home: &HstackHome, repo_id: Option<&Slug>) -> Result<DoctorReport, EngineError> {
    let _ = (home, repo_id);
    todo!()
}
