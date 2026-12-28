//! A system for which hStack has no code yet. Every call answers `Unsupported`.

use crate::os::process::SystemTools;
use crate::os::system::{Cages, System};

pub(super) struct Other;

impl System for Other {
    const NULL_DEVICE: &'static str = "NUL";
    const PATH_SEPARATOR: char = ';';
    const SHARED_TEMPORARY: &'static [&'static str] = &[];

    fn tool_folders(_tools: SystemTools) -> &'static [&'static str] {
        &[]
    }
}

impl Cages for Other {}
