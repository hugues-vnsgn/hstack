//! Whole requests to a driver. Everything that the tool gets, everything that stays on the disk and
//! the answer must be as with 0.3.1.

use std::collections::BTreeMap;
use std::slice;

use super::*;
use crate::os::testing::{mode_of, not_run, portable, write_program};
use crate::os::user;

/// What a worker left behind: each file, folder and link with its rights and its text.
pub(super) type Evidence = BTreeMap<String, String>;

fn collect(rig: &Rig) -> Evidence {
    let mut found = Evidence::new();
    let mut left = ["attempt", "home", "clone"]
        .map(|name| rig.at(name))
        .to_vec();
    while let Some(path) = left.pop() {
        let name = path.strip_prefix(&rig.root).unwrap();
        let name = name.to_str().unwrap().to_owned();
        if name == "attempt/door.log" || name == "attempt/door" {
            continue;
        }
        let shown = if path.is_dir() {
            let entries = fs::read_dir(&path).unwrap();
            left.extend(entries.map(|entry| entry.unwrap().path()));
            "a folder".to_owned()
        } else {
            String::from_utf8(fs::read(&path).unwrap()).unwrap()
        };
        found.insert(name, format!("{:o} {shown}", mode_of(&path)));
    }
    found
}

/// Takes out what differs between two runs of one program: numbers of processes and times.
fn without_chance(mut evidence: Evidence) -> Evidence {
    evidence.retain(|name, _| !name.ends_with(".pid"));
    if let Some(result) = evidence.get_mut("attempt/result.json") {
        let is_time = |line: &&str| !line.starts_with("  \"duration_s\": ");
        let lines: Vec<&str> = result.lines().filter(is_time).collect();
        *result = lines.join("\n") + if result.ends_with('\n') { "\n" } else { "" };
    }
    evidence
}

/// The answer and the signs of life, without numbers of processes and times.
fn said(rig: &Rig, mut heard: Value) -> Value {
    let _ = rig;
    if let Some(result) = heard["said"]["result"].as_object_mut() {
        let time = result.shift_remove("duration_s").unwrap();
        assert!(time.as_f64().is_some_and(|time| time > 0.0), "{time}");
    }
    let mut beats = heard["beats"].take();
    let mut records = heard["records"].take();
    for (beat, record) in beats
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(records.as_array_mut().unwrap().iter_mut())
    {
        let pid = beat[0].take();
        let recorded = record["pid"].take();
        assert!(
            pid.as_u64().is_some_and(|pid| pid > 0) && pid == recorded,
            "beat {pid}, record {recorded}"
        );
        assert!(record["started"].take().is_f64());
        if !crate::os::testing::on_linux() {
            // Without it the cage has started, but not the tool in it.
            let is_it = !rig.has_started("run") || rig.seen("run.pid").parse().ok() == pid.as_u64();
            assert!(is_it, "{pid}");
        }
    }
    heard["beats"] = beats;
    heard["records"] = records;
    heard
}

fn run_here(rig: &Rig, task: &Task) -> Value {
    let heard = RefCell::new((Vec::new(), Vec::new()));
    let answer = task.run(&|beat| {
        // The record and the program itself start at the same moment.
        let record = rig.read(&format!("attempt/{}.child", task.driver));
        let record: Value = serde_json::from_str(&record).unwrap();
        let mut heard = heard.borrow_mut();
        heard.0.push(json!([beat.pid, beat.last_activity]));
        heard.1.push(record);
    });
    let said = match answer {
        Ok(result) => json!({"result": result}),
        Err(error) => json!({"error": error.to_string()}),
    };
    let (beats, records) = heard.into_inner();
    json!({"said": said, "beats": beats, "records": records})
}

