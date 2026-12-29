//! Runs a whole `hstack` program from outside.
//!
//! `HSTACK_BIN` names the program. A scenario gives it a small GitHub repository, a home of its own
//! and stand-ins for `claude`, `agy`, `gh` and `git`, starts its commands, and compares what a
//! person, a chat, GitHub and the disk can see afterwards with a recorded answer in `golden/`.
#![forbid(unsafe_code)]

pub mod claude_login;

mod compare;
mod config;
mod ledger;
mod names;
mod runner;
mod snapshot;
mod world;

pub use config::{Spec, holdout_manifest};
pub use runner::{Scenario, run};
pub use world::{Done, Held, Program, Run, Started, World, alive};
