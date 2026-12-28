//! The copy of the login that `agy` gets, and the new login that `claude` may save.

use std::fs::File;
use std::io::Write;
use std::process::{Child, ExitStatus};

use super::against_python::compare;
use super::*;
use crate::os::process::is_running;
use crate::os::stop::{self, StopSignal, Stopped};
use crate::os::testing::{
    Signal, another_hstack, group_runs, mode_of, number_in, python, send, set_mode, soon,
};
use crate::scratch::Scratch;

/// Lets `agy` review, and does something to its files while it waits.
fn review_while(rig: &Rig, act: impl Fn()) {
    rig.stage("run.stdout", &agy_result(&pass()));
    rig.stage("run.holds", "");
    let result = rig.verifier(DriverName::Agy).run_while(|| {
        assert!(soon(|| rig.at("attempt/tmp/stage/run.held").exists()));
        act();
        rig.stage("run.go", "");
    });
    assert_eq!(result["verdict"], "PASS", "{result}");
}

fn users_login(rig: &Rig) -> String {
    rig.read(&format!("home/{LOGIN}"))
}

#[test]
fn agy_works_in_a_new_home_that_holds_only_a_copy_of_the_login() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    rig.write("attempt/home/stale/transcript.jsonl", "a hidden test\n");
    rig.write("home/.gemini/antigravity-cli/brain/notes", "private\n");
    let mut seen = RefCell::new(Vec::new());
    review_while(&rig, || {
        let mut left = vec![rig.at("attempt/home")];
        while let Some(path) = left.pop() {
            seen.borrow_mut().push((path.clone(), mode_of(&path)));
            if path.is_dir() {
                left.extend(
                    fs::read_dir(path)
                        .unwrap()
                        .map(|entry| entry.unwrap().path()),
                );
            }
        }
        assert_eq!(rig.read(&format!("attempt/home/{LOGIN}")), OLD_LOGIN);
    });
    let home = rig.at("attempt/home");
    let expected = [
        (home.clone(), 0o700),
        (home.join(".gemini"), 0o700),
        (home.join(".gemini/antigravity-cli"), 0o700),
        (home.join(LOGIN), 0o600),
    ];
    assert_eq!(seen.get_mut(), &expected);
    assert!(!home.exists());
    assert_eq!(users_login(&rig), OLD_LOGIN);
}

#[test]
fn a_login_that_agy_renews_goes_back_to_the_user() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("a_login_that_agy_renews_goes_back_to_the_user");
    let owner = rig.at("home").join(LOGIN);
    let renews = |act: &'static str| {
        move |rig: &Rig| {
            set_mode(&rig.at("home").join(LOGIN), 0o644);
            rig.stage(&format!("{act}.new-login"), NEW_LOGIN);
            rig.stage("run.exit", "3");
        }
    };
    // The quota check can renew it too, and then the work can still fail.
    for act in ["run", "usage"] {
        for task in [rig.builder(DriverName::Agy), rig.verifier(DriverName::Agy)] {
            let (said, _) = compare(&rig, &renews(act), &task);
            assert_eq!(said["said"]["result"]["status"], "failed");
            assert_eq!(users_login(&rig), NEW_LOGIN);
            assert_eq!(mode_of(&owner), 0o600);
            let beside = fs::read_dir(owner.parent().unwrap()).unwrap();
            assert_eq!(beside.count(), 1, "no temporary file is left");
        }
    }
}

