use std::path::{Path, PathBuf};

use crate::types::{RunId, Slug};

/// The hStack home, `~/.hstack` by default, and where each thing in it lies.
///
/// The names are part of 0.3.1's disk format, so both programs can use one home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HstackHome(PathBuf);

impl HstackHome {
    /// `root` is absolute and names no link, because the caller has resolved it.
    pub fn new(root: PathBuf) -> Self {
        Self(root)
    }

    pub fn root(&self) -> &Path {
        &self.0
    }

    pub fn ledger(&self) -> PathBuf {
        self.0.join("ledger.db")
    }

    pub fn locks(&self) -> PathBuf {
        self.0.join("locks")
    }

    pub fn repo_configs(&self) -> PathBuf {
        self.0.join("repos")
    }

    pub fn repo_config(&self, repo_id: &Slug) -> PathBuf {
        self.repo_configs().join(format!("{repo_id}.toml"))
    }

    /// hStack's own copy of the repository, which no worker can reach.
    pub fn mirror(&self, repo_id: &Slug) -> PathBuf {
        self.0.join("mirrors").join(format!("{repo_id}.git"))
    }

    pub fn holdout_set(&self, repo_id: &Slug, name: &Slug) -> PathBuf {
        self.0
            .join("holdouts")
            .join(repo_id.as_str())
            .join(name.as_str())
    }

    /// Where `hstack ingest` writes the specs of a repo.
    pub fn specs(&self, repo_id: &Slug) -> PathBuf {
        self.0.join("specs").join(repo_id.as_str())
    }

    /// The clone in which the builder of a run works.
    pub fn worker_clone(&self, run_id: &RunId) -> PathBuf {
        self.0.join("work").join(run_id.as_str())
    }

    pub fn runs(&self) -> PathBuf {
        self.0.join("runs")
    }

    /// The evidence of a run: its attempts, its draft and what it left behind.
    pub fn run(&self, run_id: &RunId) -> PathBuf {
        self.runs().join(run_id.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_lies_where_0_3_1_puts_it() {
        let home = HstackHome::new("/h".into());
        let (repo, set): (Slug, Slug) = ("widgets".parse().unwrap(), "greets".parse().unwrap());
        let run: RunId = "run0001".parse().unwrap();
        for (path, expected) in [
            (home.root().to_owned(), "/h"),
            (home.ledger(), "/h/ledger.db"),
            (home.locks(), "/h/locks"),
            (home.repo_config(&repo), "/h/repos/widgets.toml"),
            (home.mirror(&repo), "/h/mirrors/widgets.git"),
            (home.holdout_set(&repo, &set), "/h/holdouts/widgets/greets"),
            (home.specs(&repo), "/h/specs/widgets"),
            (home.worker_clone(&run), "/h/work/run0001"),
            (home.run(&run), "/h/runs/run0001"),
        ] {
            assert_eq!(path, PathBuf::from(expected));
        }
    }
}