/// What a worker left, as it is on each computer. A long text shows only its hash.
fn left(rig: &Rig, evidence: &Evidence) -> Value {
    let shown = evidence.iter().map(|(name, text)| {
        let name = if crate::os::testing::on_linux() && name == "attempt/worker.bwrap" {
            "attempt/worker.sb"
        } else {
            name.as_str()
        };
        let text = if name == "attempt/worker.sb" {
            if crate::os::testing::on_linux() {
                return (name.to_owned(), json!("<cage>"));
            }
            let program = stand_in();
            let uses_program = text.contains(program.to_str().unwrap());
            let folders: Vec<&Path> = if uses_program {
                vec![&rig.root, program]
            } else {
                vec![&rig.root]
            };
            portable(text, &folders, true)
        } else if name.ends_with(".env") {
            // The name of the user is another one elsewhere, and macOS adds a variable.
            let own = format!("USER={}", user::name().unwrap());
            let own_home = format!("HOME={}", rig.at("attempt/home").display());
            let user_home = format!("HOME={}", rig.at("home").display());
            let body = text.split_once(' ').map_or(text.as_str(), |(_, rest)| rest);
            check_linux_proxies(body);
            let claude = text
                .split('\0')
                .any(|word| word.contains("CLAUDE_CODE_TMPDIR="));
            let words = text.split('\0').filter(|word| {
                !word.starts_with("__CF") && !(crate::os::testing::on_linux() && proxy_prefix(word))
            });
            let words = words.map(|word| {
                if *word == own {
                    "USER=$USER"
                } else if crate::os::testing::on_linux() && claude && *word == own_home {
                    user_home.as_str()
                } else {
                    word
                }
            });
            words.collect::<Vec<_>>().join("\0")
        } else {
            text.clone()
        };
        let text = rig.plain(&json!(text));
        let length = text.as_str().unwrap().chars().count();
        if length > 5_000 {
            let hash = Sha256::digest(text.as_str().unwrap());
            let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
            return (
                name.to_owned(),
                json!({"$sha256": hash, "characters": length}),
            );
        }
        (name.to_owned(), text)
    });
    Value::Object(shown.collect())
}

/// Runs the task and compares what it said and left with 0.3.1. Gives both.
#[track_caller]
pub(super) fn compare(rig: &Rig, prepare: &dyn Fn(&Rig), task: &Task) -> (Value, Evidence) {
    rig.reset();
    prepare(rig);
    let said = said(rig, run_here(rig, task));
    let evidence = without_chance(collect(rig));
    let recorded = rig.recorded.as_ref().expect("the rig has answers");
    let about = format!("{} {} {:.60}", task.driver, task.role, task.brief);
    let shown = json!({"heard": rig.plain(&said), "left": left(rig, &evidence)});
    recorded.check(&about, &shown);
    (said, evidence)
}

fn files(evidence: &Evidence) -> Vec<&str> {
    let names = evidence
        .keys()
        .filter_map(|name| name.strip_prefix("attempt/"));
    names
        .map(|name| {
            if name == "worker.bwrap" {
                "worker.sb"
            } else {
                name
            }
        })
        .filter(|name| !name.starts_with("tmp"))
        .collect()
}

fn words(evidence: &Evidence, name: &str) -> Vec<String> {
    let text = &evidence[&format!("attempt/tmp/stage/{name}")];
    let (_, text) = text.split_once(' ').unwrap();
    text.split('\0').map(str::to_owned).collect()
}

fn proxy_prefix(word: &str) -> bool {
    [
        "HTTP_PROXY=",
        "HTTPS_PROXY=",
        "http_proxy=",
        "https_proxy=",
        "NO_PROXY=",
        "no_proxy=",
    ]
    .iter()
    .any(|prefix| word.starts_with(prefix))
}

