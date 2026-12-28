//! `ingest gh`, and the texts of GitHub that it shows.

use std::fs;

use anyhow::{Result, ensure};
use factory_scenarios::{Scenario, World};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "ingest_an_issue",
        play: ingest,
    },
    Scenario {
        name: "ingest_refused",
        play: ingest_refused,
    },
    Scenario {
        name: "secrets_in_shown_text",
        play: secrets_in_shown_text,
    },
];

const BODY: &str = "## Why\n\nThe greeting is too short.\n";

fn issue(number: u64) -> Value {
    json!({"number": number, "title": "Greet the whole world", "body": BODY,
        "user": {"login": "octo"}, "state": "open", "updated_at": "2026-10-01T08:00:00Z",
        "html_url": format!("https://github.com/acme/widgets/issues/{number}")})
}

fn show(world: &World, number: u64, issue: &Value) -> Result<()> {
    let endpoint = format!("repos/acme/widgets/issues/{number}");
    world.forge(|forge| forge["issues"][endpoint] = issue.clone())
}

fn ingest(world: &mut World) -> Result<()> {
    show(world, 7, &issue(7))?;
    let done = world.expect(0, &["ingest", "gh", "widgets", "7"])?;
    let spec = done.stdout.trim().to_owned();
    // The same issue again changes nothing, and neither does a new date.
    let written = fs::metadata(&spec)?.modified()?;
    world.expect(0, &["ingest", "gh", "widgets", "7"])?;
    let mut touched = issue(7);
    touched["updated_at"] = json!("2026-12-20T12:00:00Z");
    show(world, 7, &touched)?;
    let ssh = "git@github.com:acme/widgets.git";
    world.git(&world.owner(), &["remote", "set-url", "origin", ssh])?;
    let home = world.home().to_string_lossy().into_owned();
    let elsewhere = [("HSTACK_HOME", "/no/such/home".as_ref())];
    for args in [
        ["--home", &home, "ingest", "gh", "widgets", "7"],
        ["ingest", "--home", &home, "gh", "widgets", "7"],
        ["ingest", "gh", "widgets", "7", "--home", &home],
    ] {
        let done = world.hstack_with(&args, &elsewhere)?;
        ensure!(done.exit == 0, "{args:?} ended with {}", done.exit);
    }
    world.expect(0, &["ingest", "gh", "widgets", "7", "--refresh"])?;
    ensure!(
        fs::metadata(&spec)?.modified()? == written,
        "the same issue was written again"
    );

    show(world, 71, &issue(71))?;
    show(world, 8, &issue(8))?;
    let mut changed = issue(7);
    changed["body"] = json!("## Why\n\nThe greeting is still too short.\n");
    show(world, 7, &changed)?;
    world.expect(1, &["ingest", "gh", "widgets", "7"])?;
    ensure!(
        fs::read_to_string(&spec)?.ends_with(BODY),
        "a refused ingest changed the spec"
    );
    world.expect(0, &["ingest", "gh", "widgets", "7", "--refresh"])?;

    let mut retitled = changed;
    retitled["title"] = json!("Greet everybody");
    show(world, 7, &retitled)?;
    world.expect(1, &["ingest", "gh", "widgets", "7"])?;
    world.expect(1, &["ingest", "gh", "widgets", "7", "--refresh"])?;
    // Another repo id has its own specs, and there the spec of issue 71 does not belong to issue 7.
    world.add_repo("gadgets")?;
    for number in ["71", "7"] {
        world.expect(0, &["ingest", "gh", "gadgets", number])?;
    }
    // A spec without a title belongs to its issue.
    let short = world.write_file("home/.hstack/specs/widgets/gh-8.md", "stale")?;
    world.expect(1, &["ingest", "gh", "widgets", "8", "--refresh"])?;
    fs::remove_file(short)?;
    world.expect(0, &["ingest", "gh", "widgets", "8"])?;

    let odd_titles = [
        " Caf\u{e9} \"\u{fc}ber\" \\ tab\there ",
        "\u{4f60}\u{597d}",
        "'quoted'",
        "a title that goes on and on until the name of the file would be too long for it - end",
    ];
    for (number, title) in (20..).zip(odd_titles) {
        let mut odd = issue(number);
        odd["title"] = json!(title);
        odd["html_url"] = json!(format!("https://github.com/ACME/widgets/issues/{number}"));
        show(world, number, &odd)?;
        world.expect(0, &["ingest", "gh", "widgets", &number.to_string()])?;
    }
    let folder = world.home().join("specs/widgets");
    let mut specs = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        specs.push(json!([name, fs::read_to_string(&path)?]));
    }
    specs.sort_by_key(ToString::to_string);
    world.notes.insert("specs".into(), json!(specs));

    // The issue becomes a run and a pull request that closes it.
    world.expect(0, &["run", &spec])?;
    let run = world.newest_run()?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn ingest_refused(world: &mut World) -> Result<()> {
    world.full_text = true;
    let ingest = ["ingest", "gh", "widgets", "7"];
    world.refused("no such issue", &ingest)?;
    let cases = [
        ("an untrusted author", "user", json!({"login": "mallory"})),
        (
            "an author who looks like a trusted one",
            "user",
            json!({"login": "\u{43e}cto"}),
        ),
        (
            "an author with a strange name",
            "user",
            json!({"login": "octo/x"}),
        ),
        ("no author", "user", Value::Null),
        ("a closed issue", "state", json!("closed")),
        ("a pull request", "pull_request", json!({})),
        ("another number", "number", json!(8)),
        ("a number that is a text", "number", json!("7")),
        (
            "the address of another repo",
            "html_url",
            json!("https://github.com/acme/gadgets/issues/7"),
        ),
        ("an empty title", "title", json!(" ")),
        ("a title of two lines", "title", json!("a\nb")),
        (
            "a title with another line end",
            "title",
            json!("a\u{2028}b"),
        ),
        (
            "a title with a control character",
            "title",
            json!("a\u{1b}b"),
        ),
        ("a title that is a number", "title", json!(1)),
        (
            "a private path in the title",
            "title",
            json!("Move ~/notes/x"),
        ),
        ("no body", "body", Value::Null),
        ("a body with a NUL byte", "body", json!("a\u{0}b")),
        ("a body with a control character", "body", json!("a\u{8}b")),
        (
            "a body that is too long",
            "body",
            json!("\u{e9}".repeat(40_000)),
        ),
        (
            "a private path in the body",
            "body",
            json!("## Why\n\nSee /Users/someone/a.txt.\n"),
        ),
        ("no date", "updated_at", json!("")),
    ];
    for (label, key, value) in cases {
        let mut changed = issue(7);
        changed[key] = value;
        show(world, 7, &changed)?;
        world.refused(label, &ingest)?;
    }
    show(world, 7, &json!([]))?;
    world.refused("an answer that is no issue", &ingest)?;
    world.plan(json!({"gh api repos/acme/widgets/issues/7": {"stdout": "<html>"}}))?;
    world.refused("an answer that is no JSON", &ingest)?;
    world.plan(json!({}))?;

    show(world, 7, &issue(7))?;
    world.config["intake"] = json!({"trusted_authors": ["mallory"]});
    world.write_config()?;
    world.refused("an owner who is not trusted", &ingest)?;
    world.config["intake"] = json!({"trusted_authors": []});
    world.write_config()?;
    world.refused("nobody is trusted", &ingest)?;
    world.config["intake"] = json!({"trusted_authors": ["mallory", "OCTO"]});
    world.write_config()?;
    world.expect(0, &ingest)?;

    world.refused("a repo without a config", &["ingest", "gh", "missing", "7"])?;
    // A token without a known form is masked because hStack knows it, also where a text is cut.
    let token = "opaque-Value-9f3c2a7d5b1e8064";
    world.forge(|forge| forge["token"] = json!(token))?;
    let around = format!("{}{token}{}", "x".repeat(1000), "y".repeat(480));
    for (label, answer) in [
        (
            "a long error with the token",
            json!({"exit": 1, "stderr": around}),
        ),
        (
            "an answer with the token that is no JSON",
            json!({"stdout": format!("not JSON {token}")}),
        ),
    ] {
        world.plan(json!({"gh api repos/acme/widgets/issues/7": answer}))?;
        world.refused(label, &ingest)?;
    }
    let other = "https://gitlab.com/acme/widgets.git";
    world.git(&world.owner(), &["remote", "set-url", "origin", other])?;
    world.refused("an origin that is not on GitHub", &ingest)?;
    Ok(())
}

