//! Edits of a stopped builder that cannot be saved, or may not come back.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::engine::run::tests::rig::{APP, BAD, File, GOOD, HALF, Rig, SECRET};
use crate::engine::run::tests::workers::{Builder, Edit, Verifier, edit};
use crate::git::testing::{files_in, git, write};
use crate::os::testing::set_mode;
use crate::types::{BuilderEnd, GateName, RunRecord, RunState};

const NEW: File = ("src/deep/new.txt", "new\n");
const MORE: File = ("src/more.txt", "more\n");
const SECTION: &str = "## Unfinished edits";

type Files = BTreeMap<PathBuf, (&'static str, Vec<u8>)>;

/// A builder that hits its usage limit after these edits, once `act` has changed its folder too.
fn stops_after(files: &[File], act: impl Fn(&Path) + 'static) -> Builder<'static> {
    let stop = stop(files);
    Builder::new().acts(move |request| {
        act(request.cwd);
        Ok(stop.make(request))
    })
}

fn stops(files: &[File]) -> Builder<'static> {
    Builder::new().edits(stop(files))
}

fn stop(files: &[File]) -> Edit {
    edit(files).ends(BuilderEnd::QuotaExhausted)
}

impl Rig {
    fn stopped(&self, builder: &Builder<'_>) -> RunRecord {
        let run = self.run(builder, &Verifier::new());
        self.assert_stopped(&run);
        run
    }

    fn stopped_again(&self, run: &RunRecord, builder: &Builder<'_>) {
        let run = self.resume(&run.run_id, builder, &Verifier::new());
        self.assert_stopped(&run.unwrap());
    }

    fn assert_stopped(&self, run: &RunRecord) {
        assert_eq!(run.state, RunState::BlockedBuilderQuota);
        let reason = run.block_reason.as_deref();
        assert_eq!(reason, Some("builder blocked: stub builder blocked"));
    }

    /// Goes on with a builder that finishes the work. Gives the files that it found, and its brief.
    fn finished(&self, run: &RunRecord, last: Edit) -> (Files, String) {
        let found = std::cell::RefCell::default();
        let builder = Builder::new().acts(|request| {
            *found.borrow_mut() = files_in(request.cwd);
            Ok(last.make(request))
        });
        let run = self
            .resume(&run.run_id, &builder, &Verifier::passes())
            .unwrap();
        assert_eq!((run.state, run.block_reason), (RunState::Verified, None));
        let brief = builder.briefs().remove(0);
        drop(builder);
        (found.into_inner(), brief)
    }

    /// The next builder finds the files of the base, and nothing tells it of other ones.
    fn assert_starts_clean(&self, run: &RunRecord) {
        let base = git(&self.mirror(), &["rev-parse", run.base_sha.as_str()]);
        assert_eq!(base, git(&self.upstream(), &["rev-parse", "HEAD"]));
        let (files, brief) = self.finished(run, edit(&[GOOD]));
        assert_eq!(files, files_in(&self.upstream()));
        assert!(!brief.contains(SECTION), "{brief}");
    }

    /// Whether each save, and each return, worked.
    fn saves(&self, run: &RunRecord) -> Vec<Value> {
        let details = self.details(run, GateName::UnfinishedWork).into_iter();
        details.map(|mut detail| detail["passed"].take()).collect()
    }

    /// Protects one more folder, which the edits of the stopped builder are in.
    fn protect_deep(&self) {
        let path = self.home.repo_config(&"widgets".parse().unwrap());
        let config = fs::read_to_string(&path).unwrap();
        let more = config.replace(r#"["config/**"]"#, r#"["config/**", "src/deep/**"]"#);
        assert_ne!(config, more);
        fs::write(path, more).unwrap();
    }
}

#[test]
fn an_attempt_that_took_everything_back_leaves_a_clean_start() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.stopped(&stops(&[NEW]));
    let undoes = Builder::new().edits(stop(&[]).deletes(NEW.0));
    rig.stopped_again(&run, &undoes);
    assert_eq!(rig.saves(&run), [true, true, true]);
    rig.assert_starts_clean(&run);
}

/// Git cannot read the file, and it takes a folder with a repository of its own for a submodule.
#[test]
fn edits_that_cannot_be_saved_leave_the_stop_and_the_earlier_save() {
    let Some(rig) = Rig::new() else { return };
    let locked = |folder: &Path| {
        write(folder, "src/locked.txt", "x\n");
        set_mode(&folder.join("src/locked.txt"), 0);
    };
    let own_repository = |folder: &Path| {
        git(folder, &["init", "-q", "src/nested"]);
        write(folder, "src/nested/file.txt", "nested\n");
    };
    let spoils: [fn(&Path); 2] = [locked, own_repository];
    for spoil in spoils {
        let run = rig.stopped(&stops_after(&[HALF], spoil));
        assert_eq!(rig.saves(&run), [false]);
        rig.assert_starts_clean(&run);

        let run = rig.stopped(&stops(&[HALF, NEW]));
        rig.stopped_again(&run, &stops_after(&[MORE], spoil));
        assert_eq!(rig.saves(&run), [true, true, false]);
        let (files, brief) = rig.finished(&run, edit(&[GOOD]));
        let mut expected = files_in(&rig.upstream());
        for (path, text) in [HALF, NEW] {
            expected.insert(path.into(), ("file", text.into()));
        }
        assert_eq!(files, expected);
        assert!(brief.contains(SECTION), "{brief}");
    }
}

#[test]
fn a_folder_that_git_cannot_read_is_not_left_out_silently() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.stopped(&stops_after(&[GOOD], |folder| {
        write(folder, "closed/file.txt", "closed\n");
        set_mode(&folder.join("closed"), 0);
    }));
    set_mode(&Path::new(&run.clone_path).join("closed"), 0o700);
    assert_eq!(rig.saves(&run), [false]);
}