fn check_linux_proxies(env: &str) {
    if !crate::os::testing::on_linux() {
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let vars: BTreeMap<&str, &str> = env
            .split('\0')
            .filter_map(|word| word.split_once('='))
            .collect();
        let get = |name: &str| {
            *vars
                .get(name)
                .unwrap_or_else(|| panic!("the worker has no {name}"))
        };
        let upper = get("HTTP_PROXY");
        assert_eq!(
            get("http_proxy"),
            upper,
            "http_proxy does not match HTTP_PROXY"
        );
        let https = get("HTTPS_PROXY");
        assert_eq!(
            get("https_proxy"),
            https,
            "https_proxy does not match HTTPS_PROXY"
        );
        for value in [upper, https] {
            let port = value
                .strip_prefix("http://127.0.0.1:")
                .unwrap_or_else(|| panic!("proxy has the wrong form: {value}"));
            assert!(
                !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()),
                "proxy has the wrong form: {value}"
            );
        }
        let no_proxy = get("NO_PROXY");
        assert_eq!(
            get("no_proxy"),
            no_proxy,
            "no_proxy does not match NO_PROXY"
        );
        assert!(
            no_proxy.split(',').any(|host| host == "localhost")
                && no_proxy.split(',').any(|host| host == "127.0.0.1"),
            "NO_PROXY has the wrong form: {no_proxy}"
        );
    });
}

/// The names of the variables that a tool got.
fn variables(evidence: &Evidence, name: &str) -> Vec<String> {
    let name_of = |word: &String| word.split_once('=').unwrap().0.to_owned();
    let words = words(evidence, name);
    check_linux_proxies(&words.join("\0"));
    let names = words.iter().map(name_of).collect::<Vec<_>>();
    // macOS adds this one to each program; Linux adds the proxy of the door.
    names
        .into_iter()
        .filter(|name| {
            !name.starts_with("__CF")
                && !(crate::os::testing::on_linux()
                    && [
                        "HTTP_PROXY",
                        "HTTPS_PROXY",
                        "http_proxy",
                        "https_proxy",
                        "NO_PROXY",
                        "no_proxy",
                    ]
                    .contains(&name.as_str()))
        })
        .collect()
}

#[test]
fn claude_gets_the_same_and_leaves_the_same() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("claude_gets_the_same_and_leaves_the_same");
    let crates = rig.at("crates/axum 0.8.1 é");
    fs::create_dir_all(&crates).unwrap();
    let says = |fields: Value| {
        move |rig: &Rig| {
            rig.stage("run.stdout", &claude_result(fields.clone()));
            rig.stage("run.stderr", "warming up\n");
        }
    };

    let build = Task {
        read_only_dirs: vec![crates.clone()],
        ..rig.builder(DriverName::Claude)
    };
    let (said, evidence) = compare(&rig, &says(json!({})), &build);
    assert_eq!(said["said"]["result"]["status"], "done");
    assert_eq!(
        said["records"][0]["cli"],
        if crate::os::testing::on_linux() {
            "bwrap"
        } else {
            "claude"
        }
    );
    let kept = [
        "brief.md",
        "raw.json",
        "result.json",
        "stderr.txt",
        "worker.sb",
    ];
    assert_eq!(files(&evidence), kept);
    let args = words(&evidence, "run.args");
    assert!(!args.contains(&build.brief), "the brief goes to its input");
    assert_eq!(words(&evidence, "run.stdin"), slice::from_ref(&build.brief));
    let setting = json!({"permissions": {"additionalDirectories": [crates.clone()]}});
    let setting = json::dump(&setting);
    assert_eq!(args[args.len() - 2..], ["--settings".to_owned(), setting]);
    let inherited_by_none = [
        "CLAUDE_CODE_TMPDIR",
        "HINDSIGHT_DISABLE_HOOKS",
        "HOME",
        "LANG",
        "LC_ALL",
        "PATH",
        "TERM",
        "TMPDIR",
        "USER",
    ];
    assert_eq!(variables(&evidence, "run.env"), inherited_by_none);
    if crate::os::testing::on_macos() {
        let rules = &evidence["attempt/worker.sb"];
        let grant = format!("(allow file-read* (subpath \"{}\"))", crates.display());
        assert!(rules.contains(&grant), "{rules}");
        for name in [
            ".claude.json",
            ".claude/.oauth_refresh.lock",
            ".claude/.storage-write.lock",
        ] {
            let named = format!("(literal \"{}\")", rig.at("home").join(name).display());
            assert!(rules.contains(&named), "{rules}");
        }
    } else {
        not_run("worker.sb rules are macOS's");
    }

    let finding = json!({"severity": "blocking", "path": "a.txt", "line": 1,
        "message": format!("it holds {SECRET}")});
    let rule = json!({"rule": "no token", "reason": SECRET, "concerns": "secrets"});
    let verdict = json!({"verdict": "FAIL", "findings": [finding], "unchecked": [rule]});
    let review = Task {
        read_only_dirs: vec![crates],
        effort: "xhigh",
        brief: "/review this diff".to_owned(),
        ..rig.verifier(DriverName::Claude)
    };
    let answers = says(json!({"structured_output": verdict}));
    let (said, evidence) = compare(&rig, &answers, &review);
    assert_eq!(said["said"]["result"]["verdict"], "FAIL");
    assert!(!evidence["attempt/result.json"].contains(SECRET));
    let schema = json::dump(&verdict_schema());
    assert!(words(&evidence, "run.args").contains(&schema));

    // Without folders there is no setting. A brief can be longer than what a pipe holds.
    let build = Task {
        brief: "-".repeat(150_000) + "\nend\n",
        max_budget_usd: 0.125,
        effort: "low",
        model: "claude-sonnet-5-6".to_owned(),
        ..rig.builder(DriverName::Claude)
    };
    let (_, evidence) = compare(&rig, &says(json!({})), &build);
    assert_eq!(words(&evidence, "run.stdin"), [build.brief]);
    let args = words(&evidence, "run.args");
    assert!(!args.contains(&"--settings".to_owned()));
    assert!(args.contains(&"0.12".to_owned()), "half to even: {args:?}");
}

