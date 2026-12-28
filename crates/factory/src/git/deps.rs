use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::git::{GitError, Mirror};
use crate::scratch::Scratch;
use crate::types::{CommitId, SetupConfig};

/// The installed dependencies of a commit, ready to copy into each checkout.
///
/// Its folder is named after a hash of the lockfiles and of everything else that decides what the
/// install commands do. So two runs with the same lockfiles share it, and so do both programs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepsCache {
    folder: PathBuf,
}

impl DepsCache {
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

impl Mirror {
    /// Runs the install commands on a commit, unless their result is there already.
    ///
    /// They run without a cage, because they need the network, in a fresh checkout and with an
    /// empty home folder of their own. `timeout` counts for each command. If another hStack does
    /// the same work, the first result stays.
    ///
    /// Gives `None` if `setup` has no install command.
    ///
    /// # Errors
    ///
    /// If a lockfile is missing at that commit, if a command fails or takes too long, and if it
    /// does not leave each folder that `setup` names.
    pub fn deps_cache(
        &self,
        base: &CommitId,
        setup: &SetupConfig,
        timeout: Duration,
        scratch: &Scratch,
    ) -> Result<Option<DepsCache>, GitError> {
        let _ = (base, setup, timeout, scratch);
        todo!()
    }
}

/// Copies the `cache_dirs` of a repo from the cache into the home folder that a command will get.
///
/// # Errors
///
/// If there are such folders to copy and no cache.
pub fn copy_cache_dirs(
    deps: Option<&DepsCache>,
    cache_dirs: &[String],
    home: &Path,
) -> Result<(), GitError> {
    let _ = (deps, cache_dirs, home);
    todo!()
}
