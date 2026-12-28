//! The words, records, configs and results that all other modules share.
//!
//! A value that a rule forbids cannot be built: names are checked when they are read, and every
//! closed set is an enum. Nothing here starts a program or reads a file.

mod config;
mod error;
mod home;
mod ids;
mod records;
mod results;
mod state;
mod words;

pub use config::*;
pub use error::TypesError;
pub use home::HstackHome;
pub use ids::*;
pub use records::*;
pub use results::*;
pub use state::RunState;
pub use words::*;
