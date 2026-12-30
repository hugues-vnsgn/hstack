//! Runs from their spec to VERIFIED or blocked, with workers that a test plays.
//!
//! The scenarios of `crates/scenarios` compare whole runs with the answers of 0.3.1. Here is what
//! they do not show: a failure between two writes, a worker that does something odd, and what an
//! older ledger can hold.

mod answers;
mod base_check;
mod builder;
mod change;
mod design;
mod first_step;
mod github;
mod hidden_sets;
mod history;
mod login;
mod merging;
mod planted;
mod publishing;
mod resume;
mod review;
mod rig;
mod start;
mod stops;
mod unfinished;
mod workers;
