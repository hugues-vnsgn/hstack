use std::path::{Path, PathBuf};

use crate::drivers::attempt::Attempt;
use crate::os::fs::{FsError, create_private_folder, remove_folder, resolve, write_atomic};

/// Its name in the folder of an attempt.
pub(super) const HOME: &str = "home";

/// A home folder for one start of a tool, with nothing in it but a copy of the user's login.
///
/// Dropping it deletes it with everything that the tool left there.
pub(super) struct OwnHome {
    pub(super) folder: PathBuf,
}

/// The copy of a login: its path below the home folder, and what it holds.
pub(super) type LoginFile<'a> = (&'a Path, &'a [u8]);

impl OwnHome {
    /// Makes the home and lets the tool of this attempt have it as its `HOME`.
    ///
    /// # Errors
    ///
    /// If it cannot be written, and if one that a killed hStack left cannot be deleted.
    pub(super) fn make(
        attempt: &mut Attempt<'_>,
        login: Option<LoginFile<'_>>,
    ) -> Result<Self, FsError> {
        let folder = resolve(attempt.folder).join(HOME);
        let is_free = remove_home(&folder);
        if let Err(error) = fill(&folder, login) {
            if is_free {
                remove_home(&folder);
            }
            return Err(error);
        }
        let home = folder.clone().into_os_string();
        attempt.env.insert("HOME".to_owned(), home);
        Ok(Self { folder })
    }
}

fn fill(home: &Path, login: Option<LoginFile<'_>>) -> Result<(), FsError> {
    create_private_folder(home)?;
    let Some((path, content)) = login else {
        return Ok(());
    };
    let mut folder = home.to_owned();
    for name in path.parent().into_iter().flatten() {
        folder.push(name);
        create_private_folder(&folder)?;
    }
    write_atomic(&home.join(path), content)
}

impl Drop for OwnHome {
    fn drop(&mut self) {
        remove_home(&self.folder);
    }
}

/// Says whether it is gone.
pub(super) fn remove_home(home: &Path) -> bool {
    let is_gone = remove_folder(home);
    if !is_gone {
        let home = home.display();
        log::warn!("cannot remove the copy of a login in {home}");
    }
    is_gone
}
