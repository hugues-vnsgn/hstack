use std::collections::HashSet;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, process};

use uuid::Uuid;

use crate::git::call::{Answer, Call, LONG_LIMIT, args, hide, tail};
use crate::git::deps::{DepsCache, copy_tree, node_modules_of};
use crate::git::{
    DiffEntry, ForgeRemote, Git, GitError, check_absolute, check_free, check_message,
    check_own_repository, commit_id, create_parent, parse_name_status, refused,
};
use crate::os::fs::{FsError, remove_folder};
use crate::pystr::{lines, repr, strip};
use crate::scratch::Scratch;
use crate::types::{CommitId, HstackHome, RepoConfig, RepoPath};

/// hStack's own bare copy of a repository, `mirrors/<repo_id>.git` in the hStack home.
///
/// Every commit of a run passes through it, and only hStack writes to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mirror {
    pub(super) path: PathBuf,
    pub(super) git: Git,
}

/// What the format commands changed, once it is in the mirror.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    /// The commit with the new files, on no branch. `None` if none of the change's files changed.
    pub commit: Option<CommitId>,
    /// The files in that commit.
    pub files: Vec<RepoPath>,
    /// What else changed, so it is not in the commit.
    pub left_out: Vec<RepoPath>,
}

impl Mirror {
    /// The mirror of a repo that a run has used before. Checks nothing.
    pub fn at(home: &HstackHome, repo: &RepoConfig) -> Self {
        Self {
            path: home.mirror(&repo.repo_id),
            git: Git::new(&repo.toolchain_path),
        }
    }

    /// Makes the mirror if it is missing, and gives it the `origin` that the owner's checkout has
    /// now. A new one starts with the objects of that checkout, so the first fetch is small.
    ///
    /// # Errors
    ///
    /// If something else has that name.
    pub fn ensure(home: &HstackHome, repo: &RepoConfig) -> Result<Self, GitError> {
        let mirror = Self::at(home, repo);
        let url = mirror.git.origin_url(&repo.repo_path)?;
        if !mirror.path.exists() {
            mirror.create(&url, &repo.repo_path)?;
        }
        let is_bare = mirror.path.join("HEAD").is_file()
            && !mirror.path.join(".git").exists()
            && mirror
                .call()
                .checked(args!["rev-parse", "--is-bare-repository"])?
                .value()
                == "true";
        if !is_bare {
            let path = mirror.path.display();
            return refused(format!("{path} exists but is not a bare git repository"));
        }
        mirror.configure(&mirror.path, &url)?;
        Ok(mirror)
    }

    /// Makes the mirror under another name first, so that nobody ever sees half of one.
    fn create(&self, url: &str, seed: &Path) -> Result<(), GitError> {
        create_parent(&self.path)?;
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let id = Uuid::new_v4().simple();
        let staging = format!(".init-{name}-{}-{id}", process::id());
        let staging = self.path.with_file_name(staging);
        let made = self.fill(&staging, url, seed).and_then(|()| {
            let Err(error) = fs::rename(&staging, &self.path) else {
                return Ok(());
            };
            let taken = [ErrorKind::AlreadyExists, ErrorKind::DirectoryNotEmpty];
            // Another hStack was quicker.
            if taken.contains(&error.kind()) && self.path.is_dir() {
                return Ok(());
            }
            let path = self.path.display();
            let error = FsError::new(&staging, error);
            let to = repr(&self.path.to_string_lossy());
            refused(format!("cannot create mirror {path}: {error} -> {to}"))
        });
        remove_folder(&staging);
        made
    }

    fn fill(&self, staging: &Path, url: &str, seed: &Path) -> Result<(), GitError> {
        self.git
            .call()
            .checked(args!["init", "-q", "--bare", "--", staging])?;
        self.configure(staging, url)?;
        let branches = "+refs/heads/*:refs/hstack-seed/heads/*";
        // Without these objects the first fetch only takes longer.
        self.git.in_bare(staging).limit(LONG_LIMIT).run(args![
            "fetch",
            "-q",
            "--no-tags",
            "--",
            seed,
            branches
        ])?;
        Ok(())
    }

