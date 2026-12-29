//! A feature begins with a design, from which its builder works.

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::drivers::read_design;
use crate::engine::design::section;
use crate::engine::run::tests::login::rig_with_renewal;
use crate::engine::run::tests::rig::{APP, BAD, GOOD, Item, Repo, Rig, ends_first_step};
use crate::engine::run::tests::workers::{Builder, Plan, Review, Verifier, a_design, edit, plan};
use crate::git::testing::{files_in, git, write};
use crate::rules::Rules;
use crate::types::{
    AttemptRole, BuilderEnd, DriverName, EventRecord, GateName, Language, Playbook, Progress,
    RunRecord, Step, Vendor, VerifierEnd,
};

use crate::types::RunState::{
    BaselineChecking, BlockedBaseline, BlockedBuilderQuota, BlockedCircuitBreaker,
    BlockedVerifierUnavailable, DiffGate, Executing, FailedWorker, Intake, Tier1Checking,
    Tier3Reviewing, Verified,
};

fn good() -> Builder<'static> {
    Builder::new().edits(edit(&[GOOD]))
}

/// A design that hStack does not accept. The words show again in the brief of the next try.
fn missing(name: &str) -> Plan {
    let mut design = a_design();
    design["files"][0] = json!({"path": name, "change": "edit", "why": "it must"});
    plan(&design)
}

/// What a builder reads of [`a_design`].
fn section_of_design() -> String {
    format!("\n\n{}\n\n", section(&read_design(&a_design()).unwrap()))
}

impl Rig {
    /// The folder names of all attempts, in the order in which they ran.
    fn all_folders(&self, run: &RunRecord) -> Vec<String> {
        let attempts = self.all_attempts(run).into_iter();
        attempts
            .map(|attempt| attempt.artifact_dir.rsplit('/').next().unwrap().to_owned())
            .collect()
    }
}

#[test]
fn a_feature_without_design_builds_without_a_design_worker() {
    let Some(rig) = Rig::new() else { return };
    let item = Item {
        design: false,
        ..Item::default()
    };
    let (builder, verifier) = (good(), Verifier::passes());
    let run = rig.try_run(&item, &builder, &verifier).unwrap();
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    assert_eq!(run.progress, Some(Progress::BuildFeature));
    assert_eq!(
        rig.path(&run),
        [
            Intake,
            BaselineChecking,
            Executing,
            DiffGate,
            Tier1Checking,
            Tier3Reviewing,
            Verified
        ]
    );
    assert_eq!(rig.all_folders(&run), ["builder-1", "verifier-1"]);
    assert!(builder.design_briefs().is_empty());
    assert!(rig.details(&run, GateName::Design).is_empty());
    assert!(
        !builder.briefs()[0].contains("## Design"),
        "{}",
        builder.briefs()[0]
    );
}

#[test]
fn resume_after_a_kill_without_design_starts_no_design_worker() {
    let Some(rig) = Rig::new() else { return };
    let item = Item {
        design: false,
        ..Item::default()
    };
    let done = rig.try_run(&item, &good(), &Verifier::passes()).unwrap();
    let events = rig.events(&done);
    let executing = events
        .iter()
        .position(|event| event.to_state == Some(Executing))
        .expect("the run entered the build");
    rig.cut(&done, executing + 1, 0);
    let builder = good();
    let run = rig
        .resume(&done.run_id, &builder, &Verifier::passes())
        .unwrap();
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    assert!(builder.design_briefs().is_empty());
    assert!(rig.details(&run, GateName::Design).is_empty());
    assert_eq!(rig.all_folders(&run), ["builder-1", "verifier-1"]);
    assert!(
        !builder.briefs()[0].contains("## Design"),
        "{}",
        builder.briefs()[0]
    );
}

