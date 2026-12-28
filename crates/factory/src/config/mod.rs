//! Repository configuration and work item specifications.

pub mod spec;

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

pub use spec::{WorkItemSpec, github_issue_reference, load_work_item_spec, parse_work_item_spec};
