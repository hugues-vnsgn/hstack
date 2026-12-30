use std::ffi::OsString;
use std::fs;
use std::path::Path;

use crate::git::call::{LONG_LIMIT, args, tail};
use crate::git::mirror::{commit_of, paths_in};
use crate::git::planted::refuse_planted;
use crate::git::{
    Git, GitError, Mirror, check_absolute, check_free, check_message, check_own_repository,
    create_parent, parse_name_status, refused,
};
use crate::os::fs::{FsError, remove_folder};
use crate::pystr::repr;
use crate::scratch::Scratch;
use crate::types::{CommitId, RepoPath};

/// The repository in which the builder of a run works. It has no remote and shares no file with
/// the mirror. The builder can change everything in it but its `.git`.
#[derive(Debug, Clone, Copy)]
pub struct WorkerClone<'a> {
    pub mirror: &'a Mirror,
    /// Absolute.
    pub path: &'a Path,
    /// The branch of the run, here and in the mirror.
    pub branch: &'a str,
}

impl WorkerClone<'_> {
    /// Makes the clone with its branch at `base`.
    ///
    /// # Errors
    ///
    /// If the folder exists. If Git fails, it leaves no folder behind.
    pub fn create(&self, base: &CommitId) -> Result<(), GitError> {
        self.git().check_branch(self.branch)?;
        check_absolute(self.path, "clone_path")?;
        check_free(self.path, "worker clone")?;
        create_parent(self.path)?;
        let made = self.fill(base);
        if made.is_err() {
            remove_folder(self.path);
        }
        made
    }

    fn fill(&self, base: &CommitId) -> Result<(), GitError> {
        let call = || self.git().in_checkout(self.path);
        self.git()
            .call()
            .checked(args!["init", "-q", "--", self.path])?;
        call().limit(LONG_LIMIT).checked(args![
            "fetch",
            "-q",
            "--no-tags",
            "--",
            self.mirror.path(),
            base.as_str()
        ])?;
        call().checked(args!["checkout", "-q", "-b", self.branch, "FETCH_HEAD"])?;
        check_own_repository(self.path)?;
        let shown = self.path.display();
        if self.git().head_of(self.path)? != *base {
            return refused(format!("worker clone {shown} HEAD is not {base}"));
        }
        let remotes = call().checked(args!["remote"])?.value();
        if !remotes.is_empty() {
            let remotes = repr(&remotes);
            return refused(format!(
                "worker clone {shown} must have no remotes, found {remotes}"
            ));
        }
        Ok(())
    }

    fn git(&self) -> &Git {
        self.mirror.git()
    }

    /// Deletes the clone, if there is one, and makes a new one with its branch at `target`.
    ///
    /// Git reads nothing of the old one, because a worker could write to it.
    ///
    /// # Errors
    ///
    /// If the path is a link, and as [`WorkerClone::create`].
    pub fn reset(&self, target: &CommitId) -> Result<(), GitError> {
        self.git().check_branch(self.branch)?;
        check_absolute(self.path, "clone_path")?;
        let shown = self.path.display();
        if self.path.is_symlink() {
            return refused(format!(
                "worker clone {shown} is a symlink; refusing to follow it"
            ));
        }
        if let Err(error) = fs::remove_dir_all(self.path)
            && !remove_folder(self.path)
        {
            let error = FsError::new(self.path, error);
            return refused(format!(
                "cannot delete the old worker clone {shown}: {error}"
            ));
        }
        self.create(target)
    }

    /// Commits all edits of the builder and brings the commit into the mirror.
    ///
    /// Gives `None` if there are none, and also if the files are those of `base` again.
    ///
    /// # Errors
    ///
    /// [`GitError::Planted`], and if the clone is not on its branch any more, and if the message
    /// would name a second author.
    pub fn commit(&self, base: &CommitId, message: &str) -> Result<Option<CommitId>, GitError> {
        self.git().check_branch(self.branch)?;
        check_message(message)?;
        refuse_planted(self.path)?;
        check_own_repository(self.path)?;
        let call = || self.git().in_checkout(self.path);
        let branch = format!("refs/heads/{}", self.branch);
        let current = call().run(args!["symbolic-ref", "-q", "HEAD"])?;
        if current.value() != branch {
            let (path, name) = (self.path.display(), repr(self.branch));
            return refused(format!("worker clone {path} is not on branch {name}"));
        }
        let status = call().checked(args!["status", "--porcelain=v1", "-uall"])?;
        if status.value().is_empty() {
            return Ok(None);
        }
        call().checked(args!["add", "-A"])?;
        let compare_with =
            |commit: &str| call().run(args!["diff", "--cached", "--quiet", commit, "--"]);
        if compare_with("HEAD")?.code == 0 {
            return Ok(None);
        }
        let with_base = compare_with(base.as_str())?;
        match with_base.code {
            0 => {
                call().checked(args!["reset", "-q"])?;
                return Ok(None);
            }
            1 => {}
            _ => {
                let said = tail(&String::from_utf8_lossy(&with_base.stderr), None);
                return refused(format!("git diff --cached {base} failed: {said}"));
            }
        }
        call()
            .by_hstack()
            .config("commit.gpgsign=false")
            .checked(args![
                "commit",
                "-q",
                "--no-verify",
                "--no-gpg-sign",
                "--cleanup=strip",
                "-m",
                message
            ])?;
        let head = self.git().head_of(self.path)?;
        self.mirror.call().limit(LONG_LIMIT).checked(args![
            "fetch",
            "-q",
            "--no-tags",
            "--",
            self.path,
            format!("{head}:{branch}")
        ])?;
        let imported = self.mirror.call().checked(&commit_of(&branch))?.value();
        if imported != head.as_str() {
            return refused(format!("mirror {branch} is {imported}, expected {head}"));
        }
        Ok(Some(head))
    }

    /// Keeps the edits of a builder that was stopped, as a commit in the mirror on no branch. Gives
    /// `None` if there are none.
    ///
    /// # Errors
    ///
    /// [`GitError::Planted`], and if Git would leave out a file, for example one that it cannot
    /// read. So all edits are kept or none.
    pub fn save_edits(
        &self,
        head: &CommitId,
        message: &str,
        scratch: &Scratch,
    ) -> Result<Option<CommitId>, GitError> {
        check_message(message)?;
        refuse_planted(self.path)?;
        let folder = scratch.temp_folder("hstack-index-")?;
        let index = folder.path().join("index");
        let ask = |args: &[OsString], input: Option<&[u8]>| {
            // The builder could write to the clone's own .git.
            let mut call = self
                .git()
                .on_files(self.path, self.mirror.path())
                .config("core.safecrlf=false")
                .env("GIT_INDEX_FILE", &index)
                .env("LC_ALL", "C")
                .limit(LONG_LIMIT);
            if let Some(input) = input {
                call = call.stdin(input);
            }
            let answer = call.checked(args)?;
            let said = String::from_utf8_lossy(&answer.stderr);
            if says_left_out(&said) {
                let (command, said) = (args[0].display(), tail(&said, None));
                return refused(format!("git {command}: {said}"));
            }
            Ok(answer)
        };
        let stage = |option: &str, paths: &[&RepoPath]| {
            let list: Vec<&[u8]> = paths
                .iter()
                .flat_map(|path| [path.as_bytes(), b"\0"])
                .collect();
            let args = args!["update-index", option, "-z", "--stdin"];
            ask(args, Some(&list.concat())).map(drop)
        };

        ask(args!["read-tree", head.as_str()], None)?;
        // Without `dirty`, Git runs `git status` in a submodule, with the config that it has there.
        let edits = ask(
            args![
                "diff",
                "--name-status",
                "--no-renames",
                "--ignore-submodules=dirty",
                "-z"
            ],
            None,
        )?;
        let edits = parse_name_status(&edits.stdout)?;
        let new = ask(
            args!["ls-files", "--others", "--exclude-standard", "-z"],
            None,
        )?;
        let new: Vec<RepoPath> = paths_in(&new.stdout).collect();
        if let Some(path) = new.iter().find(|path| path.as_bytes().ends_with(b"/")) {
            return refused(format!("{path} is a Git repository of its own"));
        }
        // Deleted files go first, because a new file or link can have the name of their folder.
        let paths_if = |is_deleted: bool| {
            let edits = edits
                .iter()
                .filter(move |edit| (edit.status == "D") == is_deleted);
            edits.map(|edit| &edit.path)
        };
        stage("--force-remove", &paths_if(true).collect::<Vec<_>>())?;
        stage("--add", &paths_if(false).chain(&new).collect::<Vec<_>>())?;
        let tree = ask(args!["write-tree"], None)?.value();
        let before = format!("{head}^{{tree}}");
        if tree == ask(args!["rev-parse", "--verify", before], None)?.value() {
            return Ok(None);
        }
        drop(folder);
        self.mirror.commit_tree(&tree, head, message).map(Some)
    }

    /// Resets the clone to `head` and gives it the files of `saved`, not committed.
    ///
    /// # Errors
    ///
    /// If Git fails. Then the caller has to reset the clone.
    pub fn restore_edits(
        &self,
        head: &CommitId,
        saved: &CommitId,
        scratch: &Scratch,
    ) -> Result<(), GitError> {
        self.reset(head)?;
        let folder = scratch.temp_folder("hstack-index-")?;
        let index = folder.path().join("index");
        let call = || {
            self.git()
                .on_files(self.path, self.mirror.path())
                .env("GIT_INDEX_FILE", &index)
        };
        // The index has to name the files of `head`, so that Git removes the deleted ones.
        call().checked(args!["read-tree", head.as_str()])?;
        call()
            .limit(LONG_LIMIT)
            .checked(args!["read-tree", "--reset", "-u", saved.as_str()])?;
        Ok(())
    }
}

/// Whether Git left a file out. It says so and still ends with 0.
fn says_left_out(stderr: &str) -> bool {
    let is_complaint =
        |line: &str| line.starts_with("error: ") || line.starts_with("Ignoring path ");
    stderr.split('\n').any(is_complaint)
        || stderr.contains("could not open directory")
        || stderr.contains("Permission denied")
}
