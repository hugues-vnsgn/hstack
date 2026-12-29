//! The step `design`, where the builder's model works in the place of a verifier.

use super::*;

const BOTH: [DriverName; 2] = [DriverName::Claude, DriverName::Agy];

fn a_design() -> Value {
    json!({
        "files": [{"path": "src/a.rs", "change": "add", "why": "it greets"}],
        "data": "none",
        "tests": [{"path": "tests/a.rs", "proves": "the greeting"}],
        "risks": "none",
    })
}

fn designer(rig: &Rig, driver: DriverName) -> Task {
    rig.task("designer", driver, Vendor::Anthropic)
}

/// What the tool prints when its work is done.
fn answers(driver: DriverName, answer: &Value) -> String {
    match driver {
        DriverName::Claude => claude_result(json!({"structured_output": answer})),
        DriverName::Agy => agy_result(answer),
    }
}

/// What a tool got: its arguments, and then its cage, its input, its variables and which files were
/// open to it.
fn start(rig: &Rig, task: &Task, answer: &Value) -> (Vec<String>, [String; 4]) {
    rig.reset();
    rig.stage("run.stdout", &answers(task.driver, answer));
    rig.stage("run.reads", rig.at("clone/a.txt").to_str().unwrap());
    rig.stage("run.writes", rig.at("clone/b.txt").to_str().unwrap());
    task.finish();
    let args = rig.seen("run.args");
    let args = args.split('\0').map(str::to_owned).collect();
    let [input, env, looked] = ["stdin", "env", "looked"].map(|name| {
        let name = format!("run.{name}");
        rig.seen(&name)
    });
    let env = env
        .split('\0')
        .filter(|name| {
            !(crate::os::testing::on_linux()
                && [
                    "HTTP_PROXY=",
                    "HTTPS_PROXY=",
                    "http_proxy=",
                    "https_proxy=",
                    "NO_PROXY=",
                    "no_proxy=",
                ]
                .iter()
                .any(|prefix| name.starts_with(prefix)))
        })
        .collect::<Vec<_>>()
        .join("\0");
    (args, [rig.read_rules("worker"), input, env, looked])
}

#[test]
fn a_design_starts_as_a_review_does_but_with_the_limits_of_a_builder() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let crates = rig.at("crates/axum");
    fs::create_dir_all(&crates).unwrap();
    let task = |role, driver| Task {
        read_only_dirs: vec![crates.clone()],
        ..rig.task(role, driver, Vendor::Anthropic)
    };
    let at = |args: &[String], name: &str| args.iter().position(|arg| arg == name).unwrap();
    let keys = json!(["files", "data", "tests", "risks"]);

    let claude = DriverName::Claude;
    let (review, reviewer) = start(&rig, &task("verifier", claude), &pass());
    let (mut design, designer) = start(&rig, &task("designer", claude), &a_design());
    for (at, name) in ["rules", "input", "env", "looked"].iter().enumerate() {
        if designer[at] != reviewer[at] {
            let left: Vec<&str> = designer[at].lines().collect();
            let right: Vec<&str> = reviewer[at].lines().collect();
            let differing: Vec<_> = left
                .iter()
                .zip(&right)
                .filter(|(left, right)| left != right)
                .collect();
            panic!("{name} differs: {differing:?}");
        }
    }
    assert_eq!(designer[3], "open closed ");
    let form = at(&design, "--json-schema") + 1;
    let schema: Value = serde_json::from_str(&design[form]).unwrap();
    assert_eq!(schema["required"], keys);
    design[form] = review[at(&review, "--json-schema") + 1].clone();
    let limits = at(&design, "--max-turns");
    let own: Vec<String> = design.splice(limits..limits + 4, []).collect();
    assert_eq!(own, ["--max-turns", "12", "--max-budget-usd", "1.50"]);
    let mut review = review;
    let limits = at(&review, "--max-turns");
    review.drain(limits..limits + 2);
    assert_eq!(design, review);

    let agy = DriverName::Agy;
    let (review, reviewer) = start(&rig, &task("verifier", agy), &pass());
    let (design, designer) = start(&rig, &task("designer", agy), &a_design());
    let named = |text: &String| text.replace("design.schema.json", "verdict.schema.json");
    let sorted = |text: &str| {
        if crate::os::testing::on_linux() {
            let mut lines: Vec<&str> = text.lines().collect();
            lines.sort_unstable();
            lines.join("\n")
        } else {
            text.to_owned()
        }
    };
    assert_eq!(design.iter().map(named).collect::<Vec<_>>(), review);
    for (at, name) in ["rules", "input", "env", "looked"].iter().enumerate() {
        let left = named(&designer[at]);
        let left = if at == 0 { sorted(&left) } else { left };
        let right = if at == 0 {
            sorted(&reviewer[at])
        } else {
            reviewer[at].clone()
        };
        if left != right {
            let left: Vec<&str> = left.lines().collect();
            let right: Vec<&str> = right.lines().collect();
            let differing: Vec<_> = left
                .iter()
                .zip(&right)
                .filter(|(left, right)| left != right)
                .collect();
            panic!("agy {name} differs: {differing:?}");
        }
    }
    let schema: Value = serde_json::from_str(&rig.read("attempt/design.schema.json")).unwrap();
    assert_eq!(schema["required"], keys);
}