    fn configure(&self, repo: &Path, url: &str) -> Result<(), GitError> {
        for (key, value) in [
            ("remote.origin.url", url),
            ("uploadpack.allowAnySHA1InWant", "true"),
            ("gc.auto", "0"),
        ] {
            self.git
                .in_bare(repo)
                .checked(args!["config", key, value])?;
        }
        Ok(())
    }

    pub(super) fn call(&self) -> Call<'_> {
        self.git.in_bare(&self.path)
    }

    /// Makes the mirror ready as [`Mirror::ensure`] does, and fetches the newest commit of a branch
    /// from GitHub.
    ///
    /// # Errors
    ///
    /// If the name is no branch name, and if GitHub gives no such branch.
    pub fn fetch_base(
        home: &HstackHome,
        repo: &RepoConfig,
        branch: &str,
        remote: &ForgeRemote,
    ) -> Result<(Self, CommitId), GitError> {
        Git::new(&repo.toolchain_path).check_branch(branch)?;
        let mirror = Self::ensure(home, repo)?;
        let known = format!("refs/remotes/origin/{branch}");
        let refspec = format!("+refs/heads/{branch}:{known}");
        mirror
            .call()
            .login(&remote.token)
            .limit(LONG_LIMIT)
            .checked(args![
                "fetch",
                "-q",
                "--no-tags",
                "--",
                &remote.url,
                refspec
            ])?;
        let fetched = mirror.call().checked(&commit_of(&known))?;
        let base = commit_id(&fetched.value(), None)?;
        Ok((mirror, base))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn git(&self) -> &Git {
        &self.git
    }

    /// The address of its `origin`.
    ///
    /// # Errors
    ///
    /// As [`Git::origin_url`].
    pub fn origin_url(&self) -> Result<String, GitError> {
        self.git.origin_url(&self.path)
    }

    /// The commit of a branch in the mirror.
    ///
    /// # Errors
    ///
    /// If the mirror has no such branch.
    pub fn branch(&self, name: &str) -> Result<CommitId, GitError> {
        self.git.check_branch(name)?;
        let found = self.call().run(&commit_of(&format!("refs/heads/{name}")))?;
        if found.code != 0 {
            let path = self.path.display();
            return refused(format!("{path} has no branch {}", repr(name)));
        }
        commit_id(&found.value(), None)
    }

    /// Sets a branch of the mirror to a commit, or deletes it. A missing one is as good as deleted.
    ///
    /// # Errors
    ///
    /// If the mirror does not have the commit.
    pub fn set_branch(&self, name: &str, commit: Option<&CommitId>) -> Result<(), GitError> {
        self.git.check_branch(name)?;
        let branch = format!("refs/heads/{name}");
        match commit {
            Some(commit) => {
                self.call()
                    .checked(args!["update-ref", branch, commit.as_str()])?;
            }
            None => {
                self.call().run(args!["update-ref", "-d", branch])?;
            }
        }
        Ok(())
    }

    /// Asks GitHub for the commit of a branch. `None` if it has no such branch.
    ///
    /// # Errors
    ///
    /// If GitHub does not answer. Then nobody knows whether a push arrived.
    pub fn remote_branch(
        &self,
        name: &str,
        remote: &ForgeRemote,
    ) -> Result<Option<CommitId>, GitError> {
        self.git.check_branch(name)?;
        check_url(remote)?;
        let branch = format!("refs/heads/{name}");
        let said = self.call().login(&remote.token).checked(args![
            "ls-remote",
            "--heads",
            "--",
            &remote.url,
            &branch
        ])?;
        let said = said.text();
        let mut found = Vec::new();
        for line in lines(&said) {
            if strip(line).is_empty() {
                continue;
            }
            let Some((commit, name)) = line
                .split_once('\t')
                .filter(|(_, name)| !name.contains('\t'))
            else {
                let line = tail(line, Some(&remote.token));
                return refused(format!("unexpected git ls-remote output: {line}"));
            };
            // Git also gives a branch whose name only ends with this one.
            if name == branch {
                found.push(commit_id(commit, Some(&remote.token))?);
            }
        }
        if found.len() > 1 {
            let count = found.len();
            return refused(format!("git ls-remote returned {count} refs for {branch}"));
        }
        Ok(found.pop())
    }

    /// Pushes one commit to a branch on GitHub, never with force.
    ///
    /// # Errors
    ///
    /// [`GitError::PushUnknown`] if Git ended without an answer about the commit. Then only
    /// [`Mirror::remote_branch`] can tell. After every other error but a stop, the branch on
    /// GitHub is as it was.
    pub fn push(
        &self,
        commit: &CommitId,
        branch: &str,
        remote: &ForgeRemote,
    ) -> Result<(), GitError> {
        self.push_within(LONG_LIMIT, commit, branch, remote)
    }

    pub(super) fn push_within(
        &self,
        limit: Duration,
        commit: &CommitId,
        branch: &str,
        remote: &ForgeRemote,
    ) -> Result<(), GitError> {
        self.git.check_branch(branch)?;
        check_url(remote)?;
        let refspec = format!("{commit}:refs/heads/{branch}");
        let args = args![
            "push",
            "--porcelain",
            "--no-verify",
            "--",
            &remote.url,
            refspec
        ];
        let push = self.call().login(&remote.token).limit(limit);
        match push.run(args) {
            Ok(answer) if answer.code == 0 => Ok(()),
            Ok(answer) if says_refused(&answer) => Err(push.failed(args, &answer)),
            Ok(answer) => Err(GitError::PushUnknown(push.failed(args, &answer).into())),
            Err(error @ GitError::TimedOut { .. }) => Err(GitError::PushUnknown(error.into())),
            Err(error) => Err(error),
        }
    }

    /// The whole diff between two commits as text, with U+FFFD for each byte that is no UTF-8.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both.
    pub fn diff(&self, base: &CommitId, head: &CommitId) -> Result<String, GitError> {
        let range = format!("{base}..{head}");
        let diff = self.call().checked(args![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "-M",
            range,
            "--"
        ])?;
        Ok(diff.text())
    }

    /// The files that differ between two commits. A renamed file is a deleted and a new one.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both.
    pub fn changed_files(
        &self,
        old: &CommitId,
        new: &CommitId,
    ) -> Result<Vec<DiffEntry>, GitError> {
        let diff = self.call().checked(args![
            "diff-tree",
            "-r",
            "--name-status",
            "--no-renames",
            "-z",
            old.as_str(),
            new.as_str()
        ])?;
        parse_name_status(&diff.stdout)
    }

    /// The files that differ between two commits, for the rules on a change. Git finds renamed
    /// files.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both.
    pub fn changes(&self, base: &CommitId, head: &CommitId) -> Result<Vec<DiffEntry>, GitError> {
        let range = format!("{base}..{head}");
        let diff = self
            .call()
            .checked(args!["diff", "--name-status", "-M", "-z", range, "--"])?;
        parse_name_status(&diff.stdout)
    }

    /// Every file of a commit.
    ///
    /// # Errors
    ///
    /// If the mirror does not have the commit.
    pub fn files(&self, commit: &CommitId) -> Result<Vec<RepoPath>, GitError> {
        let list = args!["ls-tree", "-r", "--name-only", "-z", commit.as_str()];
        let listed = self.call().checked(list)?;
        Ok(paths_in(&listed.stdout).collect())
    }

    /// The symbolic links among the files of a commit.
    ///
    /// # Errors
    ///
    /// If the mirror does not have the commit.
    pub fn links(&self, commit: &CommitId) -> Result<HashSet<RepoPath>, GitError> {
        const LINK: &[u8] = b"120000 ";
        let list = args!["ls-tree", "-r", "-z", commit.as_str()];
        let listed = self.call().checked(list)?;
        // An entry is `<mode> <type> <hash>`, a tab and the path.
        let entries = listed.stdout.split(|byte| *byte == 0);
        let links = entries.filter(|entry| entry.starts_with(LINK));
        let paths = links.filter_map(|entry| entry.splitn(2, |byte| *byte == b'\t').nth(1));
        Ok(paths.map(RepoPath::new).collect())
    }

    /// What a file holds in a commit. `None` if Git gives no such file, for whatever reason, and for
    /// a name that is no UTF-8, because not every system can hand such a name to Git.
    ///
    /// # Errors
    ///
    /// If Git cannot start.
    pub fn file(&self, commit: &CommitId, path: &RepoPath) -> Result<Option<Vec<u8>>, GitError> {
        let Ok(path) = std::str::from_utf8(path.as_bytes()) else {
            return Ok(None);
        };
        let shown = self.call().run(args!["show", format!("{commit}:{path}")])?;
        Ok((shown.code == 0).then_some(shown.stdout))
    }

    /// The messages of all commits after `base` up to `head`, the newest first.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both.
    pub fn commit_messages(&self, base: &CommitId, head: &CommitId) -> Result<String, GitError> {
        let range = format!("{base}..{head}");
        let log = self
            .call()
            .checked(args!["log", "--format=%B", range, "--"])?;
        Ok(log.text())
    }

    /// Whether the mirror has the commit. Git may have deleted one that is on no branch.
    ///
    /// # Errors
    ///
    /// If Git cannot start.
    pub fn has_commit(&self, commit: &CommitId) -> Result<bool, GitError> {
        let object = format!("{commit}^{{commit}}");
        let found = self.call().run(args!["cat-file", "-e", object])?;
        Ok(found.code == 0)
    }

    /// Makes a commit from what the format commands did in a checkout of `head`.
    ///
    /// Only an edited file that stands in `allowed` goes into the commit. What was deleted or is
    /// new is left out, and so is a file that the change does not touch.
    ///
    /// # Errors
    ///
    /// If Git fails, and if the message would name a second author.
    pub fn commit_formatted(
        &self,
        checkout: &Path,
        head: &CommitId,
        allowed: &[RepoPath],
        message: &str,
        scratch: &Scratch,
    ) -> Result<Formatted, GitError> {
        check_message(message)?;
        let folder = scratch.temp_folder("hstack-index-")?;
        let index = folder.path().join("index");
        // The formatter could write to the checkout's own .git.
        let call = || {
            self.git
                .on_files(checkout, &self.path)
                .env("GIT_INDEX_FILE", &index)
        };
        call().checked(args!["read-tree", head.as_str()])?;
        // Without `dirty`, Git runs `git status` in a submodule, with the config that it has there.
        let edits = call().checked(args![
            "diff",
            "--name-status",
            "--no-renames",
            "--ignore-submodules=dirty",
            "-z"
        ])?;
        let new = call().checked(args![
            "ls-files",
            "--others",
            "--exclude-standard",
            "--directory",
            "-z"
        ])?;
        // As text, because the names in `files` go into an argument. So a name that is no UTF-8
        // stands in `left_out`, as in 0.3.1.
        let edits = parse_name_status(edits.text().as_bytes())?;
        let allowed: HashSet<&RepoPath> = allowed.iter().collect();
        let (mut files, mut left_out) = (vec![], vec![]);
        for edit in edits {
            let is_kept = edit.status == "M" && allowed.contains(&edit.path);
            let list = if is_kept { &mut files } else { &mut left_out };
            list.push(edit.path);
        }
        left_out.extend(paths_in(new.text().as_bytes()));
        if files.is_empty() {
            return Ok(Formatted {
                commit: None,
                files,
                left_out,
            });
        }
        let mut stage = args!["update-index", "--"].to_vec();
        stage.extend(files.iter().map(|path| path.to_text().into_owned().into()));
        call().checked(&stage)?;
        let tree = call().checked(args!["write-tree"])?.value();
        drop(folder);
        Ok(Formatted {
            commit: Some(self.commit_tree(&tree, head, message)?),
            files,
            left_out,
        })
    }

    /// Makes a commit on top of `head` that has the files of `base` again. It is on no branch.
    ///
    /// # Errors
    ///
    /// If the mirror does not have both, and if the message would name a second author.
    pub fn take_back(
        &self,
        base: &CommitId,
        head: &CommitId,
        message: &str,
    ) -> Result<CommitId, GitError> {
        check_message(message)?;
        self.commit_tree(&format!("{base}^{{tree}}"), head, message)
    }

    /// Makes a commit that is on no branch.
    pub(super) fn commit_tree(
        &self,
        tree: &str,
        parent: &CommitId,
        message: &str,
    ) -> Result<CommitId, GitError> {
        let made = self.call().by_hstack().checked(args![
            "commit-tree",
            tree,
            "-p",
            parent.as_str(),
            "-m",
            message
        ])?;
        commit_id(&made.value(), None)
    }

    /// Makes a checkout of one commit without its history in a folder that does not exist yet.
    ///
    /// With `deps` it gets a copy of each `node_modules` that the cache holds for the lockfiles.
    ///
    /// # Errors
    ///
    /// If the folder exists, and if the commit has something of its own where a copy must go. Then
    /// it leaves no folder behind.
    pub fn checkout(
        &self,
        commit: &CommitId,
        folder: &Path,
        deps: Option<(&DepsCache, &[String])>,
    ) -> Result<(), GitError> {
        check_absolute(folder, "dest_dir")?;
        check_free(folder, "Tier-1 checkout")?;
        let mut copies = Vec::new();
        if let Some((cache, lockfiles)) = deps {
            cache.check_ready()?;
            for modules in node_modules_of(lockfiles) {
                copies.push((cache.modules(&modules)?, folder.join(modules)));
            }
        }
        create_parent(folder)?;
        let made = self.checkout_alone(commit, folder).and_then(|()| {
            copies
                .iter()
                .try_for_each(|(from, to)| copy_into_checkout(from, to))
        });
        if made.is_err() {
            remove_folder(folder);
        }
        made
    }

    /// Makes a checkout of one commit without its history.
    pub(super) fn checkout_alone(&self, commit: &CommitId, folder: &Path) -> Result<(), GitError> {
        self.git.call().checked(args!["init", "-q", "--", folder])?;
        let call = || self.git.in_checkout(folder);
        call().limit(LONG_LIMIT).checked(args![
            "fetch",
            "-q",
            "--depth",
            "1",
            "--no-tags",
            "--",
            &self.path,
            commit.as_str()
        ])?;
        call().checked(args!["checkout", "-q", "--detach", "FETCH_HEAD"])?;
        check_own_repository(folder)?;
        let shown = folder.display();
        if self.git.head_of(folder)? != *commit {
            return refused(format!("{shown} HEAD is not {commit}"));
        }
        let count = call()
            .checked(args!["rev-list", "--count", "HEAD"])?
            .value();
        let kind = call().checked(args!["cat-file", "-t", "HEAD"])?.value();
        if (count.as_str(), kind.as_str()) != ("1", "commit") {
            return refused(format!(
                "{shown} is not a depth-1 clone of {commit} (count={count}, type={kind})"
            ));
        }
        Ok(())
    }
}

