use crate::config::ConfigError;
use crate::types::{HoldoutSet, HstackHome, Slug};

/// Reads a hidden test set, `holdouts/<repo_id>/<name>/` in the hStack home.
///
/// Its hash covers the manifest, the files and the patches, so a run can tell that the set is still
/// the one it began with. A message never shows what is in a file of the set.
///
/// # Errors
///
/// If the folder lies outside the user's home folder, which is all that a cage hides, if a link is
/// in the way, and if the folder does not hold exactly what its manifest names.
pub fn load_holdout_set(
    home: &HstackHome,
    repo_id: &Slug,
    name: &Slug,
) -> Result<HoldoutSet, ConfigError> {
    let _ = (home, repo_id, name);
    todo!()
}
