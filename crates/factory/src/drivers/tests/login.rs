//! The copy of the login that `agy` gets, and the new login that `claude` may save.

use std::fs::File;
use std::io::Write;
use std::process::{Child, ExitStatus};

use super::claude_login::{CLAUDE_LOGIN_FILE, log_in, with_a_file};
use super::whole_requests::compare;
use super::*;
use crate::os::stop::{self, StopSignal, Stopped};
use crate::os::testing::{
    Signal, another_hstack, group_runs, mode_of, number_in, send, set_mode, soon,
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

/// A folder and everything in it, with the rights of each. A folder comes before what it holds.
pub(super) fn all_below(folder: &Path) -> Vec<(PathBuf, u32)> {
    let (mut found, mut left) = (Vec::new(), vec![folder.to_owned()]);
    while let Some(path) = left.pop() {
        found.push((path.clone(), mode_of(&path)));
        if path.is_dir() {
            let entries = fs::read_dir(path).unwrap();
            left.extend(entries.map(|entry| entry.unwrap().path()));
        }
    }
    found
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
    let seen = RefCell::new(Vec::new());
    review_while(&rig, || {
        *seen.borrow_mut() = all_below(&rig.at("attempt/home"));
        assert_eq!(rig.read(&format!("attempt/home/{LOGIN}")), OLD_LOGIN);
    });
    let home = rig.at("attempt/home");
    let expected = [
        (home.clone(), 0o700),
        (home.join(".gemini"), 0o700),
        (home.join(".gemini/antigravity-cli"), 0o700),
        (home.join(LOGIN), 0o600),
    ];
    assert_eq!(*seen.borrow(), expected);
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

/// The login of an `agy` that has [`UNIFIED_MARKER`], an empty file beside it.
const UNIFIED_LOGIN: &str = ".gemini/antigravity-cli/antigravity-oauth-token-unified";
const UNIFIED_MARKER: &str = ".gemini/antigravity-cli/antigravity-oauth-token-unified-session";
const OTHER_LOGIN: &str = r#"{"access_token": "of another file"}"#;

/// The files of `agy` in the home folder of a user, and what each one holds.
type AgyFiles<'a> = &'a [(&'a str, &'a str)];

/// Starts afresh with a user who has only these files of `agy`.
fn user_has(rig: &Rig, files: AgyFiles<'_>) {
    rig.reset();
    fs::remove_file(rig.at("home").join(LOGIN)).unwrap();
    for (name, text) in files {
        rig.write(&format!("home/{name}"), text);
    }
}

fn assert_agy_files(rig: &Rig, home: &str, expected: AgyFiles<'_>, what: &str) {
    let root = rig.at(home);
    let below = all_below(&root.join(".gemini"));
    let mut found: Vec<(String, String)> = below
        .iter()
        .filter(|(path, _)| !path.is_dir())
        .map(|(path, _)| {
            let name = path.strip_prefix(&root).unwrap().to_str().unwrap();
            (name.to_owned(), fs::read_to_string(path).unwrap())
        })
        .collect();
    found.sort();
    let expected = expected.iter();
    let mut expected: Vec<_> = expected
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect();
    expected.sort();
    assert_eq!(found, expected, "{what}: {home}");
}

#[test]
fn agy_gets_the_login_that_it_would_open_itself_and_a_renewed_one_goes_back_there() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let marker = (UNIFIED_MARKER, "");
    let cases: [(&str, AgyFiles<'_>, AgyFiles<'_>, AgyFiles<'_>); 3] = [
        (
            "the new name",
            &[(UNIFIED_LOGIN, OLD_LOGIN), marker],
            &[(UNIFIED_LOGIN, OLD_LOGIN), marker],
            &[(UNIFIED_LOGIN, NEW_LOGIN), marker],
        ),
        (
            "both names and the marker",
            &[(LOGIN, OTHER_LOGIN), (UNIFIED_LOGIN, OLD_LOGIN), marker],
            &[(UNIFIED_LOGIN, OLD_LOGIN), marker],
            &[(LOGIN, OTHER_LOGIN), (UNIFIED_LOGIN, NEW_LOGIN), marker],
        ),
        (
            "both names without the marker",
            &[(LOGIN, OLD_LOGIN), (UNIFIED_LOGIN, OTHER_LOGIN)],
            &[(LOGIN, OLD_LOGIN)],
            &[(LOGIN, NEW_LOGIN), (UNIFIED_LOGIN, OTHER_LOGIN)],
        ),
    ];
    for (what, users, workers, after) in cases {
        user_has(&rig, users);
        review_while(&rig, || {
            assert_agy_files(&rig, "attempt/home", workers, what);
            let (login, _) = workers[0];
            fs::write(rig.at("attempt/home").join(login), NEW_LOGIN).unwrap();
        });
        assert_agy_files(&rig, "home", after, what);
        assert!(!rig.at("attempt/home").exists(), "{what}");
    }
}

#[test]
fn nothing_that_a_worker_does_to_the_marker_changes_where_a_login_goes() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let copy = |name: &str| rig.at("attempt/home").join(name);
    let secret = rig.at("secret.json");
    fs::write(&secret, OTHER_LOGIN).unwrap();
    let put = |name: &str, text: &str| fs::write(copy(name), text).unwrap();
    let deletes = || fs::remove_file(copy(UNIFIED_MARKER)).unwrap();
    let links = || make_link(&secret, &copy(UNIFIED_MARKER));

    let new_name: AgyFiles<'_> = &[(UNIFIED_LOGIN, OLD_LOGIN), (UNIFIED_MARKER, "")];
    let old_name: AgyFiles<'_> = &[(LOGIN, OLD_LOGIN)];
    let acts: [(&str, AgyFiles<'_>, &dyn Fn()); 5] = [
        ("deleted", new_name, &|| {
            deletes();
            put(LOGIN, OTHER_LOGIN);
        }),
        ("filled", new_name, &|| put(UNIFIED_MARKER, OTHER_LOGIN)),
        ("made a link", new_name, &|| {
            deletes();
            links();
        }),
        ("added", old_name, &|| {
            put(UNIFIED_MARKER, "");
            put(UNIFIED_LOGIN, OTHER_LOGIN);
        }),
        ("added as a link", old_name, &|| {
            links();
            put(UNIFIED_LOGIN, OTHER_LOGIN);
        }),
    ];
    for (what, users, act) in acts {
        user_has(&rig, users);
        review_while(&rig, act);
        assert_agy_files(&rig, "home", users, what);

        let (login, _) = users[0];
        user_has(&rig, users);
        review_while(&rig, || {
            act();
            put(login, NEW_LOGIN);
        });
        let mut renewed = users.to_vec();
        renewed[0] = (login, NEW_LOGIN);
        assert_agy_files(&rig, "home", &renewed, what);
        assert_eq!(fs::read_to_string(&secret).unwrap(), OTHER_LOGIN, "{what}");
    }
}

#[test]
fn a_marker_without_its_login_is_no_login() {
    let rig = Rig::new();
    let users: AgyFiles<'_> = &[(LOGIN, OLD_LOGIN), (UNIFIED_MARKER, "")];
    user_has(&rig, users);
    let error = rig
        .builder(DriverName::Agy)
        .run(&|_| ())
        .unwrap_err()
        .to_string();
    let missing = rig.at("home").join(UNIFIED_LOGIN);
    let missing = missing.display();
    assert_eq!(
        error,
        format!("agy login token unreadable (No such file or directory) at {missing}")
    );
    assert!(!rig.has_started("usage") && !rig.has_started("run"));
    assert!(!rig.at("attempt/home").exists());
    assert_agy_files(&rig, "home", users, "refused");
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
    let worker = RefCell::new(0_u32);
    let result = short.run_while(|| {
        assert!(copy.join(LOGIN).exists());
        *worker.borrow_mut() = rig.child_pid(DriverName::Agy);
    });
    assert_eq!(result["status"], "timeout");
    let reason = result["reason"].as_str().unwrap();
    assert!(reason.starts_with("agy did not exit within "), "{reason}");
    assert!(!copy.exists());
    assert_eq!(users_login(&rig), NEW_LOGIN);
    assert_eq!(rig.read("attempt/raw.json"), "half an ans");
    assert!(!rig.at("attempt/agy.child").exists());
    let worker = *worker.borrow();
    assert!(
        soon(|| !group_runs(worker)),
        "worker group {worker} still runs"
    );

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

/// An hStack that lets a tool work, for the tests below. It must end because someone stops it.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn works_until_someone_stops_it() {
    if let (Some(root), Ok(tool)) = (env::var_os("HSTACK_TEST_RIG"), env::var("HSTACK_TEST_TOOL")) {
        let rig = Rig {
            _folder: None,
            root: root.into(),
            recorded: None,
        };
        stop::listen().unwrap();
        let task = match tool.parse().unwrap() {
            DriverName::Agy => rig.builder(DriverName::Agy),
            DriverName::Claude => with_a_file(rig.builder(DriverName::Claude)),
        };
        let error = task.run(&|_| ()).unwrap_err();
        assert_eq!(
            Stopped::cause_of(&error),
            Some(Stopped(StopSignal::Terminate))
        );
    }
}

/// Starts the test above, and ends it with a signal while the tool holds in this act.
pub(super) fn stop_during(
    rig: &Rig,
    driver: DriverName,
    act: &str,
    signal: Signal,
) -> (ExitStatus, u32) {
    rig.reset();
    if driver == DriverName::Claude {
        log_in(rig);
    }
    rig.stage(&format!("{act}.holds"), "");
    rig.stage(&format!("{act}.new-login"), NEW_LOGIN);
    let mut hstack = another_hstack(module_path!(), "works_until_someone_stops_it");
    hstack.env("HSTACK_TEST_RIG", &rig.root);
    hstack.env("HSTACK_TEST_TOOL", driver.as_str());
    let mut hstack: Child = hstack.spawn().unwrap();
    let held = rig.at(&format!("attempt/tmp/stage/{act}.held"));
    let is_held = soon(|| held.exists());
    let login = match driver {
        DriverName::Agy => LOGIN,
        DriverName::Claude => CLAUDE_LOGIN_FILE,
    };
    assert!(!is_held || rig.at("attempt/home").join(login).exists());
    let worker = if act == "run" {
        rig.child_pid(driver)
    } else if crate::os::testing::on_linux() {
        // `agy usage` runs in a cage, so its number is a process of that cage, not ours.
        let marker = format!("TMPDIR={}", rig.at("attempt/tmp").display());
        crate::os::testing::host_group_of_env(&marker)
            .unwrap_or_else(|| panic!("no host process group with {marker}"))
    } else {
        number_in(&rig.at(&format!("attempt/tmp/stage/{act}.pid")))
    };
    send(signal, &hstack);
    let status = hstack.wait().unwrap();
    assert!(is_held);
    (status, worker)
}

#[test]
fn the_copy_of_the_login_goes_away_when_hstack_is_stopped() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    for act in ["usage", "run"] {
        let (status, worker) = stop_during(&rig, DriverName::Agy, act, Signal::TERM);
        assert!(status.success(), "{act}: {status}");
        assert!(!rig.at("attempt/home").exists(), "{act}");
        assert_eq!(users_login(&rig), NEW_LOGIN, "{act}");
        assert!(!group_runs(worker), "{act}: worker group {worker}");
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
    let (_, worker) = stop_during(&rig, DriverName::Agy, "run", Signal::KILL);
    assert!(copy.join(LOGIN).exists());
    if !crate::os::testing::on_linux() {
        assert!(group_runs(worker));
    }
    let leftover = stop_leftover_worker(&attempt, DriverName::Agy);
    let ok = if crate::os::testing::on_linux() {
        matches!(&leftover, Leftover::Ended | Leftover::Stopped)
    } else {
        matches!(&leftover, Leftover::Stopped)
    };
    assert!(ok, "worker group {worker}: {leftover:?}");
    assert!(
        soon(|| !group_runs(worker)),
        "worker group {worker} still runs"
    );
    assert!(!copy.exists(), "the login copy stays");
    assert!(!rig.at("attempt/agy.child").exists());

    // The quota check has no record, but the copy of the login lies there too.
    rig.write(&format!("attempt/home/{LOGIN}"), OLD_LOGIN);
    let leftover = stop_leftover_worker(&attempt, DriverName::Agy);
    assert!(matches!(leftover, Leftover::NoRecord), "{leftover:?}");
    assert!(!copy.exists());
}

#[test]
fn a_renewal_runs_with_the_login_of_the_user_in_an_empty_folder_of_its_own() {
    let rig =
        Rig::recorded("a_renewal_runs_with_the_login_of_the_user_in_an_empty_folder_of_its_own");
    let stage = |name: &str| format!("home/stage/run.{name}");
    let told = format!("Not logged in. {SECRET}\n");
    for (orders, end) in [
        (&[("stdout", "ok")][..], None),
        (
            &[("stdout", &told), ("stderr", "run /login"), ("exit", "1")],
            Some("claude exited 1: "),
        ),
        (&[("holds", "")], Some("claude did not exit within 2s")),
    ] {
        rig.reset();
        rig.write("home/stage/here", "");
        for (name, text) in orders {
            rig.write(&stage(name), text);
        }
        let scratch = Scratch::unrecorded();
        let limit = Duration::from_secs(2);
        let answer = json!(claude::renew_within(limit, &rig.tools(), &scratch).unwrap());
        let cwd = rig.read(&stage("cwd"));
        assert!(!Path::new(&cwd).exists(), "its folder is gone");
        assert!(!Path::new(&cwd).starts_with(&rig.root));
        assert_eq!(rig.read(&stage("entries")), "0");
        let [args, env, stdin] = ["args", "env", "stdin"]
            .map(|name| rig.read(&stage(name)).replace(&cwd, "<its folder>"));
        // macOS adds a variable to each program, and the user has another name elsewhere.
        let own = format!("USER={}", crate::os::user::name().unwrap());
        let own_env: Vec<&str> = env
            .split('\0')
            .filter(|line| !line.starts_with("__CF"))
            .map(|line| if line == own { "USER=$USER" } else { line })
            .collect();
        let shown = json!({"answer": answer, "args": args, "env": own_env, "stdin": stdin});
        let recorded = rig.recorded.as_ref().unwrap();
        recorded.check("a renewal", &rig.plain(&shown));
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