#[test]
fn a_feature_starts_with_a_design_from_which_the_builder_works() {
    let Some(rig) = Rig::new() else { return };
    rig.push_upstream(("src/lib.rs", "\n"));
    let (builder, verifier) = (good(), Verifier::passes());
    let run = rig.run(&builder, &verifier);
    assert_eq!(run.state, Verified, "{:?}", run.block_reason);
    assert_eq!(
        (run.fix_rounds_used, &run.progress),
        (0, &Some(Progress::BuildFeature))
    );
    assert_eq!(
        rig.path(&run),
        [
            Intake,
            BaselineChecking,
            Executing,
            Executing,
            DiffGate,
            Tier1Checking,
            Tier3Reviewing,
            Verified
        ]
    );
    assert_eq!(
        rig.all_folders(&run),
        ["design-1", "builder-1", "verifier-1"]
    );
    let attempts = rig.all_attempts(&run);
    assert_eq!(
        (attempts[0].role, attempts[0].step, &attempts[0].head_sha),
        (AttemptRole::Builder, Some(Step::Design), &None)
    );
    assert_eq!(attempts[0].outcome.as_ref().unwrap().cost_usd, Some(0.5));

    let events = rig.events(&run);
    let accepted = events
        .iter()
        .position(|event| event.gate() == Some(GateName::Design));
    let accepted = accepted.unwrap();
    assert_eq!(events[accepted].head_sha.as_ref(), Some(&run.base_sha));
    assert_eq!(
        Value::from(events[accepted].detail.clone()),
        json!({
            "gate": "design",
            "passed": true,
            "summary": "The design plans 1 file and names 1 test.",
            "design": a_design(),
        })
    );
    // One write, so both have the same time.
    let moved = &events[accepted + 1];
    assert!(ends_first_step(moved));
    assert_eq!(moved.created_at, events[accepted].created_at);

    let asked = &builder.design_briefs()[0];
    let rules = Rules::for_step(Playbook::Feature, Step::Design, &[Language::Rust]).text();
    for part in [
        "# Design: Greet the whole world\n",
        "Users expect the whole world",
        &rules,
    ] {
        assert!(asked.contains(part), "{part}\n---\n{asked}");
    }
    assert!(!asked.contains("## Next try"));
    let (built, judged) = (&builder.briefs()[0], &verifier.briefs()[0]);
    assert!(built.contains(&section_of_design()), "{built}");
    assert!(
        !judged.contains("## Design") && !judged.contains("marker planned"),
        "{judged}"
    );
}

/// `claude` reads the files of the base, without their history. `agy` can open no file.
#[test]
fn the_worker_of_a_design_sees_the_base_and_never_the_clone() {
    let Some(rig) = Rig::new() else { return };
    let folder = rig.root.join("crates");
    fs::create_dir(&folder).unwrap();
    for (driver, vendor, model, other) in [
        (
            DriverName::Claude,
            Vendor::Anthropic,
            "claude-opus-5-5",
            (DriverName::Agy, Vendor::Google, "gemini-4-neon"),
        ),
        (
            DriverName::Agy,
            Vendor::Google,
            "gemini-4-neon",
            (DriverName::Claude, Vendor::Anthropic, "claude-opus-5-5"),
        ),
    ] {
        rig.configure(&Repo {
            builder: (driver, model),
            verifier: (other.0, other.2),
            read_only_dirs: vec![folder.clone()],
            ..Repo::default()
        });
        let found = RefCell::default();
        let builder = Builder::of(driver, vendor)
            .acts_in_design(|request| {
                *found.borrow_mut() = files_in(request.cwd);
                write(request.cwd, "src/surprise.txt", "surprise\n");
                Ok(plan(&a_design()).give(request))
            })
            .acts(|request| {
                assert_eq!(files_in(request.cwd), files_in(&rig.upstream()));
                Ok(edit(&[GOOD]).make(request))
            });
        let verifier = Verifier::of(other.0, other.1).says(Review::pass());
        let run = rig.run(&builder, &verifier);
        assert_eq!(run.state, Verified, "{:?}", run.block_reason);
        let asked = &builder.asked_to_design.borrow()[0];
        assert_ne!(asked.cwd, Path::new(&run.clone_path));
        assert!(!asked.cwd.exists());
        let names = "```text\n.gitignore\ncheck.sh\nconfig/settings.yml\npackage-lock.json\n";
        if driver == DriverName::Claude {
            assert_eq!(*found.borrow(), files_in(&rig.upstream()));
            assert_eq!(asked.read_only_dirs, std::slice::from_ref(&folder));
            assert!(asked.brief.contains("## Read-only folders"));
            assert!(!asked.brief.contains(names), "{}", asked.brief);
        } else {
            assert!(found.borrow().is_empty());
            assert!(asked.read_only_dirs.is_empty());
            assert!(asked.brief.contains(names), "{}", asked.brief);
        }
    }
}

