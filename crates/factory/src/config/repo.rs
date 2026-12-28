use std::path::Path;

use crate::config::ConfigError;
use crate::types::{HstackHome, RepoConfig, Slug};

/// Reads the config of a repo, `repos/<repo_id>.toml`. Its `repo_id` must fit the file name.
///
/// # Errors
///
/// If the file is missing, is no TOML, has an unknown or missing key, or breaks a rule.
pub fn resolve_repo_config(repo_id: &Slug, home: &HstackHome) -> Result<RepoConfig, ConfigError> {
    let _ = (repo_id, home);
    todo!()
}

/// Reads a repo config from any path. `home` is needed because no `read_only_dirs` may show it.
///
/// # Errors
///
/// As [`resolve_repo_config`], but the file may have any name.
pub fn load_repo_config(path: &Path, home: &HstackHome) -> Result<RepoConfig, ConfigError> {
    let _ = (path, home);
    todo!()
}