#[test]
fn agy_gets_the_same_and_leaves_the_same() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("agy_gets_the_same_and_leaves_the_same");
    let build_events = json!({"event": "result", "conversation_id": "conv-b1",
        "result": {"status": "SUCCESS", "num_turns": 4, "denied_actions": []}});
    let builds = |rig: &Rig| rig.stage("run.stdout", &build_events.to_string());
    let build = rig.builder(DriverName::Agy);
    let (said, evidence) = compare(&rig, &builds, &build);
    assert_eq!(said["said"]["result"]["status"], "done");
    assert_eq!(
        said["records"][0]["cli"],
        if crate::os::testing::on_linux() {
            "bwrap"
        } else {
            "agy"
        }
    );
    let kept = [
        "brief.md",
        "quota.json",
        "raw.json",
        "result.json",
        "stderr.txt",
        "worker.sb",
    ];
    assert_eq!(files(&evidence), kept);
    let args = words(&evidence, "run.args");
    assert_eq!(args[..2], ["-p".to_owned(), build.brief]);
    assert_eq!(words(&evidence, "run.stdin"), [""]);
    assert_eq!(
        words(&evidence, "usage.args"),
        ["usage", "--output-format", "json"]
    );
    let inherited_by_none = [
        "AGY_CLI_DISABLE_AUTO_UPDATE",
        "HINDSIGHT_DISABLE_HOOKS",
        "HOME",
        "LANG",
        "LC_ALL",
        "PATH",
        "TERM",
        "TMPDIR",
        "USER",
    ];
    for name in ["run.env", "usage.env"] {
        assert_eq!(variables(&evidence, name), inherited_by_none);
        let home = format!("HOME={}", rig.at("attempt/home").display());
        assert!(words(&evidence, name).contains(&home));
    }

    let google = Task {
        model: "gemini-4-neon-high".to_owned(),
        ..rig.task("builder", DriverName::Agy, Vendor::Google)
    };
    let (_, evidence) = compare(&rig, &builds, &google);
    assert_eq!(words(&evidence, "run.args")[3], "gemini-4-neon-high");

    let reviews = |rig: &Rig| rig.stage("run.stdout", &agy_result(&pass()));
    let anthropic = rig.task("verifier", DriverName::Agy, Vendor::Anthropic);
    for review in [rig.verifier(DriverName::Agy), anthropic] {
        let (said, evidence) = compare(&rig, &reviews, &review);
        assert_eq!(said["said"]["result"]["verdict"], "PASS");
        let (_, schema) = evidence["attempt/verdict.schema.json"]
            .split_once(' ')
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(schema).unwrap(),
            verdict_schema()
        );
        if crate::os::testing::on_macos() {
            let rules = &evidence["attempt/worker.sb"];
            for name in ["verdict.schema.json", "brief.md"] {
                let path = rig.at("attempt").join(name);
                assert!(rules.contains(&format!("(literal \"{}\")", path.display())));
            }
        } else {
            not_run("worker.sb rules are macOS's");
        }
    }
}