#[test]
fn a_design_that_is_not_accepted_goes_back_for_a_fix_round() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new()
        .designs(missing("src/gone.txt"))
        .edits(edit(&[BAD]))
        .edits(edit(&[GOOD]));
    let verifier = Verifier::passes();
    let run = rig.run(&builder, &verifier);
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 2));
    let folders = [
        "design-1",
        "design-2",
        "builder-1",
        "builder-2",
        "verifier-1",
    ];
    assert_eq!(rig.all_folders(&run), folders);

    let gates = rig.details(&run, GateName::Design);
    let passed: Vec<_> = gates.iter().map(|gate| gate["passed"].clone()).collect();
    assert_eq!(passed, [false, true]);
    assert_eq!(gates[0].get("design"), None);
    let said = gates[0]["summary"].as_str().unwrap();
    assert!(said.contains("- `src/gone.txt` is to change, but the base does not have it."));
    let asked = builder.design_briefs();
    assert!(asked[1].ends_with(&format!("\n\n{said}\n")), "{}", asked[1]);

    let built = builder.briefs();
    // The build is a new step, so it does not hear of the rounds before it.
    assert!(!built[0].contains("## Fix round"), "{}", built[0]);
    assert!(built[1].contains("Tier 1 failed on `"), "{}", built[1]);
    assert!(
        built
            .iter()
            .all(|brief| brief.contains(&section_of_design()))
    );

    // A builder without a change is measured against the base, whatever the design cost.
    let builder = Builder::new()
        .designs(missing("src/gone.txt"))
        .edits(edit(&[]));
    let run = rig.run(&builder, &Verifier::new());
    assert_eq!((run.state, run.fix_rounds_used), (FailedWorker, 1));
    assert_eq!(run.block_reason.as_deref(), Some("builder left no diff"));
}

#[test]
fn without_a_fix_round_left_a_run_ends_in_the_step_design() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new()
        .designs(missing("src/1.txt"))
        // An answer in no form that hStack can read.
        .designs(plan(&json!("no design")))
        .designs(missing("src/3.txt"));
    let run = rig.run(&builder, &Verifier::new());
    assert_eq!((run.state, run.fix_rounds_used), (BlockedCircuitBreaker, 2));
    assert_eq!(
        run.block_reason.as_deref(),
        Some("Step design gave no usable design after 2 of 2 fix rounds")
    );
    assert_eq!(run.progress, Some(Progress::First(Playbook::Feature)));
    assert_eq!(rig.all_folders(&run), ["design-1", "design-2", "design-3"]);
    let gates = rig.details(&run, GateName::Design);
    assert!(gates.iter().all(|gate| gate["passed"] == false) && gates.len() == 3);
    assert!(gates[2]["summary"].as_str().unwrap().contains("src/3.txt"));
    let briefs = builder.design_briefs();
    assert!(briefs[2].contains("- stub builder done\n"), "{}", briefs[2]);
}

/// The gate that guards the keys of a `package.json` has to read the one at the base.
#[test]
fn a_design_is_held_against_the_files_of_the_base() {
    let Some(rig) = Rig::new() else { return };
    let with_package = |change: &str| {
        let mut design = a_design();
        design["files"][0] = json!({"path": "package.json", "change": change, "why": "it must"});
        plan(&design)
    };
    let builder = good()
        .designs(with_package("delete"))
        .designs(with_package("edit"));
    let run = rig.run(&builder, &Verifier::passes());
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 1));
    assert!(builder.design_briefs()[1].contains("package.json key 'scripts' changed"));
}

/// The worker did nothing wrong, so it loses no fix round.
#[test]
fn a_fault_of_git_while_a_design_is_checked_is_no_fault_of_the_design() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new().acts_in_design(|request| {
        let mut design = a_design();
        design["files"][0] = json!({"path": "package.json", "change": "edit", "why": "it must"});
        fs::remove_dir_all(rig.home.mirror(&rig.last_run().repo_id)).unwrap();
        Ok(plan(&design).give(request))
    });
    let error = rig
        .try_run(
            &Item {
                design: true,
                ..Item::default()
            },
            &builder,
            &Verifier::new(),
        )
        .unwrap_err();
    let run = rig.last_run();
    let (base, run_id) = (&run.base_sha, &run.run_id);
    assert_eq!(
        error.to_string(),
        format!("Git cannot read package.json at {base}. Run `hstack resume {run_id}`.")
    );
    assert_eq!((run.state, run.fix_rounds_used), (Executing, 0));
    assert!(rig.details(&run, GateName::Design).is_empty());
    let run = rig.resume(run_id, &good(), &Verifier::passes()).unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 0));
}