#[test]
fn only_a_whole_new_login_goes_back_and_only_over_the_one_that_was_copied() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let copy = rig.at("attempt/home").join(LOGIN);
    let owner = rig.at("home").join(LOGIN);
    let secret = rig.at("secret.json");
    fs::write(&secret, NEW_LOGIN).unwrap();
    let put = |text: &str| fs::write(&copy, text).unwrap();
    let sized = |size: usize| json!({"a": "x".repeat(size - 8)}).to_string();
    assert_eq!(sized(65_536).len(), 65_536);
    let make_pipe = || {
        fs::remove_file(&copy).unwrap();
        let made = StdCommand::new("mkfifo").arg(&copy).status().unwrap();
        assert!(made.success());
    };
    let open_pipe: RefCell<Option<File>> = RefCell::default();
    let stays = |act: &dyn Fn(), expected: &str, what: &str| {
        rig.reset();
        review_while(&rig, act);
        assert_eq!(users_login(&rig), expected, "{what}");
        assert!(!rig.at("attempt/home").exists(), "{what}");
    };

    stays(&|| (), OLD_LOGIN, "unchanged");
    stays(&|| put(NEW_LOGIN), NEW_LOGIN, "renewed");
    stays(
        &|| put(&sized(65_536)),
        &sized(65_536),
        "as long as it may be",
    );
    stays(&|| put(&sized(65_537)), OLD_LOGIN, "too long");
    stays(&|| put(""), OLD_LOGIN, "emptied");
    stays(&|| put(r#"{"access_token": "cut"#), OLD_LOGIN, "cut");
    stays(&|| put(r#"["access_token"]"#), OLD_LOGIN, "a list");
    let deep = r#"{"a":"#.repeat(5_000) + "1" + &"}".repeat(5_000);
    stays(&|| put(&deep), OLD_LOGIN, "too deep");
    stays(&|| fs::remove_file(&copy).unwrap(), OLD_LOGIN, "deleted");
    let link = || {
        fs::remove_file(&copy).unwrap();
        make_link(&secret, &copy);
    };
    stays(&link, OLD_LOGIN, "a link");
    let second_name = || {
        fs::remove_file(&copy).unwrap();
        fs::hard_link(&secret, &copy).unwrap();
    };
    stays(&second_name, OLD_LOGIN, "a second name of a file");
    stays(&make_pipe, OLD_LOGIN, "a pipe");
    let full_pipe = || {
        make_pipe();
        let mut pipe = File::options().read(true).write(true).open(&copy).unwrap();
        pipe.write_all(NEW_LOGIN.as_bytes()).unwrap();
        *open_pipe.borrow_mut() = Some(pipe);
    };
    stays(&full_pipe, OLD_LOGIN, "a pipe that holds a login");
    let both = || {
        put(NEW_LOGIN);
        fs::write(&owner, r#"{"access_token": "renewed elsewhere"}"#).unwrap();
    };
    stays(
        &both,
        r#"{"access_token": "renewed elsewhere"}"#,
        "the user's own is newer",
    );
    let logs_out = || {
        put(NEW_LOGIN);
        fs::write(&owner, "").unwrap();
    };
    stays(&logs_out, "", "the user has logged out");
    assert_eq!(fs::read_to_string(&secret).unwrap(), NEW_LOGIN);
}

#[test]
fn a_planted_link_is_not_followed_when_the_home_is_read_or_deleted() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    for (link, target) in [
        ("attempt/home/.gemini", "planted/.gemini"),
        ("attempt/home", "planted"),
    ] {
        rig.reset();
        rig.write(&format!("planted/{LOGIN}"), NEW_LOGIN);
        review_while(&rig, || {
            fs::remove_dir_all(rig.at(link)).unwrap();
            make_link(&rig.at(target), &rig.at(link));
        });
        assert_eq!(rig.read(&format!("planted/{LOGIN}")), NEW_LOGIN);
        assert_eq!(users_login(&rig), OLD_LOGIN);
        let home = rig.at("attempt/home");
        assert!(home.is_symlink() || !home.exists());
    }
}

#[test]
fn a_new_login_that_cannot_be_saved_does_not_cost_the_result() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let folder = rig.at("home").join(LOGIN);
    let folder = folder.parent().unwrap();
    rig.stage("run.stdout", &agy_result(&pass()));
    rig.stage("run.new-login", NEW_LOGIN);
    set_mode(folder, 0o500);
    let result = rig.verifier(DriverName::Agy).finish();
    set_mode(folder, 0o700);
    assert_eq!(result["verdict"], "PASS");
    assert!(rig.read("attempt/result.json").contains("\"PASS\""));
    assert_eq!(users_login(&rig), OLD_LOGIN);
    assert!(!rig.at("attempt/home").exists());
}

#[test]
fn agy_does_not_start_without_a_login() {
    let rig = Rig::recorded("agy_does_not_start_without_a_login");
    let owner = rig.at("home").join(LOGIN);
    let logs_out = |_: &Rig| fs::remove_file(&owner).unwrap();
    let empties = |_: &Rig| fs::write(&owner, "").unwrap();
    for (prepare, why) in [
        (
            &logs_out as &dyn Fn(&Rig),
            "unreadable (No such file or directory)",
        ),
        (&empties, "is empty"),
    ] {
        for task in [rig.builder(DriverName::Agy), rig.verifier(DriverName::Agy)] {
            let (said, evidence) = compare(&rig, prepare, &task);
            let error = said["said"]["error"].as_str().unwrap();
            assert!(
                error.starts_with(&format!("agy login token {why} at ")),
                "{error}"
            );
            assert!(!rig.has_started("usage") && !rig.has_started("run"));
            assert!(!evidence.contains_key("attempt/home"));
        }
    }
}

#[test]
fn the_copy_of_the_login_goes_away_however_the_attempt_ends() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let copy = rig.at("attempt/home");
    let agy = rig.builder(DriverName::Agy);

    rig.stage("run.holds", "");
    rig.stage("run.lingers", "");
    rig.stage("run.stdout", "half an ans");
    rig.stage("run.new-login", NEW_LOGIN);
    let short = Task {
        timeout_s: 1,
        ..agy.clone()
    };
    let result = short.run_while(|| assert!(copy.join(LOGIN).exists()));
    assert_eq!(result["status"], "timeout");
    let reason = result["reason"].as_str().unwrap();
    assert!(reason.starts_with("agy did not exit within "), "{reason}");
    assert!(!copy.exists());
    assert_eq!(users_login(&rig), NEW_LOGIN);
    assert_eq!(rig.read("attempt/raw.json"), "half an ans");
    assert!(!rig.at("attempt/agy.child").exists());
    let child = number_in(&rig.at("attempt/tmp/stage/run.child"));
    assert!(soon(|| !is_running(child)));

    rig.reset();
    let nowhere = Task {
        cwd: rig.at("nowhere"),
        ..agy.clone()
    };
    assert_eq!(nowhere.finish()["status"], "failed");
    assert!(!copy.exists());

    rig.reset();
    rig.stage("usage.stdout", &usage(0.0, 0.0));
    assert_eq!(agy.finish()["status"], "blocked");
    assert!(!copy.exists());

    // Nobody can keep the evidence, and that is an error.
    rig.reset();
    fs::create_dir(rig.at("attempt/quota.json")).unwrap();
    assert!(matches!(agy.run(&|_| ()), Err(DriverError::File(_))));
    assert!(!copy.exists());
}

/// An hStack that lets `agy` work, for the tests below. It must end because someone stops it.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn works_until_someone_stops_it() {
    if let Some(root) = env::var_os("HSTACK_TEST_RIG") {
        let rig = Rig {
            _folder: None,
            root: root.into(),
            recorded: None,
        };
        stop::listen().unwrap();
        let error = rig.builder(DriverName::Agy).run(&|_| ()).unwrap_err();
        assert_eq!(
            Stopped::cause_of(&error),
            Some(Stopped(StopSignal::Terminate))
        );
    }
}