#[test]
fn agy_can_read_its_brief_and_the_form_of_its_answer() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    for (role, answer, form) in [
        ("verifier", pass(), "verdict.schema.json"),
        ("designer", a_design(), "design.schema.json"),
    ] {
        let files = ["brief.md", form].map(|name| rig.at("attempt").join(name));
        let files = files.map(|file| file.into_os_string().into_string().unwrap());
        rig.reset();
        rig.stage("run.stdout", &agy_result(&answer));
        rig.stage("run.reads", &files.join("\n"));
        let result = rig.task(role, DriverName::Agy, Vendor::Google).finish();
        assert_eq!(rig.seen("run.looked"), "open open ", "{result}");
        let args = rig.seen("run.args");
        assert!(args.contains(&format!("\0--json-schema\0{}\0", files[1])));
    }
}

#[test]
fn only_a_whole_answer_of_a_worker_that_is_done_is_a_design() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let (claude, agy) = (DriverName::Claude, DriverName::Agy);
    let mut more = a_design();
    more["notes"] = json!("one more");
    let says = |fields| claude_result(fields);
    let fails = |status: u64, said: &str| {
        says(json!({"is_error": true, "api_error_status": status, "result": said}))
    };
    let denied = |answer: &Value| {
        let call = json!([{"tool_name": "Bash", "action": "command"}]);
        [
            says(json!({"structured_output": answer, "permission_denials": call})),
            agy_result(answer).replace(r#""denied_actions":[]"#, r#""denied_actions":["Bash"]"#),
        ]
    };
    let no_form = "error_max_structured_output_retries";
    let cases = [
        (
            claude,
            answers(claude, &a_design()),
            "done",
            "claude gave a design",
        ),
        (agy, answers(agy, &a_design()), "done", "agy gave a design"),
        (
            claude,
            answers(claude, &more),
            "done",
            "malformed design: it does not have files, ",
        ),
        (
            agy,
            answers(agy, &more),
            "done",
            "malformed design: it does not have files, ",
        ),
        (
            claude,
            says(json!({"result": "I would add a file"})),
            "done",
            "claude gave no design",
        ),
        (
            agy,
            answers(agy, &json!(null)),
            "done",
            "agy gave no design",
        ),
        (
            claude,
            says(json!({"subtype": no_form, "is_error": true})),
            "done",
            "claude gave no design",
        ),
        (
            claude,
            denied(&json!(null))[0].clone(),
            "done",
            "claude gave no design, denied: Bash",
        ),
        // An `agy` that was refused something has ended its turn too early.
        (
            agy,
            denied(&a_design())[1].clone(),
            "done",
            "agy gave no design, denied: Bash",
        ),
        (
            claude,
            denied(&a_design())[0].clone(),
            "done",
            "claude gave a design",
        ),
        (
            claude,
            fails(429, "come back later"),
            "blocked",
            "claude quota: come back later",
        ),
        (
            claude,
            fails(401, "log in"),
            "blocked",
            "claude login refused: log in",
        ),
        (
            claude,
            says(json!({"subtype": "error_max_turns", "structured_output": a_design()})),
            "failed",
            "claude stopped: error_max_turns",
        ),
        (agy, "rate limit".to_owned(), "blocked", "agy quota: "),
        (
            agy,
            answers(agy, &a_design()).replace(r#""name":"plan""#, r#""name":"goal""#),
            "failed",
            "agy did not activate plan mode",
        ),
        (
            claude,
            "Segmentation fault".to_owned(),
            "failed",
            "claude exited 0 without one result",
        ),
        (
            agy,
            "Segmentation fault".to_owned(),
            "failed",
            "agy exited 0 without JSON",
        ),
    ];
    for (driver, stdout, status, reason) in cases {
        rig.reset();
        rig.stage("run.stdout", &stdout);
        let result = designer(&rig, driver).finish();
        let about = format!("{driver} {reason}: {result}");
        assert_eq!(result["status"], status, "{about}");
        assert!(
            result["reason"].as_str().unwrap().starts_with(reason),
            "{about}"
        );
        let is_design = reason.ends_with("gave a design");
        let design = if is_design { a_design() } else { json!(null) };
        assert_eq!(result["design"], design, "{about}");
        let kept: Value = serde_json::from_str(&rig.read("attempt/result.json")).unwrap();
        assert_eq!(kept, result, "{about}");
    }
}

#[test]
fn without_quota_agy_does_not_start_and_a_refused_login_says_so() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    rig.stage("usage.stdout", &usage(1.0, 0.0));
    let result = designer(&rig, DriverName::Agy).finish();
    assert_eq!(result["quota_exhausted"], true, "{result}");
    assert!(!rig.has_started("run"));

    rig.reset();
    let refused = json!({"is_error": true, "api_error_status": 401, "result": "log in"});
    rig.stage("run.stdout", &claude_result(refused));
    let result = designer(&rig, DriverName::Claude).finish();
    assert_eq!(result["login_refused"], true, "{result}");
}