#[test]
fn a_worker_of_a_design_that_stops_ends_the_run_as_a_builder_does() {
    let Some(rig) = Rig::new() else { return };
    for (end, state) in [
        (BuilderEnd::QuotaExhausted, BlockedBuilderQuota),
        (BuilderEnd::BudgetExceeded, BlockedCircuitBreaker),
        (BuilderEnd::TimedOut, BlockedCircuitBreaker),
        (BuilderEnd::Failed, FailedWorker),
    ] {
        let run = rig.run(&Builder::new().designs(Plan::ends(end)), &Verifier::new());
        assert_eq!((run.state, run.fix_rounds_used), (state, 0));
        let status = end.status();
        let reason = format!("builder {status}: stub builder {status}");
        assert_eq!(run.block_reason, Some(reason));
        assert_eq!(rig.path(&run)[2..], [Executing, state]);
        assert!(rig.details(&run, GateName::Design).is_empty());
        assert!(rig.details(&run, GateName::UnfinishedWork).is_empty());
        let stopped = rig.events(&run).pop().unwrap().detail;
        assert_eq!(
            (&stopped["status"], &stopped["denials"]),
            (&json!(status), &json!([]))
        );
        let clone = run.clone_path.as_ref();
        assert_eq!(git(clone, &["rev-parse", "HEAD"]), run.base_sha.as_str());
        assert_eq!(git(clone, &["status", "--porcelain"]), "");
    }
}

#[test]
fn a_worker_of_a_design_gets_one_renewal_of_the_login() {
    let Some(rig) = rig_with_renewal(true) else {
        return;
    };
    let refused = || Plan::ends(BuilderEnd::LoginRefused);
    let claude = || Verifier::of(DriverName::Claude, Vendor::Anthropic).says(Review::pass());
    let run = rig.run(&good().designs(refused()), &claude());
    assert_eq!((run.state, run.fix_rounds_used), (Verified, 0));
    assert_eq!(rig.all_folders(&run)[..2], ["design-1", "design-2"]);
    assert_eq!(rig.details(&run, GateName::Login).len(), 1);

    let builder = Builder::new().designs(refused()).designs(refused());
    let run = rig.run(&builder, &claude());
    assert_eq!(run.state, BlockedBuilderQuota);
    assert_eq!(
        run.block_reason.as_deref(),
        Some("builder blocked: stub builder blocked (just after a renewal)")
    );
}

/// The feedback of the step and the design are both in the ledger only.
#[test]
fn a_stopped_run_goes_on_in_its_step_with_what_the_ledger_holds() {
    let Some(rig) = Rig::new() else { return };
    let builder = Builder::new()
        .designs(missing("src/gone.txt"))
        .designs(Plan::ends(BuilderEnd::QuotaExhausted));
    let run = rig.run(&builder, &Verifier::new());
    assert_eq!((run.state, run.fix_rounds_used), (BlockedBuilderQuota, 1));

    let stopped = edit(&[BAD]).ends(BuilderEnd::QuotaExhausted);
    let later = Builder::new().edits(stopped);
    let run = rig.resume(&run.run_id, &later, &Verifier::new()).unwrap();
    assert_eq!((run.state, run.fix_rounds_used), (BlockedBuilderQuota, 1));
    assert_eq!(later.design_briefs()[0], builder.design_briefs()[1]);
    assert!(later.design_briefs()[0].contains("src/gone.txt"));

    let last = good();
    let verifier = Verifier::new().says(Review::of(VerifierEnd::TimedOut));
    let run = rig.resume(&run.run_id, &last, &verifier).unwrap();
    assert_eq!(run.state, BlockedVerifierUnavailable);
    assert!(last.design_briefs().is_empty());
    assert!(last.briefs()[0].contains(&section_of_design()));
    let folders = [
        "design-1",
        "design-2",
        "design-3",
        "builder-1",
        "builder-2",
        "verifier-1",
    ];
    assert_eq!(rig.all_folders(&run), folders);
}