/// The edits go into the next commit, so the rules of that day count.
#[test]
fn the_diff_gate_of_saved_edits_reads_the_repo_config_of_the_resume() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.stopped(&stops(&[HALF, NEW]));
    rig.protect_deep();
    rig.assert_starts_clean(&run);
    assert_eq!(rig.saves(&run), [true, false]);
}

/// The commit of the first round has the file that is protected now. The saved edits do not.
#[test]
fn the_diff_gate_of_saved_edits_checks_the_commits_of_earlier_rounds_too() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().edits(edit(&[BAD, NEW])).edits(stop(&[MORE]));
    let run = rig.stopped(&builder);
    rig.protect_deep();
    let builder = Builder::new().acts(|request| {
        let mut expected = files_in(&rig.upstream());
        for (path, text) in [BAD, NEW] {
            expected.insert(path.into(), ("file", text.into()));
        }
        assert_eq!(files_in(request.cwd), expected);
        let head = git(request.cwd, &["rev-parse", "HEAD"]);
        assert_eq!(Some(head), run.head_sha.as_ref().map(ToString::to_string));
        assert!(!request.brief.contains(SECTION), "{}", request.brief);
        Ok(edit(&[GOOD]).deletes(NEW.0).make(request))
    });
    let resumed = rig
        .resume(&run.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!(resumed.state, RunState::Verified);
    assert_eq!(rig.saves(&run), [true, false]);
}

#[test]
fn a_secret_in_a_forbidden_file_name_stays_hidden() {
    let Some(rig) = Rig::new() else { return };
    let named = |folder: &Path| write(folder, &format!("config/{SECRET}.yml"), "x\n");
    let run = rig.stopped(&stops_after(&[HALF], named));
    let (files, brief) = rig.finished(&run, edit(&[GOOD]));
    assert_eq!(files, files_in(&rig.upstream()));
    assert_eq!(rig.saves(&run), [true, false]);
    let detail = rig.details(&run, GateName::UnfinishedWork).pop().unwrap();
    let summary = detail["summary"].as_str().unwrap();
    assert!(summary.contains("config/[REDACTED]"), "{summary}");
    let events = serde_json::to_string(&rig.details(&run, GateName::UnfinishedWork)).unwrap();
    for text in [&brief, &events, &rig.draft(&run).unwrap()] {
        assert!(!text.contains(SECRET), "{text}");
    }
    assert_eq!(rig.traces(SECRET), Vec::<PathBuf>::new());
}

/// The commit with the edits is on no branch, so a new mirror does not have it.
#[test]
fn a_mirror_that_was_made_again_does_not_stop_the_resume() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.stopped(&stops(&[HALF, NEW]));
    fs::remove_dir_all(rig.mirror()).unwrap();
    rig.make_mirror();
    rig.assert_starts_clean(&run);
    assert_eq!(rig.saves(&run), [true, false]);
}

#[test]
fn edits_that_come_back_only_in_part_are_taken_away_again() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.stopped(&stops(&[HALF, NEW, ("src/zz.txt", "the last file\n")]));
    let saved = rig.details(&run, GateName::UnfinishedWork).remove(0);
    let file = format!("{}:src/zz.txt", saved["commit"].as_str().unwrap());
    let blob = rig.git(&["rev-parse", &file]);
    let (folder, name) = blob.split_at(2);
    fs::remove_file(rig.mirror().join("objects").join(folder).join(name)).unwrap();
    rig.assert_starts_clean(&run);
    assert_eq!(rig.saves(&run), [true, false]);
}

/// The other tests here would pass too if nothing ever came back.
#[test]
fn edits_that_were_saved_come_back() {
    let Some(rig) = Rig::new() else { return };
    let run = rig.stopped(&stops(&[HALF, NEW]));
    let (files, brief) = rig.finished(&run, edit(&[GOOD]));
    assert_eq!(files[Path::new(APP)].1, HALF.1.as_bytes());
    assert_eq!(files[Path::new(NEW.0)].1, NEW.1.as_bytes());
    assert!(
        brief.contains("- `src/app.txt`\n- `src/deep/new.txt`\n"),
        "{brief}"
    );
    assert_eq!(rig.saves(&run), [true, true]);
}
