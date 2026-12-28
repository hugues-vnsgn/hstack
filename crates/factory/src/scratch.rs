//! The temporary folders of a run, and what a killed hStack left of them.
//!
//! From `factory/scratch.py`. A run keeps all its temporary folders below one, `hst-` and 8 hex
//! digits, and writes the name of that one to `runs/<run id>/temporary-folders.json` before it
//! makes it. So the next hStack that works on the run can delete them, even after a power cut.
//!
//! 0.3.1 finds the folder of the active run in a `ContextVar`. Here whoever needs one gets a
//! [`Scratch`], so a function without that parameter cannot leave a folder behind.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::os::fs::{
    FsError, create_private_folder, random_name, remove_folder, temporary_folder, write_atomic,
};
use crate::os::process::{Leftover, NameCheck, stop_leftover};
use crate::types::{HstackHome, RunId, Slug};

/// Why there is no temporary folder.
#[derive(Debug, thiserror::Error)]
pub enum ScratchError {
    #[error("{0}")]
    File(#[from] FsError),
    #[error("no usable temporary folder, not even that of the system")]
    NoPlace,
    /// Such a folder must be recorded, and without a run there is no record.
    #[error("a {0} folder needs an active run")]
    NoRun(&'static str),
}

/// The start of the name of a folder that a run records. 8 hex digits follow.
///
/// A program may open a Unix socket below such a folder, and the path of a socket can be only about
/// 100 bytes long. So the names stay this short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prefix {
    /// Holds all other temporary folders of a run.
    Run,
    /// Holds a hidden test set while it runs, in the hStack home.
    Holdout,
    /// Holds a new entry of the dependency cache while it is built, beside its final place.
    CacheEntry,
}

impl Prefix {
    pub const ALL: [Self; 3] = [Self::Run, Self::Holdout, Self::CacheEntry];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Run => "hst-",
            Self::Holdout => "hstack-holdout-",
            Self::CacheEntry => ".work-",
        }
    }
}

/// Makes temporary folders. Dropping it deletes those that are left.
///
/// Only the process that holds the lock of the repo may use the scratch of a run.
#[derive(Debug)]
pub struct Scratch {
    /// The folder with the evidence of the run, or `None` for a command without a run.
    run_dir: Option<PathBuf>,
    /// What this process made and still has to delete. The first one with [`Prefix::Run`] holds
    /// the folders of [`Scratch::temp_folder`].
    claimed: RefCell<Vec<PathBuf>>,
}

impl Scratch {
    pub fn for_run(home: &HstackHome, run_id: &RunId) -> Self {
        Self::recorded_in(home.run(run_id))
    }

    /// For `hstack check-holdout`, which works like a run but leaves none.
    ///
    /// No run can have the name of its record, because a run id starts with a letter or a digit.
    pub fn for_holdout_check(home: &HstackHome, repo_id: &Slug) -> Self {
        Self::recorded_in(home.runs().join(format!(".check-holdout-{repo_id}")))
    }

    /// For a command that belongs to no run, such as `hstack doctor`. Its folders lie side by side
    /// in the temporary folder of the system, and nothing records them.
    pub fn unrecorded() -> Self {
        Self {
            run_dir: None,
            claimed: RefCell::default(),
        }
    }

    fn recorded_in(run_dir: PathBuf) -> Self {
        Self {
            run_dir: Some(run_dir),
            claimed: RefCell::default(),
        }
    }

    /// Stops the command that a killed hStack left running, and deletes the folders that it
    /// recorded. Call it before the first folder is made.
    ///
    /// Of a folder that stays it logs a warning, and it stays in the record. All of them stay while
    /// the command may still run, because it can work there.
    pub fn clear_earlier(&self) -> Leftover {
        self.clear_with(|command| stop_leftover(command, NameCheck::Ignore))
    }

    fn clear_with(&self, stop: impl Fn(&Path) -> Leftover) -> Leftover {
        let Some(command) = self.command_record() else {
            return Leftover::NoRecord;
        };
        let leftover = stop(&command);
        if !matches!(leftover, Leftover::StillRuns(_)) {
            self.discard(&self.recorded());
        }
        leftover
    }

    /// The file that names the running Tier 1 command, for [`crate::os::process::ChildRecord`].
    /// `None` without a run.
    pub fn command_record(&self) -> Option<PathBuf> {
        self.run_dir.as_ref().map(|dir| dir.join("command.child"))
    }