/// The error text of a program goes through the mask that hides secrets everywhere.
fn secrets_in_shown_text(world: &mut World) -> Result<()> {
    let texts = [
        "token ghp_abcdefghijklmnopqrstuvwxyz0123",
        "pat github_pat_11ABCDEFG0123456789_xyz",
        "key sk-ant-api03-abcdefghijk",
        "google AIzaSyA1234567890abcdef",
        "aws AKIAIOSFODNN7EXAMPLE",
        "Authorization: Bearer abc.def.ghijklmnop",
        "curl https://x?token=s3cr3tvalue&b=1",
        "api_key = hunter2hunter2",
        "password=\"two words\"",
        "password=\"abc\\\"secret_tail\"",
        "token = 'it\\'s_secret'",
        "{\"ANTHROPIC_API_KEY\": \"short-key\", \"ok\": 1}",
        "{\"token\": null, \"ok\": 1}",
        "gh auth --with-token s3cr3tflag",
        "run --api-key=flagSecret789 now",
        "cmd --password 'quoted flag secret'",
        "clone https://oauth2:p4ssw0rd@github.com/o/r.git",
        "-----BEGIN RSA PRIVATE KEY-----\nMIIabc\n-----END RSA PRIVATE KEY-----\nafter",
        "password:\nhunter2\nafter",
        "dump x\u{0}ghp_abcdefgh1234 end",
        "a PASS\u{0}WORD=hunter2 b\nafter",
        "field \u{fffd}password\u{fffd}: is required\nafter",
        "input_tokens: 120, max_tokens=100, commit=4ae13bbf, risk-assessment done",
    ];
    for text in texts {
        let failed = json!({"exit": 1, "stderr": text});
        world.plan(json!({"gh api repos/acme/widgets/issues/7": failed}))?;
        world.refused(text, &["ingest", "gh", "widgets", "7"])?;
    }
    world.plan(json!({}))?;

    // hStack writes a command in the report of a red Tier 1.
    world.config["verification"]["tier1_commands"] =
        json!([["widget", "check", "--password", "it's a b", "a b"]]);
    world.config["budgets"]["max_fix_rounds"] = json!(0);
    world.claude(json!({"builder-1": {"edits": {"src/app.txt": "BROKEN\n"}}}))?;
    world.run_to("BLOCKED_CIRCUIT_BREAKER")?;
    Ok(())
}
