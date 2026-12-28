use std::path::Path;

use crate::config::ConfigError;
use crate::types::{HstackHome, RepoConfig, WorkItemSpec};

/// Reads a work item spec from the bytes of its file.
///
/// `path` becomes part of the spec and of each message. `default_base_branch` is for a spec that
/// names no `base_branch`.
///
/// # Errors
///
/// If the bytes are no UTF-8, if the first lines are no valid header, if a key is missing, unknown
/// or twice there, and if there is no text below the header.
pub fn parse_work_item_spec(
    raw: &[u8],
    path: &Path,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let _ = (raw, path, default_base_branch);
    todo!()
}

/// Reads a work item spec from its file. See [`parse_work_item_spec`].
///
/// # Errors
///
/// As [`parse_work_item_spec`], and if the file cannot be read.
pub fn load_work_item_spec(
    path: &Path,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let _ = (path, default_base_branch);
    todo!()
}

/// Reads a spec and the config of the repo that it names. The base branch of the repo stands in for
/// one that the spec does not name.
///
/// # Errors
///
/// As [`load_work_item_spec`] and [`super::resolve_repo_config`].
pub fn load_spec_and_repo(
    path: &Path,
    home: &HstackHome,
) -> Result<(WorkItemSpec, RepoConfig), ConfigError> {
    let _ = (path, home);
    todo!()
}