/// Asks for the commit that a reference leads to.
pub(super) fn commit_of(reference: &str) -> [OsString; 4] {
    let commit = format!("{reference}^{{commit}}");
    ["rev-parse", "--verify", "--end-of-options", &commit].map(OsString::from)
}

/// The paths in a list in which each one ends with a NUL.
pub(super) fn paths_in(list: &[u8]) -> impl Iterator<Item = RepoPath> {
    list.split_inclusive(|byte| *byte == 0)
        .filter_map(|path| path.strip_suffix(b"\0"))
        .map(RepoPath::new)
}

/// Git would read such an address as an option.
fn check_url(remote: &ForgeRemote) -> Result<(), GitError> {
    if remote.url.starts_with('-') {
        let url = hide(&repr(&remote.url), Some(&remote.token));
        return refused(format!("remote url {url} must not start with '-'"));
    }
    Ok(())
}

/// Whether Git reports that the branch on GitHub stays as it is. If the answer of GitHub gets lost,
/// Git ends with the same code 1 but without such a line, and the commit may have arrived.
fn says_refused(push: &Answer) -> bool {
    let is_refusal =
        |why: &str| why.starts_with("[rejected]") || why.starts_with("[remote rejected]");
    push.text().lines().any(|line| {
        let fields: Vec<&str> = line.split('\t').collect();
        matches!(fields[..], ["!", _, why, ..] if is_refusal(why))
    })
}

/// Copies a cached `node_modules` to a place where the commit has at most an empty folder.
fn copy_into_checkout(from: &Path, to: &Path) -> Result<(), GitError> {
    let shown = to.display();
    match fs::symlink_metadata(to) {
        Ok(known) if !known.is_dir() => {
            return refused(format!(
                "{shown} exists in the checkout and is not a directory"
            ));
        }
        Ok(_) if fs::remove_dir(to).is_err() => {
            return refused(format!(
                "{shown} already exists in the checkout and is not empty"
            ));
        }
        _ => {}
    }
    copy_tree(from, to)
}
