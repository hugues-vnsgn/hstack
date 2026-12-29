//! The hStack Control Plane: it lets one model build a work item, checks the result, lets a second
//! model judge it, and publishes only what passed.
//!
//! Up to 0.3.1 this was a Python program. Both use the same hStack home, so a ledger, a lock and a
//! cache entry of 0.3.1 serve this one. The files in `tests/parity` and `tests/recorded` hold what
//! 0.3.1 answered, and the tests compare with them.
//!
//! # Modules
//!
//! A module calls only those above it.
//!
//! | Module | What it owns |
//! |---|---|
//! | [`pystr`] | Rules of Python for text that Rust does not share |
//! | [`types`] | Names, states, records, configs and results |
//! | [`os`] | Every call that differs between macOS, Linux and Windows |
//! | [`text`] | Hiding secrets and paths, JSON and Markdown |
//! | [`scratch`] | Temporary folders and what a killed hStack left of them |
//! | [`config`] | Repo configs, work item specs and hidden test sets |
//! | [`rules`] | The hStack rules for a worker, by step and language |
//! | [`store`] | The ledger and the locks |
//! | [`git`] | Mirrors, clones, commits and the dependency cache |
//! | [`gates`] | The Diff Gate and Tier 1 |
//! | [`drivers`] | Starting `claude` and `agy` |
//! | [`draft`] | The text of a pull request |
//! | [`forge`] | GitHub |
//! | [`engine`] | The steps of a run, and each command that changes one |
//! | [`board`], [`mcp`], [`cli`] | What a person or a chat sees |
//!
//! # Errors
//!
//! Each module has one error enum. A message is complete in itself, and it holds the text of the
//! error below it, because the program prints only the one on top. An error that holds another one
//! shows it with `#[error("{0}")]` and `#[from]`. With `transparent`,
//! [`os::stop::Stopped::cause_of`] could not find a stop in it.

// Only `os` may lift this, for a call of the system that no safe crate offers.
#![deny(unsafe_code)]

pub mod board;
pub mod cli;
pub mod config;
pub mod draft;
pub mod drivers;
pub mod engine;
pub mod forge;
pub mod gates;
pub mod git;
pub mod mcp;
pub mod os;
pub mod pystr;
pub mod rules;
pub mod scratch;
pub mod store;
pub mod text;
pub mod types;