/// Starts the test above, and ends it with a signal while the tool holds in this act.
fn stop_during(rig: &Rig, act: &str, signal: Signal) -> ExitStatus {
    rig.reset();
    rig.stage(&format!("{act}.holds"), "");
    rig.stage(&format!("{act}.new-login"), NEW_LOGIN);
    let mut hstack = another_hstack(module_path!(), "works_until_someone_stops_it");
    let mut hstack: Child = hstack.env("HSTACK_TEST_RIG", &rig.root).spawn().unwrap();
    let held = rig.at(&format!("attempt/tmp/stage/{act}.held"));
    let is_held = soon(|| held.exists());
    assert!(!is_held || rig.at("attempt/home").join(LOGIN).exists());
    send(signal, &hstack);
    let status = hstack.wait().unwrap();
    assert!(is_held);
    status
}

#[test]
fn the_copy_of_the_login_goes_away_when_hstack_is_stopped() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    for act in ["usage", "run"] {
        let status = stop_during(&rig, act, Signal::TERM);
        assert!(status.success(), "{act}: {status}");
        assert!(!rig.at("attempt/home").exists(), "{act}");
        assert_eq!(users_login(&rig), NEW_LOGIN, "{act}");
        assert!(!group_runs(number_in(
            &rig.at(&format!("attempt/tmp/stage/{act}.pid"))
        )));
        assert!(!rig.at("attempt/agy.child").exists());
        assert!(
            !rig.at("attempt/result.json").exists(),
            "a stop is no result"
        );
    }
}