/// The rules are worth nothing if the tool runs beside them.
#[test]
fn every_start_of_a_tool_is_in_its_cage() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("every_start_of_a_tool_is_in_its_cage");
    let at = |name: &str| rig.at(name).display().to_string();
    let reads = [
        "clone/a.txt",
        "attempt/brief.md",
        "home/.claude.json",
        &format!("home/{LOGIN}"),
    ];
    let writes = ["clone/b.txt", "attempt/raw.json", "attempt/tmp/b.txt"];
    let prepare = |rig: &Rig| {
        for act in ["usage", "run"] {
            rig.stage(&format!("{act}.reads"), &reads.map(&at).join("\n"));
            rig.stage(&format!("{act}.writes"), &writes.map(&at).join("\n"));
        }
        rig.stage("run.stdout", &agy_result(&pass()));
    };
    let claude = [
        rig.builder(DriverName::Claude),
        rig.verifier(DriverName::Claude),
    ];
    let agy = [rig.builder(DriverName::Agy), rig.verifier(DriverName::Agy)];
    // An `agy` that verifies starts in an empty folder, so it may write there.
    let (claude_builder, claude_verifier, agy_builder, agy_verifier) =
        if crate::os::testing::on_linux() {
            (
                "open closed closed closed open closed open ",
                "open closed closed closed closed closed open ",
                "open closed closed closed open closed open ",
                "open open closed closed open closed open ",
            )
        } else {
            (
                "open closed open closed open closed open ",
                "open closed open closed closed closed open ",
                "open closed closed closed open closed open ",
                "open open closed closed open closed open ",
            )
        };
    for (task, looked) in [
        (&claude[0], claude_builder),
        (&claude[1], claude_verifier),
        (&agy[0], agy_builder),
        (&agy[1], agy_verifier),
    ] {
        compare(&rig, &prepare, task);
        assert_eq!(
            rig.seen("run.looked"),
            looked,
            "{} {}",
            task.driver,
            task.role
        );
        if task.driver == DriverName::Agy {
            assert_eq!(rig.seen("usage.looked"), looked);
        }
    }
}

#[test]
fn the_quota_decides_whether_agy_starts() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("the_quota_decides_whether_agy_starts");
    let tasks = [
        (rig.builder(DriverName::Agy), usage(1.0, 0.0), "claude-5h"),
        (
            rig.task("builder", DriverName::Agy, Vendor::Google),
            usage(0.0, 1.0),
            "gemini-5h",
        ),
        (rig.verifier(DriverName::Agy), usage(0.0, 1.0), "gemini-5h"),
    ];
    for (task, left, bucket) in tasks {
        let (said, evidence) = compare(&rig, &|rig| rig.stage("usage.stdout", &left), &task);
        let result = &said["said"]["result"];
        assert_eq!(result["status"], "blocked");
        let reason = result["reason"].as_str().unwrap();
        assert!(reason.starts_with(&format!("agy quota exhausted: {bucket} at 0%")));
        assert!(!rig.has_started("run"));
        assert!(!evidence.contains_key("attempt/raw.json"));
        assert_eq!(said["beats"], json!([]));
    }
    // If nobody can tell, the work goes on.
    let review = rig.verifier(DriverName::Agy);
    for (stdout, exit) in [("garbage", "0"), ("", "1"), (r#"{"command": 7}"#, "0")] {
        let prepare = |rig: &Rig| {
            rig.stage("usage.stdout", stdout);
            rig.stage("usage.exit", exit);
            rig.stage("run.stdout", &agy_result(&pass()));
        };
        let (said, evidence) = compare(&rig, &prepare, &review);
        assert_eq!(said["said"]["result"]["verdict"], "PASS");
        assert!(evidence["attempt/quota.json"].contains("unreadable"));
    }
}