/// The ledger is cut back to what it held after each write, from the first worker of the step to the
/// first one of the build. The run has to go on as it did without a kill.
#[test]
fn a_kill_after_each_write_of_the_step_changes_no_feature() {
    let Some(rig) = Rig::new() else { return };
    let plays = |from: usize| {
        let designs = [
            missing("src/1.txt"),
            missing("src/2.txt"),
            plan(&a_design()),
        ];
        let builder = Builder::new().edits(edit(&[]).ends(BuilderEnd::Failed));
        designs
            .into_iter()
            .skip(from)
            .fold(builder, Builder::designs)
    };
    let builder = plays(0);
    let done = rig.run(&builder, &Verifier::new());
    assert_eq!((done.state, done.fix_rounds_used), (FailedWorker, 2));
    let seen = |run: &RunRecord| {
        let events = rig.events(run).into_iter();
        let events: Vec<_> = events.map(|event| (event.to_state, event.detail)).collect();
        (run.state, run.fix_rounds_used, run.progress.clone(), events)
    };
    let (events, expected) = (rig.events(&done), seen(&done));
    let attempts = rig.all_attempts(&done).len();
    assert_eq!(attempts, 4);
    let (ledger, whole) = (rig.ledger().path(), rig.root.join("whole-run.db"));
    fs::copy(&ledger, &whole).unwrap();

    let begins = events
        .iter()
        .position(|event| event.to_state == Some(Executing));
    let ends = events.iter().position(ends_first_step).unwrap();
    // The result of a design and the move after it are one write, so no kill comes in between.
    let is_whole = |kept: &usize| events[*kept - 1].gate() != Some(GateName::Design);
    for kept in (begins.unwrap() + 1..=ends + 1).filter(is_whole) {
        let of_design = |event: &&EventRecord| event.gate() == Some(GateName::Design);
        let judged = events[..kept].iter().filter(of_design).count();
        // The worker can have ended before its result is in the ledger.
        for lost in 0..=1 {
            let at = format!("{kept} events, {lost} lost attempts");
            fs::copy(&whole, &ledger).unwrap();
            rig.cut(&done, kept, judged + lost);
            let later = plays(judged);
            let run = rig.resume(&done.run_id, &later, &Verifier::new());
            let run = run.unwrap_or_else(|error| panic!("{at}: {error}"));
            assert_eq!(seen(&run), expected, "{at}");
            assert_eq!(rig.all_attempts(&run).len(), attempts + lost, "{at}");
            assert_eq!(
                later.design_briefs(),
                builder.design_briefs()[judged..],
                "{at}"
            );
            assert_eq!(later.briefs(), builder.briefs(), "{at}");
        }
    }
}

/// hStack looks at the base first where the brief needs it, as before a builder of 0.11.
#[test]
fn a_red_base_that_the_brief_needs_costs_no_design() {
    let Some(rig) = Rig::new() else { return };
    rig.push_upstream((APP, "BROKEN\n"));
    rig.push_upstream(("lint.sh", "exit 1\n"));
    let argv = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    rig.configure(&Repo {
        tier1: vec![argv(&["sh", "lint.sh"]), argv(&["sh", "check.sh"])],
        ..Repo::default()
    });
    let listed = |allowed: &[&str]| Item {
        allowed_failing_base_commands: argv(allowed),
        design: true,
        ..Item::default()
    };
    let builder = Builder::new();
    let run = rig.try_run(&listed(&["sh lint.sh"]), &builder, &Verifier::new());
    assert_eq!(run.unwrap().state, BlockedBaseline);
    assert!(builder.design_briefs().is_empty());

    let builder = Builder::new().designs(Plan::ends(BuilderEnd::Failed));
    let item = listed(&["sh lint.sh", "sh check.sh"]);
    rig.try_run(&item, &builder, &Verifier::new()).unwrap();
    let brief = &builder.design_briefs()[0];
    assert!(brief.contains("### `sh check.sh`"), "{brief}");
}

/// Such a run would build without the plan that the owner paid for.
#[test]
fn a_build_without_its_design_in_the_ledger_is_refused() {
    let Some(rig) = Rig::new() else { return };
    let stopped = edit(&[]).ends(BuilderEnd::QuotaExhausted);
    let run = rig.run(&Builder::new().edits(stopped), &Verifier::new());
    let db = rusqlite::Connection::open(rig.ledger().path()).unwrap();
    db.execute_batch(
        "UPDATE events SET detail_json = json_remove(detail_json, '$.design.risks')
            WHERE detail_json LIKE '%planned-data%'",
    )
    .unwrap();
    let error = rig
        .resume(&run.run_id, &Builder::new(), &Verifier::new())
        .unwrap_err();
    let run_id = &run.run_id;
    assert_eq!(
        error.to_string(),
        format!(
            "run {run_id} has no readable design in its events; run `hstack close {run_id}` and \
             start a new run"
        )
    );
}