    /// A new folder in the folder of the run. The first call makes that one too.
    ///
    /// `prefix` can be empty where the path must stay short, because a socket will lie in it.
    ///
    /// # Errors
    ///
    /// If no temporary folder of the system takes a new one.
    pub fn temp_folder(&self, prefix: &str) -> Result<TempFolder<'_>, ScratchError> {
        let system = || temporary_folder().ok_or(ScratchError::NoPlace);
        let parent = if self.run_dir.is_none() {
            system()?
        } else {
            match self.run_folder() {
                Some(folder) => folder,
                None => self.claim(&system()?, Prefix::Run)?,
            }
        };
        let path = new_folder(&parent, prefix, |_| Ok(()))?;
        Ok(TempFolder {
            scratch: self,
            path,
        })
    }

    /// A new folder in `parent`, which the run records before it exists.
    ///
    /// # Errors
    ///
    /// [`ScratchError::NoRun`] for an unrecorded scratch, and if `parent` takes no new folder.
    pub fn recorded_folder(
        &self,
        parent: &Path,
        prefix: Prefix,
    ) -> Result<TempFolder<'_>, ScratchError> {
        if self.run_dir.is_none() {
            return Err(ScratchError::NoRun(prefix.as_str()));
        }
        let path = self.claim(parent, prefix)?;
        Ok(TempFolder {
            scratch: self,
            path,
        })
    }

    /// The folder that holds those of [`Scratch::temp_folder`], once there is one.
    fn run_folder(&self) -> Option<PathBuf> {
        let claimed = self.claimed.borrow();
        claimed
            .iter()
            .find(|folder| kind_of(folder) == Some(Prefix::Run))
            .cloned()
    }

    /// Makes a folder that the record names before it exists.
    fn claim(&self, parent: &Path, prefix: Prefix) -> Result<PathBuf, FsError> {
        let recorded = self.recorded();
        let folder = new_folder(parent, prefix.as_str(), |folder| {
            let mut all = recorded.clone();
            all.push(folder.to_owned());
            self.save(&all)
        })?;
        self.claimed.borrow_mut().push(folder.clone());
        Ok(folder)
    }

    /// Deletes folders and takes those that are gone out of the record.
    fn discard(&self, folders: &[PathBuf]) {
        let mut left = self.recorded();
        let recorded = left.len();
        for folder in folders {
            if delete(folder) {
                left.retain(|kept| kept != folder);
            }
        }
        if left.len() < recorded
            && let Err(error) = self.save(&left)
        {
            log::warn!("cannot update the record of the temporary folders: {error}");
        }
    }

    fn record(&self) -> Option<PathBuf> {
        let run_dir = self.run_dir.as_ref()?;
        Some(run_dir.join("temporary-folders.json"))
    }

    /// The folders in the record, without anything that no run could have written there.
    fn recorded(&self) -> Vec<PathBuf> {
        let read = || serde_json::from_slice(&fs::read(self.record()?).ok()?).ok();
        let Some(serde_json::Value::Array(items)) = read() else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| item.as_str().map(PathBuf::from))
            .filter(|folder| folder.is_absolute() && kind_of(folder).is_some())
            .collect()
    }

    fn save(&self, folders: &[PathBuf]) -> Result<(), FsError> {
        let Some(record) = self.record() else {
            return Ok(());
        };
        let failed = |source| FsError::new(&record, source);
        if folders.is_empty() {
            return match fs::remove_file(&record) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failed(error)),
                _ => Ok(()),
            };
        }
        if let Some(run_dir) = record.parent() {
            fs::create_dir_all(run_dir).map_err(failed)?;
        }
        let paths: Vec<_> = folders.iter().map(|path| path.to_string_lossy()).collect();
        let text = serde_json::json!(paths);
        write_atomic(&record, format!("{text}\n").as_bytes())
    }
}

/// Which kind of recorded folder has such a name, if any.
fn kind_of(folder: &Path) -> Option<Prefix> {
    let name = folder.file_name()?.to_str()?;
    let is_hex = |ch: char| matches!(ch, '0'..='9' | 'a'..='f');
    Prefix::ALL.into_iter().find(|prefix| {
        name.strip_prefix(prefix.as_str())
            .is_some_and(|rest| rest.len() == 8 && rest.chars().all(is_hex))
    })
}

/// Makes a folder whose name nobody has. `announce` gets the path before the folder exists.
fn new_folder(
    parent: &Path,
    prefix: &str,
    announce: impl Fn(&Path) -> Result<(), FsError>,
) -> Result<PathBuf, FsError> {
    loop {
        let folder = parent.join(format!("{prefix}{}", random_name()));
        announce(&folder)?;
        match create_private_folder(&folder) {
            Err(error) if error.source.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|()| folder),
        }
    }
}

