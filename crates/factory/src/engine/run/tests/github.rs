//! A `gh`, and a `git` for the calls to GitHub, which keep a copy of the ledger at each call. So a
//! test sees what a kill at that moment would leave.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::engine::run::tests::rig::{PR_URL, Rig, TOKEN};
use crate::git::testing::{git, system_program};
use crate::store::Ledger;
use crate::types::{CommitId, EventRecord, HstackHome, RunId, RunRecord};

/// `pr.json` is the pull request of the repository, as `gh` shows it. `forks.json` holds what forks
/// asked for with a branch of the same name.
const GH: &str = r#"
case "$1 $2" in
  'auth token') test "$*" = 'auth token --user octo' && echo "$token"; exit;;
esac
test "$GH_TOKEN" = "$token" || { echo "wrong token" >&2; exit 4; }
. "$here/note"
for word; do case "$word" in --head=*) branch=${word#--head=};; --match-head-commit=*) commit=${word#*=};; esac; done
case "$1 $2" in
  'pr create')
    head=$("$git" --git-dir="$origin" rev-parse --verify -q "refs/heads/$branch") || { echo "no branch" >&2; exit 1; }
    printf '{"number": 42, "url": "%s", "state": "OPEN", "headRefOid": "%s", "baseRefName": "main", "isCrossRepository": false}' "$url" "$head" > "$here/pr.json"
    echo "$url";;
  'pr list')
    all=$(cat "$here/forks.json")
    if [ -e "$here/pr.json" ]; then all="$all${all:+, }$(cat "$here/pr.json")"; fi
    echo "[$all]";;
  'pr view') cat "$here/pr.json";;
  'pr checks') cat "$here/checks.json";;
  'pr merge')
    grep -q "OPEN.*$commit" "$here/pr.json" || { echo "not open at $commit" >&2; exit 1; }
    sed 's/OPEN/MERGED/' "$here/pr.json" > "$here/merged" && mv "$here/merged" "$here/pr.json";;
  *) exit 3;;
esac
"#;

const GIT: &str = r#"
case " $* " in
  *' push '*|*' ls-remote '*) . "$here/note";;
esac
"$git" "$@"
"#;

/// `trouble` can end the program before it does its work, or change how it ends.
const NOTE: &str = r#"
said="${0##*/} $*"
at=$(ls "$here/calls" | wc -l | tr -d ' ')
mkdir "$here/calls/$at"
printf '%s' "$said" > "$here/calls/$at/said"
cp "$ledger" "$here/calls/$at/ledger.db"
. "$here/trouble"
"#;

/// A call of `gh` or `git` to GitHub, and what the ledger said at that moment.
pub(super) struct Call {
    /// The words of the call without its options, such as `gh pr create`.
    pub(super) what: String,
    pub(super) said: String,
    pub(super) run: RunRecord,
    pub(super) last_event: EventRecord,
}

/// A pull request as `gh` shows it.
pub(super) fn pr(state: &str, head: &CommitId) -> Value {
    json!({
        "number": 42,
        "url": PR_URL,
        "state": state,
        "headRefOid": head,
        "baseRefName": "main",
        "isCrossRepository": false,
    })
}

impl Rig {
    fn github(&self) -> PathBuf {
        self.root.join("github")
    }

    pub(super) fn stand_in_for_github(&self) {
        let here = self.github();
        fs::create_dir_all(here.join("calls")).unwrap();
        fs::write(here.join("note"), NOTE).unwrap();
        self.trouble("");
        self.forks(&[]);
        self.checks(json!([{"name": "ci", "bucket": "pass"}]));
        let known = format!(
            "here='{}'\nledger='{}'\norigin='{}'\ngit='{}'\ntoken='{TOKEN}'\nurl='{PR_URL}'\n",
            here.display(),
            self.home.ledger().display(),
            self.root.join("origin.git").display(),
            system_program("git").display(),
        );
        self.tool("gh", &(known.clone() + GH));
        self.tool("git", &(known + GIT));
    }

    /// Shell lines that run in each call to GitHub once it is noted. `$said` holds the call.
    pub(super) fn trouble(&self, script: &str) {
        fs::write(self.github().join("trouble"), script).unwrap();
    }

    /// What `gh pr checks` answers.
    pub(super) fn checks(&self, checks: Value) {
        fs::write(self.github().join("checks.json"), checks.to_string()).unwrap();
    }

    /// Makes the pull request what people made of it on GitHub.
    pub(super) fn show_pr(&self, state: &str, head: &CommitId) {
        fs::write(self.github().join("pr.json"), pr(state, head).to_string()).unwrap();
    }

    /// Changes one thing that GitHub says about the pull request.
    pub(super) fn change_pr(&self, key: &str, value: Value) {
        let path = self.github().join("pr.json");
        let mut pr: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        pr[key] = value;
        fs::write(path, pr.to_string()).unwrap();
    }

    /// The pull requests that forks opened from a branch with the name of the run's.
    pub(super) fn forks(&self, forks: &[Value]) {
        let forks: Vec<_> = forks.iter().map(Value::to_string).collect();
        fs::write(self.github().join("forks.json"), forks.join(", ")).unwrap();
    }

    /// The state of the pull request on GitHub, if there is one.
    pub(super) fn pr_state(&self) -> Option<String> {
        let pr = fs::read(self.github().join("pr.json")).ok()?;
        let pr: Value = serde_json::from_slice(&pr).unwrap();
        pr["state"].as_str().map(str::to_owned)
    }

    /// The branches on GitHub and their commits.
    pub(super) fn branches(&self) -> Vec<String> {
        let format = "--format=%(refname:short) %(objectname)";
        let listed = git(
            &self.root.join("origin.git"),
            &["for-each-ref", format, "refs/heads/"],
        );
        listed.lines().map(str::to_owned).collect()
    }

    /// The calls since the last time that a test asked, for one run.
    pub(super) fn calls(&self, run_id: &RunId) -> Vec<Call> {
        let folder = self.github().join("calls");
        let count = fs::read_dir(&folder).unwrap().count();
        let calls = (0..count).map(|at| {
            let at = folder.join(at.to_string());
            let said = fs::read_to_string(at.join("said")).unwrap();
            let ledger = Ledger::read_only(HstackHome::new(at));
            let words = said.split(' ').filter(|word| {
                [
                    "gh",
                    "git",
                    "pr",
                    "create",
                    "list",
                    "view",
                    "checks",
                    "merge",
                    "push",
                    "ls-remote",
                ]
                .contains(word)
            });
            Call {
                what: words.collect::<Vec<_>>().join(" "),
                run: ledger.run(run_id).unwrap(),
                last_event: ledger.events(run_id).unwrap().pop().unwrap(),
                said,
            }
        });
        let calls = calls.collect();
        fs::remove_dir_all(&folder).unwrap();
        fs::create_dir(&folder).unwrap();
        calls
    }
}