#[test]
fn what_a_tool_says_is_kept_without_secrets() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("what_a_tool_says_is_kept_without_secrets");
    let nested = json!({"api_key": "my_secret_123"}).to_string();
    let answer = claude_result(json!({"result": format!("used {SECRET} {nested}"),
        "session_id": format!("s {SECRET}")}));
    let odd = answer.replace("used", r"us\u0000ed \ud83d \\u0000 \ud83c\udf89");
    let escaped = format!("GH {SECRET}\nfield \u{fffd}password\u{fffd}: x\n\0 last\n");
    let prepare = |rig: &Rig| {
        rig.stage("run.stdout", &odd);
        rig.stage("run.stderr", &escaped);
    };
    let fails = |rig: &Rig| {
        prepare(rig);
        rig.stage("run.exit", "3");
    };
    for driver in [DriverName::Claude, DriverName::Agy] {
        for task in [rig.builder(driver), rig.verifier(driver)] {
            let task = Task {
                brief: format!("use {SECRET}\n"),
                ..task
            };
            for prepare in [&prepare as &dyn Fn(&Rig), &fails] {
                let (_, evidence) = compare(&rig, prepare, &task);
                for name in files(&evidence) {
                    let key = format!("attempt/{name}");
                    let key = if evidence.contains_key(&key) {
                        key
                    } else {
                        key.replace("worker.sb", "worker.bwrap")
                    };
                    let text = &evidence[&key];
                    assert!(
                        !text.contains(SECRET) && !text.contains("my_secret"),
                        "{name}"
                    );
                }
                assert!(evidence["attempt/raw.json"].contains("us\u{fffd}ed"));
                assert!(evidence["attempt/stderr.txt"].contains("[REDACTED]"));
            }
        }
    }
}

#[test]
fn a_brief_that_agy_cannot_take_starts_nothing() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("a_brief_that_agy_cannot_take_starts_nothing");
    let answers = |rig: &Rig| rig.stage("run.stdout", &agy_result(&pass()));
    let too_long = "é".repeat(64_001);
    let (nul, command) = ("diff\0binary".to_owned(), " \n/review this".to_owned());
    let (build, review) = (rig.builder(DriverName::Agy), rig.verifier(DriverName::Agy));
    for (task, brief, status, why) in [
        (
            &build,
            &too_long,
            "failed",
            "builder brief is 128002 bytes, over the 128000-byte",
        ),
        (&build, &nul, "failed", "builder brief holds a NUL byte"),
        (
            &review,
            &too_long,
            "blocked",
            "review brief is 128002 bytes, over the 128000-byte",
        ),
        (&review, &nul, "blocked", "review brief holds a NUL byte"),
        (
            &review,
            &command,
            "failed",
            "verifier brief must not start with '/'",
        ),
    ] {
        let task = Task {
            brief: brief.clone(),
            ..task.clone()
        };
        let (said, evidence) = compare(&rig, &answers, &task);
        let result = &said["said"]["result"];
        assert_eq!(result["status"], status);
        assert!(
            result["reason"].as_str().unwrap().starts_with(why),
            "{result}"
        );
        assert!(!rig.has_started("usage") && !rig.has_started("run"));
        assert_eq!(files(&evidence), ["brief.md", "result.json"]);
    }
    for task in [build, review] {
        let task = Task {
            brief: "é".repeat(64_000),
            ..task
        };
        let (_, evidence) = compare(&rig, &answers, &task);
        assert_eq!(words(&evidence, "run.args")[1], task.brief);
    }
}

