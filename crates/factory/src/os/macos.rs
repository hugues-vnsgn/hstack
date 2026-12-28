//! The cage of macOS: `sandbox-exec` with a profile that refuses all it does not name.

use std::path::Path;

use crate::os::cage::{Cage, CageError, Probe};
use crate::os::system::{Cages, Confinement};
use crate::types::{DoctorCheck, SandboxAllow};

pub(super) struct Seatbelt;

impl Cages for Seatbelt {
    const UNSAFE_IN_PATHS: &'static [char] = &['"', '\\', '\n', '\r', '\0'];
    const IS_SUPPORTED: bool = true;

    /// Writes the profile to `rules_file` with the extension `sb`. The same rules give the same
    /// text as in 0.3.1.
    fn ready(_cage: &Cage, _rules_file: &Path) -> Result<Box<dyn Confinement>, CageError> {
        todo!()
    }

    fn check() -> DoctorCheck {
        todo!()
    }

    fn prove(_allow: &[SandboxAllow], _toolchain: &Path) -> Result<Vec<Probe>, CageError> {
        todo!()
    }
}