#[test]
fn the_next_hstack_stops_the_worker_of_a_killed_one_and_deletes_its_login() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let (attempt, copy) = (rig.at("attempt"), rig.at("attempt/home"));
    stop_during(&rig, "run", Signal::KILL);
    let worker = number_in(&rig.at("attempt/tmp/stage/run.pid"));
    assert!(group_runs(worker) && copy.join(LOGIN).exists());
    let leftover = stop_leftover_worker(&attempt, DriverName::Agy);
    assert!(matches!(leftover, Leftover::Stopped), "{leftover:?}");
    assert!(!group_runs(worker) && !copy.exists());
    assert!(!rig.at("attempt/agy.child").exists());

    // The quota check has no record, but the copy of the login lies there too.
    rig.write(&format!("attempt/home/{LOGIN}"), OLD_LOGIN);
    let leftover = stop_leftover_worker(&attempt, DriverName::Agy);
    assert!(matches!(leftover, Leftover::NoRecord), "{leftover:?}");
    assert!(!copy.exists());
}

const RENEW_WITH_PYTHON: &str = "import json, sys
from pathlib import Path
from factory import drivers
toolchain, limit = json.loads(sys.argv[1])
drivers.LOGIN_RENEWAL_TIMEOUT_S = limit
print(json.dumps(drivers.renew_claude_login(Path(toolchain))))";

#[test]
fn a_renewal_runs_with_the_login_of_the_user_in_an_empty_folder_of_its_own() {
    let rig =
        Rig::recorded("a_renewal_runs_with_the_login_of_the_user_in_an_empty_folder_of_its_own");
    let stage = |name: &str| format!("home/stage/run.{name}");
    let renew_here = || {
        let scratch = Scratch::unrecorded();
        json!(claude::renew_within(Duration::from_secs(2), &rig.tools(), &scratch).unwrap())
    };
    let renew_with_python = || {
        let given = json!([rig.at("toolchain"), 2.0]);
        let mut python = python(RENEW_WITH_PYTHON);
        let done = python
            .arg(given.to_string())
            .env("HOME", rig.at("home"))
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&done.stdout).unwrap()
    };
    let told = format!("Not logged in. {SECRET}\n");
    for (orders, end) in [
        (&[("stdout", "ok")][..], None),
        (
            &[("stdout", &told), ("stderr", "run /login"), ("exit", "1")],
            Some("claude exited 1: "),
        ),
        (&[("holds", "")], Some("claude did not exit within 2s")),
    ] {
        let run = |renew: &dyn Fn() -> Value| {
            rig.reset();
            rig.write("home/stage/here", "");
            for (name, text) in orders {
                rig.write(&stage(name), text);
            }
            let answer = renew();
            let cwd = rig.read(&stage("cwd"));
            assert!(!Path::new(&cwd).exists(), "its folder is gone");
            assert!(!Path::new(&cwd).starts_with(&rig.root));
            assert_eq!(rig.read(&stage("entries")), "0");
            let seen = ["args", "env", "stdin"].map(|name| rig.read(&stage(name)));
            (answer, seen.map(|text| text.replace(&cwd, "<its folder>")))
        };
        let shown = |(answer, [args, env, stdin]): &(Value, [String; 3])| {
            // macOS adds a variable to each program, and the user has another name elsewhere.
            let is_own = |line: &&str| !line.starts_with("__CF") && !line.starts_with("USER=");
            let env: Vec<&str> = env.split('\0').filter(is_own).collect();
            rig.plain(&json!({"answer": answer, "args": args, "env": env, "stdin": stdin}))
        };
        let recorded = rig.recorded.as_ref().unwrap();
        let expected = recorded.is_new.then(|| shown(&run(&renew_with_python)));
        let here = run(&renew_here);
        recorded.check("a renewal", &shown(&here), || expected.unwrap());
        let (answer, [_, env, _]) = here;
        assert_eq!(
            answer.as_str().map(|text| text.starts_with(end.unwrap())),
            end.map(|_| true)
        );
        assert!(!answer.to_string().contains(SECRET));
        for name in ["TMPDIR", "CLAUDE_CODE_TMPDIR"] {
            assert!(env.contains(&format!("{name}=<its folder>")));
        }
        assert!(env.contains(&format!("HOME={}", rig.at("home").display())));
    }
    // Nobody waits for more than two minutes.
    assert_eq!(claude::RENEWAL_LIMIT, Duration::from_secs(120));
}