#[test]
fn a_worker_that_cannot_start_is_a_failed_attempt() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("a_worker_that_cannot_start_is_a_failed_attempt");
    let answers = |rig: &Rig| {
        rig.stage("run.stdout", &agy_result(&pass()));
    };
    let quoted = rig.at("bad\"folder");
    fs::create_dir(&quoted).unwrap();
    let above_home = rig.root.clone();
    let broken = rig.at("broken toolchain");
    fs::create_dir(&broken).unwrap();
    for name in ["claude", "agy"] {
        // It has the right to start, but it is no program.
        write_program(&broken.join(name), "\u{1}\u{2}");
    }
    for driver in [DriverName::Claude, DriverName::Agy] {
        for task in [rig.builder(driver), rig.verifier(driver)] {
            for cwd in [
                &quoted,
                &rig.at("nowhere"),
                &rig.at("clone/a.txt"),
                &above_home,
            ] {
                if driver == DriverName::Agy && *cwd == above_home {
                    // Its home is not in the way there, and this folder would hold the attempt.
                    continue;
                }
                if !crate::os::testing::on_macos() && cwd == &quoted {
                    if let Some(recorded) = &rig.recorded {
                        recorded.skip_next();
                    }
                    crate::os::testing::not_run("a path unsafe in a sandbox profile is macOS's");
                    continue;
                }
                let task = Task {
                    cwd: cwd.clone(),
                    ..task.clone()
                };
                let (said, evidence) = compare(&rig, &answers, &task);
                let result = &said["said"]["result"];
                assert_eq!(result["status"], "failed", "{result}");
                let reason = result["reason"].as_str().unwrap();
                assert!(
                    reason.starts_with(&format!("could not start {driver}: ")),
                    "{reason}"
                );
                assert!(!rig.has_started("usage") && !rig.has_started("run"));
                assert!(evidence.contains_key("attempt/result.json"));
            }
            let task = Task {
                toolchain: broken.clone(),
                ..task
            };
            let (said, _) = compare(&rig, &answers, &task);
            assert_eq!(said["said"]["result"]["status"], "failed");
        }
    }
}

#[test]
fn a_request_that_nobody_can_meet_is_refused_before_anything_starts() {
    let rig = Rig::recorded("a_request_that_nobody_can_meet_is_refused_before_anything_starts");
    let claude = rig.builder(DriverName::Claude);
    let agy = rig.verifier(DriverName::Agy);
    let with_model = |task: &Task, model: &str| Task {
        model: model.to_owned(),
        ..task.clone()
    };
    let with_brief = |task: &Task, brief: &str| Task {
        brief: brief.to_owned(),
        ..task.clone()
    };
    let with_budget = |budget| Task {
        max_budget_usd: budget,
        ..claude.clone()
    };
    let with_toolchain = |name: &str| Task {
        toolchain: name.into(),
        ..claude.clone()
    };
    let refused = [
        with_brief(&claude, ""),
        with_brief(&agy, " \n\t\u{a0}"),
        Task {
            timeout_s: 0,
            ..agy.clone()
        },
        with_budget(0.0),
        with_budget(0.004),
        with_budget(-1.0),
        with_model(&claude, "gemini-4-neon"),
        with_model(&agy, "claude-opus-5-5"),
        with_model(&rig.builder(DriverName::Agy), "gemini-4-neon"),
        with_model(&agy, "gemini-4-neon-low"),
        with_model(&agy, "gemini-high"),
        rig.task("builder", DriverName::Claude, Vendor::Google),
        rig.task("verifier", DriverName::Claude, Vendor::Google),
        with_toolchain("/a/bin:/b/bin"),
        with_toolchain("relative/bin"),
    ];
    for task in &refused {
        let (said, _) = compare(&rig, &|_| (), task);
        assert!(said["said"]["error"].is_string(), "{said}");
        assert!(!rig.has_started("usage") && !rig.has_started("run"));
        assert!(!rig.at("attempt/result.json").exists());
    }
}

#[test]
fn half_a_cent_is_the_least_budget() {
    if !has_cage() {
        return;
    }
    let rig = Rig::recorded("half_a_cent_is_the_least_budget");
    let task = Task {
        max_budget_usd: 0.005_1,
        ..rig.builder(DriverName::Claude)
    };
    let (said, _) = compare(&rig, &|_| (), &task);
    assert_eq!(said["said"]["result"]["status"], "failed");
}
