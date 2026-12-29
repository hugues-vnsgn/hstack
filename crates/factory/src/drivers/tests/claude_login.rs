//! The copy of the login that `claude` gets on a system where it keeps the login in a file.
//!
//! The driver does the same work for it on every system that has a cage, so these tests run on the
//! Mac too.

use std::time::SystemTime;

use super::login::{all_below, stop_during};
use super::*;
use crate::os::testing::{Signal, soon};

pub(super) const CLAUDE_LOGIN_FILE: &str = ".claude/.credentials.json";
const ACCESS: &str = "made-up-access";
const RENEWAL: &str = "made-up-renewal";
/// The login of an MCP server, which `claude` keeps in the same file.
const ANOTHER: &str = "made-up-login-of-a-server";

/// The folders of a new worker, whose user is logged in to `claude`.
fn log_in_again(rig: &Rig) {
    rig.reset();
    log_in(rig);
}

/// Logs the user in to `claude`, with everything that its file can hold.
pub(super) fn log_in(rig: &Rig) {
    let file = json!({
        "claudeAiOauth": {
            "accessToken": ACCESS,
            "refreshToken": RENEWAL,
            "expiresAt": 1_798_560_000_123_u64,
            "refreshTokenExpiresAt": 1_801_152_000_456_u64,
            "scopes": ["user:inference", "user:profile"],
            "subscriptionType": "max",
        },
        "mcpOAuth": {"tickets|1": {"accessToken": ANOTHER, "refreshToken": ANOTHER}},
    });
    rig.write(&format!("home/{CLAUDE_LOGIN_FILE}"), &file.to_string());
}

/// The same work, but `claude` keeps its login in a file.
pub(super) fn with_a_file(task: Task) -> Task {
    Task {
        claude_login: LoginStore::File,
        ..task
    }
}

/// Lets `claude` work, and looks at its files while it waits.
fn work_while(rig: &Rig, role: &'static str, act: impl Fn()) {
    let answer = claude_result(json!({"structured_output": pass()}));
    rig.stage("run.stdout", &answer);
    rig.stage("run.holds", "");
    let task = with_a_file(rig.task(role, DriverName::Claude, Vendor::Anthropic));
    let result = task.run_while(|| {
        assert!(soon(|| rig.at("attempt/tmp/stage/run.held").exists()));
        act();
        rig.stage("run.go", "");
    });
    assert!(rig.has_started("run"), "{result}");
}

/// The files below a folder that hold a text.
fn files_with(folder: &Path, text: &str) -> Vec<PathBuf> {
    let files = all_below(folder).into_iter().map(|(path, _)| path);
    let holds = |path: &PathBuf| {
        let content = fs::read(path).unwrap_or_default();
        content
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    };
    files.filter(holds).collect()
}

/// All that a worker could have changed for the user.
fn of_the_user(rig: &Rig) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let files = all_below(&rig.at("home")).into_iter().map(|(path, _)| path);
    files
        .map(|path| {
            let changed = path.symlink_metadata().unwrap().modified().unwrap();
            let content = fs::read(&path).unwrap_or_default();
            (path, content, changed)
        })
        .collect()
}

#[test]
fn claude_works_in_a_new_home_with_a_login_that_it_cannot_renew() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let home = rig.at("attempt/home");
    for role in ["builder", "designer", "verifier"] {
        log_in_again(&rig);
        rig.write("attempt/home/stale/transcript.jsonl", "a hidden test\n");
        rig.write("home/.claude/projects/notes", "private\n");
        let user = of_the_user(&rig);
        work_while(&rig, role, || {
            let expected = [
                (home.clone(), 0o700),
                (home.join(".claude"), 0o700),
                (home.join(CLAUDE_LOGIN_FILE), 0o600),
            ];
            assert_eq!(all_below(&home), expected, "{role}");
            let copy = rig.read(&format!("attempt/home/{CLAUDE_LOGIN_FILE}"));
            let copy: Value = serde_json::from_str(&copy).unwrap();
            let expected = json!({"claudeAiOauth": {
                "accessToken": ACCESS,
                "expiresAt": 1_798_560_000_123_u64,
                "scopes": ["user:inference", "user:profile"],
                "subscriptionType": "max",
            }});
            assert_eq!(copy, expected, "{role}");
            for secret in [RENEWAL, ANOTHER] {
                assert!(files_with(&rig.at("attempt"), secret).is_empty(), "{role}");
                assert!(files_with(&rig.at("clone"), secret).is_empty(), "{role}");
            }
        });
        let env = rig.seen("run.env");
        assert!(env.contains(&format!("HOME={}\0", home.display())), "{env}");
        assert!(!home.exists(), "{role}");
        for secret in [ACCESS, RENEWAL, ANOTHER] {
            assert!(files_with(&rig.at("attempt"), secret).is_empty(), "{role}");
        }
        assert_eq!(of_the_user(&rig), user, "{role}");
    }
}