fn delete(folder: &Path) -> bool {
    let is_gone = remove_folder(folder);
    if !is_gone {
        log::warn!("cannot remove the temporary folder {}", folder.display());
    }
    is_gone
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let claimed = self.claimed.take();
        if !claimed.is_empty() {
            self.discard(&claimed);
        }
    }
}

/// A temporary folder that is deleted with everything in it when this value is dropped.
#[derive(Debug)]
pub struct TempFolder<'a> {
    scratch: &'a Scratch,
    path: PathBuf,
}

impl TempFolder<'_> {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFolder<'_> {
    fn drop(&mut self) {
        let mut claimed = self.scratch.claimed.borrow_mut();
        if let Some(at) = claimed.iter().position(|folder| *folder == self.path) {
            claimed.remove(at);
            self.scratch.discard(std::slice::from_ref(&self.path));
        } else {
            delete(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Child;

    use serde_json::{Value, json};
    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::os::process::{ChildRecord, Command, Env, run};
    use crate::os::testing::{
        EndsGroup, another_hstack, ask_python, group_runs, make_link, mode_of, number_in, python,
        set_mode, soon,
    };

    struct Home {
        folder: TempDir,
        home: HstackHome,
    }

    impl Home {
        fn new() -> Self {
            let folder = tempdir().unwrap();
            let home = HstackHome::new(folder.path().to_owned());
            Self { folder, home }
        }

        fn scratch(&self) -> Scratch {
            Scratch::for_run(&self.home, &"run-1".parse().unwrap())
        }

        fn at(&self, name: &str) -> PathBuf {
            self.folder.path().join(name)
        }

        fn record(&self) -> PathBuf {
            self.at("runs/run-1/temporary-folders.json")
        }

        fn on_record(&self) -> Value {
            let read = fs::read(self.record()).ok();
            read.map_or(Value::Null, |text| serde_json::from_slice(&text).unwrap())
        }
    }

    #[test]
    fn a_run_has_one_folder_and_removes_it_at_its_end() {
        let home = Home::new();
        let scratch = home.scratch();
        assert_eq!(home.on_record(), Value::Null);
        let first = scratch.temp_folder("hstack-gh-").unwrap();
        let second = scratch.temp_folder("").unwrap();
        let of_run = first.path().parent().unwrap().to_owned();
        assert_eq!(second.path().parent(), Some(of_run.as_path()));
        assert_eq!(of_run.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(kind_of(&of_run), Some(Prefix::Run));
        let name_of = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(name_of(first.path()).len(), "hstack-gh-01234567".len());
        assert_eq!(name_of(second.path()).len(), 8);
        assert_eq!((mode_of(&of_run), mode_of(second.path())), (0o700, 0o700));
        assert_eq!(home.on_record(), json!([of_run]));

        let other = Scratch::for_run(&home.home, &"run-2".parse().unwrap());
        let of_other = other
            .temp_folder("")
            .unwrap()
            .path()
            .parent()
            .unwrap()
            .to_owned();
        assert_ne!(of_other, of_run);

        let (first_path, second_path) = (first.path().to_owned(), second.path().to_owned());
        fs::write(first_path.join("file"), "x").unwrap();
        drop(first);
        assert!(!first_path.exists() && second_path.exists());
        assert_eq!(home.on_record(), json!([of_run]));
        drop(second);
        drop(scratch);
        assert!(!of_run.exists() && !home.record().exists());
        assert!(of_other.exists());
        drop(other);
        assert!(!of_other.exists());
    }

    #[test]
    fn a_folder_elsewhere_is_on_record_until_it_is_gone() {
        let home = Home::new();
        let scratch = home.scratch();
        let of_run = scratch.temp_folder("").unwrap();
        let set = scratch
            .recorded_folder(home.folder.path(), Prefix::Holdout)
            .unwrap();
        let set_path = set.path().to_owned();
        assert_eq!(set_path.parent(), Some(home.folder.path()));
        assert_eq!(kind_of(&set_path), Some(Prefix::Holdout));
        let run_folder = of_run.path().parent().unwrap();
        assert_eq!(home.on_record(), json!([run_folder, set_path]));
        drop(set);
        assert!(!set_path.exists());
        assert_eq!(home.on_record(), json!([run_folder]));
        let missing = scratch.recorded_folder(&home.at("gone"), Prefix::CacheEntry);
        assert!(matches!(missing, Err(ScratchError::File(_))));
        // It was on record before the attempt to make it.
        assert_eq!(home.on_record().as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_command_without_a_run_records_nothing() {
        let scratch = Scratch::unrecorded();
        let (one, other) = (
            scratch.temp_folder("hstack-doctor-").unwrap(),
            scratch.temp_folder("hstack-doctor-").unwrap(),
        );
        assert_eq!(one.path().parent(), Some(std::env::temp_dir().as_path()));
        assert_ne!(one.path(), other.path());
        let path = one.path().to_owned();
        drop(one);
        assert!(!path.exists() && other.path().exists());
        assert_eq!(scratch.command_record(), None);
        assert!(matches!(scratch.clear_earlier(), Leftover::NoRecord));
        let folder = tempdir().unwrap();
        let refused = scratch.recorded_folder(folder.path(), Prefix::Holdout);
        let text = "a hstack-holdout- folder needs an active run";
        assert_eq!(refused.unwrap_err().to_string(), text);
    }

    #[test]
    fn a_check_of_a_hidden_set_keeps_its_record_apart_from_each_run() {
        let home = Home::new();
        let scratch = Scratch::for_holdout_check(&home.home, &"widgets".parse().unwrap());
        let expected = home.at("runs/.check-holdout-widgets/command.child");
        assert_eq!(scratch.command_record(), Some(expected));
        assert!(".check-holdout-widgets".parse::<RunId>().is_err());
    }

    #[test]
    fn a_leftover_with_write_protected_folders_goes_away() {
        let home = Home::new();
        let left = left_by_a_killed_run(&home);
        let module = left.join("cache/module");
        fs::create_dir_all(&module).unwrap();
        fs::write(module.join("code.go"), "x\n").unwrap();
        set_mode(&module, 0o500);
        set_mode(&left.join("cache"), 0o500);
        assert!(matches!(home.scratch().clear_earlier(), Leftover::NoRecord));
        assert!(!left.exists() && !home.record().exists());
    }

    /// The path of a folder that is on record, and whose process has no chance to remove it.
    fn left_by_a_killed_run(home: &Home) -> PathBuf {
        let scratch = home.scratch();
        let folder = scratch
            .recorded_folder(home.folder.path(), Prefix::Run)
            .unwrap();
        let path = folder.path().to_owned();
        std::mem::forget(folder);
        std::mem::forget(scratch);
        path
    }

    #[test]
    fn the_folders_stay_while_the_command_may_still_run() {
        let home = Home::new();
        let left = left_by_a_killed_run(&home);
        let on_record = home.on_record();
        let fails = |_: &Path| Leftover::StillRuns(io::Error::other("no luck"));
        assert!(matches!(
            home.scratch().clear_with(fails),
            Leftover::StillRuns(_)
        ));
        assert!(left.exists());
        assert_eq!(home.on_record(), on_record);
        home.scratch().clear_earlier();
        assert!(!left.exists() && !home.record().exists());
    }

    #[test]
    fn a_cleanup_follows_no_link_and_ignores_a_name_that_no_run_makes() {
        let home = Home::new();
        let kept = home.at("kept");
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("file"), "x\n").unwrap();
        let left = left_by_a_killed_run(&home);
        fs::remove_dir(&left).unwrap();
        make_link(&kept, &left);
        home.scratch().clear_earlier();
        assert!(left.is_symlink());
        assert!(!home.record().exists());

        for name in [
            "hst-0123abc",
            "hst-0123ABCD",
            "hst-0123abcdef",
            "x-0123abcd",
        ] {
            fs::create_dir(home.at(name)).unwrap();
        }
        let mut names = vec![json!(kept), json!(7), json!("hst-0123abcd")];
        names.extend(
            [
                "hst-0123abc",
                "hst-0123ABCD",
                "hst-0123abcdef",
                "x-0123abcd",
            ]
            .map(|name| json!(home.at(name))),
        );
        for text in [&json!(names).to_string(), "{broken", "7"] {
            fs::write(home.record(), text).unwrap();
            home.scratch().clear_earlier();
            assert!(kept.join("file").exists());
            assert!(home.at("hst-0123ABCD").exists() && home.at("x-0123abcd").exists());
        }
    }

    #[test]
    fn a_folder_that_cannot_go_stays_on_record() {
        let home = Home::new();
        let closed = home.at("closed");
        fs::create_dir(&closed).unwrap();
        let scratch = home.scratch();
        let folder = scratch
            .recorded_folder(&closed, Prefix::CacheEntry)
            .unwrap();
        let path = folder.path().to_owned();
        set_mode(&closed, 0o500);
        drop(folder);
        assert!(path.exists());
        assert_eq!(home.on_record(), json!([path]));
        set_mode(&closed, 0o700);
        scratch.clear_earlier();
        assert!(!path.exists() && !home.record().exists());
    }

    /// Works on a run until someone kills it, for the test below.
    #[test]
    #[ignore = "another test starts it as a process of its own"]
    fn works_on_a_run() {
        let Some(home) = std::env::var_os("HSTACK_TEST_HOME") else {
            return;
        };
        let home = HstackHome::new(home.into());
        let scratch = Scratch::for_run(&home, &"run-1".parse().unwrap());
        let folder = scratch.temp_folder("").unwrap();
        let set = scratch
            .recorded_folder(home.root(), Prefix::Holdout)
            .unwrap();
        fs::write(set.path().join("hidden"), "x").unwrap();
        let env = Env::from([("PATH".to_owned(), "/usr/bin:/bin".into())]);
        let limit = std::time::Duration::from_secs(60);
        // The shell becomes another program, as a Tier 1 command may, and has a child by then.
        let script = "sleep 60 & echo $! > child.part; mv child.part \"$1\"; exec sleep 60";
        let command = Command::new("sh", &env, limit).args(["-c", script, "sh"]);
        let command = command.args([home.root().join("child")]);
        let record = scratch.command_record().unwrap();
        fs::write(home.root().join("folder"), folder.path().to_str().unwrap()).unwrap();
        let command = command.cwd(folder.path()).record(ChildRecord {
            path: &record,
            name: "sh",
        });
        run(&command).unwrap();
    }

    const PYTHON_THAT_WORKS_ON_A_RUN: &str = "import sys
from pathlib import Path
from factory.gates import run_process_group
from factory.scratch import recorded_folder, run_folder, run_scratch
home = Path(sys.argv[1])
script = 'sleep 60 & echo $! > child.part; mv child.part ' + str(home / 'child') + '; exec sleep 60'
with run_scratch(home, 'run-1'), recorded_folder(home, 'hstack-holdout-') as hidden:
    (hidden / 'hidden').write_text('x')
    (home / 'folder').write_text(str(run_folder()))
    run_process_group(['sh', '-c', script], run_folder(), {'PATH': '/usr/bin:/bin'}, 60)";

    /// Kills a process that works on a run. Gives the folders that it left, and its group.
    fn kill_at_work(home: &Home, mut worker: Child) -> (Vec<PathBuf>, EndsGroup) {
        let child = number_in(&home.at("child"));
        let command = home.at("runs/run-1/command.child");
        assert!(soon(|| command.exists()), "the command is not on record");
        worker.kill().unwrap();
        worker.wait().unwrap();
        let folders: Vec<PathBuf> = serde_json::from_value(home.on_record()).unwrap();
        assert_eq!(folders.len(), 2);
        assert!(folders.iter().all(|folder| folder.is_dir()));
        let command: Value = serde_json::from_slice(&fs::read(command).unwrap()).unwrap();
        let group = EndsGroup(command["pid"].as_u64().unwrap().try_into().unwrap());
        assert_ne!(child, group.0);
        assert!(group_runs(group.0));
        (folders, group)
    }

    fn assert_nothing_left(home: &Home, folders: &[PathBuf], group: &EndsGroup) {
        assert!(soon(|| !group_runs(group.0)));
        assert!(folders.iter().all(|folder| !folder.exists()));
        assert_eq!(fs::read_dir(home.at("runs/run-1")).unwrap().count(), 0);
    }

    #[test]
    fn this_program_clears_what_a_killed_0_3_1_left() {
        let home = Home::new();
        let worker = python(PYTHON_THAT_WORKS_ON_A_RUN)
            .arg(home.folder.path())
            .spawn();
        let (folders, group) = kill_at_work(&home, worker.unwrap());
        let scratch = home.scratch();
        assert!(matches!(scratch.clear_earlier(), Leftover::Stopped));
        assert_nothing_left(&home, &folders, &group);
    }

    #[test]
    fn python_0_3_1_clears_what_this_program_left_when_killed() {
        let home = Home::new();
        let worker = another_hstack(module_path!(), "works_on_a_run")
            .env("HSTACK_TEST_HOME", home.folder.path())
            .spawn();
        let (folders, group) = kill_at_work(&home, worker.unwrap());
        let clear = "import json, sys; from pathlib import Path
from factory.drivers import reap_orphan_child
from factory.scratch import RunScratch
earlier = RunScratch(Path(json.loads(sys.argv[1])), 'run-1')
said = reap_orphan_child(earlier.child, any_name=True)
earlier.discard_recorded()
print(json.dumps(said))";
        let said = ask_python(clear, &json!(home.folder.path()));
        assert!(
            said.as_str()
                .unwrap()
                .starts_with("stopped its leftover sh")
        );
        assert_nothing_left(&home, &folders, &group);
    }
}
