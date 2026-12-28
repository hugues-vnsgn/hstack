//! Repository configuration and work item specifications.

pub mod holdout;
pub mod repo;
pub mod spec;
mod toml;
mod values;

#[cfg(test)]
mod test_support;

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

use std::fmt;

/// The message explaining a configuration or work item spec problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    message: String,
}

impl ConfigError {
    /// Creates an error with `message`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

pub use holdout::{HoldoutSet, load_holdout_set};
pub use repo::{
    BudgetsConfig, DriversConfig, RepoConfig, SetupConfig, VerificationConfig, default_hstack_home,
    load_repo_config, resolve_repo_config,
};
pub use spec::{
    WorkItemSpec, github_issue_reference, load_spec_and_repo, load_work_item_spec,
    parse_work_item_spec,
};
pub use values::ConfigInt;