#[test]
fn a_design_that_takes_too_long_is_none() {
    if !has_cage() {
        return;
    }
    for driver in BOTH {
        let rig = Rig::new();
        rig.stage("run.stdout", &answers(driver, &a_design()));
        rig.stage("run.holds", "");
        let task = Task {
            timeout_s: 1,
            ..designer(&rig, driver)
        };
        let result = task.finish();
        assert_eq!(result["status"], "timeout", "{result}");
        assert_eq!(result["design"], json!(null));
    }
}

#[test]
fn a_worker_that_wrote_to_its_folder_has_failed() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let own = rig.at("clone/notes.txt");
    // The cage of `agy` leaves its folder open, because `agy` starts in an empty one.
    rig.stage("run.writes", own.to_str().unwrap());
    rig.stage("run.stdout", &answers(DriverName::Agy, &a_design()));
    let of_agy = designer(&rig, DriverName::Agy).finish();
    assert_eq!(rig.seen("run.looked"), "open ");

    // That of `claude` is closed, so here somebody else writes.
    rig.reset();
    rig.stage("run.stdout", &answers(DriverName::Claude, &a_design()));
    rig.stage("run.waits", "");
    let of_claude = designer(&rig, DriverName::Claude).run_while(|| {
        rig.write("clone/notes.txt", "w");
        rig.stage("run.start", "");
    });
    for result in [of_agy, of_claude] {
        assert_eq!(result["status"], "failed", "{result}");
        let reason = "unexpected write while making a design: notes.txt";
        assert_eq!(result["reason"], reason);
        assert_eq!(result["design"], json!(null));
    }
}

#[test]
fn a_worker_that_cannot_start_gives_no_design() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let answer = answers(DriverName::Agy, &a_design());
    let without_folder = |driver| Task {
        cwd: rig.at("nowhere"),
        ..designer(&rig, driver)
    };
    let with_brief = |brief: String| Task {
        brief,
        ..designer(&rig, DriverName::Agy)
    };
    for (task, reason) in [
        (
            without_folder(DriverName::Claude),
            "could not start claude: ",
        ),
        (without_folder(DriverName::Agy), "could not start agy: "),
        (
            with_brief("é".repeat(64_001)),
            "design brief is 128002 bytes, over the ",
        ),
        (
            with_brief("/plan it".to_owned()),
            "design brief must not start with '/'",
        ),
    ] {
        rig.reset();
        rig.stage("run.stdout", &answer);
        let result = task.finish();
        assert_eq!(result["status"], "failed", "{result}");
        assert!(
            result["reason"].as_str().unwrap().starts_with(reason),
            "{result}"
        );
        assert!(!rig.has_started("run"));
    }
}

#[test]
fn a_design_holds_no_secret() {
    if !has_cage() {
        return;
    }
    let rig = Rig::new();
    let design = json!({
        "files": [{"path": format!("src/{SECRET}"), "change": "add", "why": SECRET}],
        "data": format!("a token such as {SECRET}"),
        "tests": [{"path": format!("tests/{SECRET}"), "proves": SECRET}],
        "risks": SECRET,
    });
    for driver in BOTH {
        rig.reset();
        rig.stage("run.stdout", &answers(driver, &design));
        let result = designer(&rig, driver).finish();
        assert_eq!(result["design"]["risks"], "[REDACTED]", "{result}");
        for shown in [result.to_string(), rig.read("attempt/result.json")] {
            assert!(!shown.contains(SECRET), "{shown}");
        }
    }
}