#[test]
fn what_claude_does_to_its_copy_changes_nothing_for_the_user() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let own = |name: &str| rig.at("home").join(name).display().to_string();
    let (copy, planted) = (rig.at("attempt/home"), rig.at("planted"));
    let newer = json!({"claudeAiOauth": {"accessToken": "newer", "refreshToken": "newer"}});
    let acts: [(&str, &dyn Fn()); 4] = [
        ("it saves another login", &|| ()),
        ("it logs out", &|| {
            fs::remove_file(copy.join(CLAUDE_LOGIN_FILE)).unwrap();
        }),
        ("it puts a link there", &|| {
            fs::remove_dir_all(copy.join(".claude")).unwrap();
            make_link(&planted, &copy.join(".claude"));
        }),
        ("its home becomes a link", &|| {
            fs::remove_dir_all(&copy).unwrap();
            make_link(&planted, &copy);
        }),
    ];
    for (what, act) in acts {
        log_in_again(&rig);
        rig.write("planted/.credentials.json", "somebody else's");
        rig.stage("run.new-login", &newer.to_string());
        rig.stage(
            "run.reads",
            &[own(CLAUDE_LOGIN_FILE), own(".claude.json")].join("\n"),
        );
        rig.stage("run.writes", &own(CLAUDE_LOGIN_FILE));
        let user = of_the_user(&rig);
        work_while(&rig, "builder", act);
        assert_eq!(rig.seen("run.looked"), "closed closed closed ", "{what}");
        assert_eq!(of_the_user(&rig), user, "{what}");
        assert_eq!(rig.read("planted/.credentials.json"), "somebody else's");
        assert!(copy.is_symlink() || !copy.exists(), "{what}");
        assert!(files_with(&rig.at("attempt"), ACCESS).is_empty(), "{what}");
    }
}

/// `claude` then says itself that nobody is logged in, and hStack takes that for a refused login.
#[test]
fn without_a_login_to_copy_claude_starts_in_an_empty_home() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let file = rig.at("home").join(CLAUDE_LOGIN_FILE);
    let home = rig.at("attempt/home");
    let empty = [(home.clone(), 0o700)];
    assert!(!file.exists());
    work_while(&rig, "builder", || assert_eq!(all_below(&home), empty));
    let deep = r#"{"claudeAiOauth":"#.repeat(5_000) + "1" + &"}".repeat(5_000);
    for text in [
        "",
        "{",
        "[]",
        "{}",
        r#"{"claudeAiOauth": null}"#,
        r#"{"claudeAiOauth": "made-up-renewal"}"#,
        &format!(r#"{{"claudeAiOauth": {{"refreshToken": "{RENEWAL}""#),
        &deep,
    ] {
        log_in_again(&rig);
        fs::write(&file, text).unwrap();
        work_while(&rig, "builder", || {
            assert_eq!(all_below(&home), empty, "{text:.40}")
        });
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
}

#[test]
fn the_copy_for_claude_goes_away_however_the_attempt_ends() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let copy = rig.at("attempt/home");
    let claude = with_a_file(rig.builder(DriverName::Claude));
    log_in(&rig);
    let is_gone = |what: &str| {
        assert!(!copy.exists(), "{what}");
        assert!(files_with(&rig.at("attempt"), ACCESS).is_empty(), "{what}");
    };

    rig.stage("run.holds", "");
    let short = Task {
        timeout_s: 1,
        ..claude.clone()
    };
    let result = short.run_while(|| assert!(copy.join(CLAUDE_LOGIN_FILE).exists()));
    assert_eq!(result["status"], "timeout");
    is_gone("out of time");

    log_in_again(&rig);
    let nowhere = Task {
        cwd: rig.at("nowhere"),
        ..claude.clone()
    };
    assert_eq!(nowhere.finish()["status"], "failed");
    is_gone("it cannot start");

    // Nobody can keep the evidence, and that is no error of hStack for `claude`.
    log_in_again(&rig);
    fs::create_dir(rig.at("attempt/raw.json")).unwrap();
    assert_eq!(claude.finish()["status"], "failed");
    is_gone("no evidence");

    let (status, _worker) = stop_during(&rig, DriverName::Claude, "run", Signal::TERM);
    assert!(status.success(), "{status}");
    is_gone("hStack was stopped");

    // A killed hStack leaves it, and `resume` and `close` begin with this call.
    let (_, _worker) = stop_during(&rig, DriverName::Claude, "run", Signal::KILL);
    assert!(copy.join(CLAUDE_LOGIN_FILE).exists());
    let leftover = stop_leftover_worker(&rig.at("attempt"), DriverName::Claude);
    assert!(!matches!(leftover, Leftover::StillRuns(_)), "{leftover:?}");
    is_gone("hStack was killed");
    // The way out of its cage, where a cage has one. `door.log` stays as evidence.
    let names = fs::read_dir(rig.at("attempt")).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let doors: Vec<String> = names.filter(|name| name.starts_with("door")).collect();
    assert!(doors.iter().all(|name| name == "door.log"), "{doors:?}");
}
