//! Configs, specs, origins and command lines that hStack refuses.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use anyhow::{Result, ensure};
use factory_scenarios::{Scenario, Spec, World};
use serde_json::{Value, json};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "refused_repo_config",
        play: repo_config,
    },
    Scenario {
        name: "refused_drivers_and_budgets",
        play: drivers_and_budgets,
    },
    Scenario {
        name: "refused_setup_and_verification",
        play: setup_and_verification,
    },
    Scenario {
        name: "refused_spec",
        play: specs,
    },
    Scenario {
        name: "spec_with_every_key",
        play: spec_with_every_key,
    },
    Scenario {
        name: "private_paths_in_a_spec",
        play: private_paths,
    },
    Scenario {
        name: "refused_origin",
        play: origins,
    },
    Scenario {
        name: "command_lines",
        play: command_lines,
    },
    Scenario {
        name: "home_folders",
        play: home_folders,
    },
    Scenario {
        name: "refused_playbook",
        play: refused_playbook,
    },
    Scenario {
        name: "refused_empty_test_paths",
        play: refused_empty_test_paths,
    },
    Scenario {
        name: "refused_bad_test_paths",
        play: refused_bad_test_paths,
    },
    Scenario {
        name: "refused_unknown_skill",
        play: refused_unknown_skill,
    },
    Scenario {
        name: "refused_repeated_skill",
        play: refused_repeated_skill,
    },
    Scenario {
        name: "new_keys_accepted",
        play: new_keys_accepted,
    },
    Scenario {
        name: "tool_dirs_refusals",
        play: tool_dirs_refusals,
    },
    Scenario {
        name: "tool_dirs_accepted",
        play: tool_dirs_accepted,
    },
];

/// Reads the repo config first, and then finds no hidden set.
const READ_CONFIG: [&str; 3] = ["check-holdout", "widgets", "no-set"];

/// Put each value in the place of one key and note how the config is refused.
fn refuse_values(world: &mut World, cases: &[(&str, &str, Value)]) -> Result<()> {
    let usual = world.config.clone();
    for (table, key, value) in cases {
        if table.is_empty() {
            world.config[key] = value.clone();
        } else {
            world.config[table][key] = value.clone();
        }
        world.write_config()?;
        world.refused(&format!("[{table}] {key} = {value}"), &READ_CONFIG)?;
        world.config = usual.clone();
    }
    world.write_config()
}

fn repo_config(world: &mut World) -> Result<()> {
    world.full_text = true;
    refuse_values(
        world,
        &[
            ("", "forge_account", Value::Null),
            ("", "colour", json!("red")),
            ("", "drivers", json!("claude")),
            ("", "budgets", Value::Null),
            ("", "repo_id", json!("Widgets")),
            ("", "repo_id", json!("gadgets")),
            ("", "repo_id", json!(7)),
            ("", "repo_path", json!("owner")),
            ("", "repo_path", json!(" ")),
            ("", "toolchain_path", json!("bin\u{0}")),
            ("", "default_base_branch", json!("-f")),
            ("", "default_base_branch", json!("my branch")),
            ("", "forge_account", json!("octo\u{7}cat")),
            ("intake", "trusted_authors", json!(["-octo"])),
            ("intake", "trusted_authors", json!("octo")),
            ("intake", "authors", json!([])),
        ],
    )?;
    let path = "home/.hstack/repos/widgets.toml";
    world.write_file(path, "repo_id = \n")?;
    world.refused("no TOML", &READ_CONFIG)?;
    fs::write(world.root().join(path), b"repo_id = \"\xff\"\n")?;
    let done = world.start(&READ_CONFIG)?.finish()?;
    ensure!(done.exit == 1, "a config that is no UTF-8 is accepted");
    fs::remove_file(world.root().join(path))?;
    world.refused("no config", &READ_CONFIG)
}

fn drivers_and_budgets(world: &mut World) -> Result<()> {
    world.full_text = true;
    let home = world.home();
    let hidden = world.user_home().join(".SSH");
    fs::create_dir_all(world.user_home().join(".ssh"))?;
    #[cfg(target_os = "linux")]
    std::os::unix::fs::symlink(world.user_home().join(".ssh"), &hidden)?;
    let odd = world.root().join("odd\"name");
    fs::create_dir_all(&odd)?;
    let dirs = |path: &dyn AsRef<OsStr>| json!([path.as_ref().to_string_lossy()]);
    refuse_values(
        world,
        &[
            ("drivers", "builder_driver", json!("codex")),
            ("drivers", "builder_model", json!("gemini-4-neon")),
            ("drivers", "builder_model", json!("opus")),
            ("drivers", "builder_model", json!("claude-opus 5")),
            ("drivers", "builder_effort", json!("max")),
            ("drivers", "verifier_effort", Value::Null),
            ("drivers", "verifier_model", json!("claude-opus-5-6")),
            ("drivers", "allow_same_vendor_verifier", json!("yes")),
            ("drivers", "temperature", json!(1)),
            ("drivers", "read_only_dirs", json!(["crates/lib"])),
            ("drivers", "read_only_dirs", json!(["/no/such/folder"])),
            ("drivers", "read_only_dirs", json!(["~"])),
            ("drivers", "read_only_dirs", dirs(&home)),
            ("drivers", "read_only_dirs", dirs(&home.join("repos"))),
            ("drivers", "read_only_dirs", dirs(&world.owner())),
            ("drivers", "read_only_dirs", dirs(&hidden)),
            ("drivers", "read_only_dirs", dirs(&odd)),
            ("budgets", "max_fix_rounds", json!(-1)),
            ("budgets", "max_fix_rounds", json!(1.5)),
            ("budgets", "max_fix_rounds", json!(true)),
            ("budgets", "max_builder_turns", json!(0)),
            ("budgets", "max_builder_turns", json!("30")),
            ("budgets", "max_builder_budget_usd", json!(0)),
            ("budgets", "max_builder_budget_usd", json!("5")),
            ("budgets", "max_worker_timeout_s", json!(0)),
        ],
    )?;
    world.use_agy_only();
    let library = world.root().join("library");
    fs::create_dir_all(&library)?;
    refuse_values(world, &[("drivers", "read_only_dirs", dirs(&library))])?;
    let text = fs::read_to_string(home.join("repos/widgets.toml"))?;
    for number in ["inf", "nan"] {
        let changed = text.replace(
            "max_builder_budget_usd = 5.0",
            &format!("max_builder_budget_usd = {number}"),
        );
        ensure!(changed != text, "the budget is written in another way");
        world.write_file("home/.hstack/repos/widgets.toml", &changed)?;
        world.refused(&format!("a budget of {number}"), &READ_CONFIG)?;
    }
    Ok(())
}

fn setup_and_verification(world: &mut World) -> Result<()> {
    world.full_text = true;
    let env = |name: &str, value: &str| json!({name: value});
    refuse_values(
        world,
        &[
            ("setup", "deps_cache_dir", json!("cache")),
            ("setup", "lockfiles", json!(["/package-lock.json"])),
            ("setup", "lockfiles", json!(["../package-lock.json"])),
            ("setup", "lockfiles", json!(["app//package-lock.json"])),
            ("setup", "lockfiles", json!(["app\\package-lock.json"])),
            ("setup", "lockfiles", json!("package-lock.json")),
            ("setup", "install_commands", json!([[]])),
            ("setup", "install_commands", json!(["make"])),
            ("setup", "install_commands", json!([["make", ""]])),
            ("setup", "cache_dirs", json!([".tools/bin"])),
            ("setup", "cache_dirs", json!([".tools", ".tools"])),
            ("setup", "env", json!(["A=1"])),
            ("setup", "env", env("PATH", "x")),
            ("setup", "env", env("A-B", "x")),
            ("setup", "env", env("A", "/usr/lib")),
            ("setup", "env", env("A", "{home}/../x")),
            ("setup", "env", env("A", "x{tmp}")),
            ("setup", "env", env("A", "$HOME")),
            ("verification", "tier1_commands", json!([])),
            ("verification", "tier1_commands", Value::Null),
            ("verification", "protected_paths", json!(["."])),
            ("verification", "protected_paths", json!([" config"])),
            ("verification", "protected_existing_paths", json!([1])),
            ("verification", "protected_package_json_keys", json!([" "])),
            ("verification", "sandbox_allow", json!(["internet"])),
            ("verification", "format_commands", json!([["\u{0}"]])),
        ],
    )?;
    world.config["setup"]["install_commands"] = json!([]);
    refuse_values(world, &[("setup", "cache_dirs", json!([".tools"]))])
}

fn specs(world: &mut World) -> Result<()> {
    world.full_text = true;
    let head = "id: wi-1\nrepo: widgets\ntitle: Greet\n";
    let with = |line: &str| format!("---\n{head}{line}\n---\nBecause.\n");
    let whole = |front: &str| format!("---\n{front}---\nBecause.\n");
    let cases = [
        ("an empty file", String::new()),
        ("no front matter", "# Greet\n".into()),
        ("front matter that does not end", format!("---\n{head}")),
        ("no body", format!("---\n{head}---\n\n  \n")),
        ("no title", whole("id: wi-1\nrepo: widgets\n")),
        ("an unknown key", with("priority: high")),
        ("a key two times", with("title: Again")),
        ("an empty value", with("base_branch:")),
        ("a line that is no key", with("just text")),
        ("a NUL byte", with("base_branch: a\u{0}b")),
        ("quotes that do not end", with("base_branch: \"main")),
        ("a quote at the end", with("base_branch: main'")),
        ("an unknown escape", with("base_branch: \"a\\qb\"")),
        ("text after a quote", with("base_branch: 'main' x")),
        ("a list that is a text", with("holdouts: greets")),
        ("a list that does not end", with("holdouts: [greets")),
        ("a list with a gap", with("holdouts: [a,,b]")),
        ("text after a list", with("holdouts: [a] b")),
        ("a list in a list", with("holdouts: [a [b]]")),
        ("two values in one item", with("holdouts:\n  - a, b")),
        ("a hidden set two times", with("holdouts: [a, a]")),
        ("a hidden set with a bad name", with("holdouts: [A]")),
        ("an unknown hidden set", with("holdouts: [greets]")),
        ("a base branch that is an option", with("base_branch: -f")),
        ("a base branch with a space", with("base_branch: a b")),
        (
            "an unknown base branch",
            with("base_branch: no-such-branch"),
        ),
        (
            "a protected path outside",
            with("allowed_protected_paths: [../x]"),
        ),
        (
            "a command that is no shell text",
            with("allowed_failing_base_commands:\n  - make \"it"),
        ),
        (
            "a command that Tier 1 does not run",
            with("allowed_failing_base_commands:\n  - make all"),
        ),
        (
            "a command with a secret that Tier 1 does not run",
            with("allowed_failing_base_commands:\n  - make --token=ghp_Heron0123456789abcdef"),
        ),
        (
            "a source that is no issue",
            with("source: https://a.example/1"),
        ),
        (
            "an id that is no slug",
            whole("id: WI 1\nrepo: widgets\ntitle: Greet\n"),
        ),
        (
            "a repo that is no slug",
            whole("id: wi-1\nrepo: ../widgets\ntitle: Greet\n"),
        ),
        (
            "a repo without a config",
            whole("id: wi-1\nrepo: gadgets\ntitle: Greet\n"),
        ),
        (
            "a private path in the title",
            whole("id: wi-1\nrepo: widgets\ntitle: Move ~/notes/x.md\n"),
        ),
    ];
    for (label, text) in cases {
        let spec = world.write_file("specs/refused.md", &text)?;
        world.refused(label, &["run", &spec])?;
    }
    fs::write(world.root().join("specs/refused.md"), b"---\n\xff\n---\n")?;
    let spec = world.root().join("specs/refused.md");
    world.refused("no UTF-8", &["run", &spec.to_string_lossy()])?;
    world.refused("no file", &["run", "specs/missing.md"])
}

/// Every key, in the forms of a list and of a quoted text, with Windows line ends.
fn spec_with_every_key(world: &mut World) -> Result<()> {
    world.add_hidden_set("greets", "hello world\n", &[])?;
    let text = "---\nid: wi_2\nrepo: \"widgets\"\ntitle: \"Say \\\"hello\\\" to the \\\\ world\"\n\
                base_branch: 'main'\nsource: https://github.com/acme/widgets/issues/12\n\
                allowed_protected_paths:\n  - config/settings.yml\n  - 'tests/existing.test.txt'\n\
                \nholdouts: [ 'greets' ]\nallowed_failing_base_commands: [\"widget check\"]\n---\n\
                # Greeting\n\nIt's too short.\n"
        .replace('\n', "\r\n");
    let edits = json!({"src/app.txt": "hello world\n", "config/settings.yml": "level: 2\n",
        "tests/existing.test.txt": "changed\n"});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    let spec = world.write_file("specs/every key.md", &text)?;
    world.expect(0, &["run", &spec])?;
    let run = world.newest_run()?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn private_paths(world: &mut World) -> Result<()> {
    world.full_text = true;
    let mirror = world.mirror().to_string_lossy().into_owned();
    let hidden = [
        "/Users/someone/a.txt",
        "See /home/someone/a.txt, line 3.",
        "/root/a.txt",
        "/tmp/build/a.txt",
        "/private/var/folders/ab/cd",
        "file:///Users/someone/a.txt",
        "C:\\Users\\someone\\a.txt",
        "d:/users/someone",
        "~/notes/a.txt",
        "$HOME/notes",
        "${HOME}/notes",
        "gcc -I/Users/someone/include",
        "/mnt/c/Users/someone/a.txt",
        "/System/Volumes/Data/Users/someone",
        "OUT=/Users/someone/out",
        "(see /Users/someone/a.txt).",
        "**/Users/someone/a.txt**",
        "\"/Users/someone/Application Support/x\"",
        "//Users//someone",
        "x\u{fffd}/Us\u{fffd}ers/someone/a.txt",
        "<b>/Users/someone/a.txt</b>",
        &mirror,
    ];
    let kept = [
        "src/tmp/a.txt and app/Users/list.ts",
        "https://a.example/Users/someone",
        "<repo>/tmp/a.txt",
        "**/tmp/a*.ts",
        "import x from '@/home/page'",
        "/homepage and /usr/lib and /etc/hosts",
        "a ~ b, ~5 and x~/y",
        "s\u{fffd}rc/Users/a.ts",
    ];
    for text in hidden.into_iter().chain(kept) {
        // hStack looks for private paths before it looks at this command.
        let mut spec = Spec::with("allowed_failing_base_commands: [no such command]");
        spec.body = format!("{text}\n\nLater text may name /Users/someone.\n");
        let path = world.write_spec(&spec)?;
        world.refused(text, &["run", &path])?;
    }

    // The place of temporary files is private too, and it can change after the run started.
    let spec = Spec {
        title: "Fix src/cli.ts for /homepage as in /srv/scratch/probe".into(),
        ..Spec::default()
    };
    world.agy(json!({"verifier-1": {"exit": 1}}))?;
    let run = world.run_spec_to(&spec, "BLOCKED_VERIFIER_UNAVAILABLE")?;
    let scratch = [("TMPDIR", OsStr::new("/srv/scratch"))];
    let done = world.hstack_with(&["resume", &run.id], &scratch)?;
    ensure!(done.exit == 1, "the resume ended with {}", done.exit);
    Ok(())
}

fn origins(world: &mut World) -> Result<()> {
    world.full_text = true;
    let spec = world.write_spec(&Spec::default())?;
    let run = ["run", &spec];
    for url in [
        "https://gitlab.example/acme/widgets.git",
        "https://user:hunter2secret@github.com/acme/widgets.git",
        "https://github.com/acme/widgets/tree/main",
        "../widgets.git",
        "ssh://git@github.com/acme/widgets.git",
    ] {
        world.git(&world.owner(), &["remote", "set-url", "origin", url])?;
        world.refused(url, &run)?;
    }
    world.git(&world.owner(), &["remote", "remove", "origin"])?;
    world.refused("no origin", &run)?;
    let good = "https://github.com/acme/widgets.git";
    world.git(&world.owner(), &["remote", "add", "origin", good])?;

    for (label, plan) in [
        (
            "no login",
            json!({"exit": 4, "stderr": "no oauth token for octo\n"}),
        ),
        ("an empty token", json!({"stdout": "\n"})),
        ("two tokens", json!({"stdout": "one\ntwo\n"})),
        (
            "a token that is not ASCII",
            json!({"stdout": "t\u{f6}ken\n"}),
        ),
    ] {
        world.plan(json!({"gh auth token": plan}))?;
        world.refused(label, &run)?;
    }
    let failed = json!({"exit": 128, "stderr": "fatal: unable to access GitHub\n"});
    world.plan(json!({"git fetch": failed}))?;
    world.refused("a fetch that fails", &run)?;
    world.plan(json!({}))?;

    fs::rename(world.mirror(), world.root().join("mirror"))?;
    fs::create_dir_all(world.mirror())?;
    world.refused("a mirror that is no repository", &run)?;
    fs::remove_dir(world.mirror())?;
    world.config["repo_path"] = json!(world.root().join("specs"));
    world.write_config()?;
    world.refused("a repo path without a repository", &run)?;
    let runs = world.runs()?.len();
    ensure!(runs == 0, "{runs} runs were recorded");
    Ok(())
}

fn command_lines(world: &mut World) -> Result<()> {
    let sha = "a".repeat(40);
    let short = "a".repeat(39);
    let id = "some-run";
    let long = "x".repeat(65);
    let refused: &[&[&str]] = &[
        &[],
        &["deploy"],
        &["run"],
        &["run", "a.md", "b.md"],
        &["status", "a", "b"],
        &["status", "--watch", id],
        &["status", "--watch", "--json"],
        &["status", "-x"],
        &["status", "-bad"],
        &["status", "../x"],
        &["status", &long],
        &["publish", id],
        &["publish", id, "--sha", &short],
        &["publish", id, "--sha", "HEAD"],
        &["merge", id],
        &["merge", id, "--sha", ""],
        &["resume"],
        &["close", id],
        &["close", id, "--reason", " "],
        &["close", id, "--reason", "a\nb"],
        &["override-verifier", id, "--sha", &sha],
        &["override-verifier", id, "--reason", "read it"],
        &["ingest"],
        &["ingest", "gitlab", "widgets", "1"],
        &["ingest", "gh", "widgets"],
        &["ingest", "gh", "widgets", "0"],
        &["ingest", "gh", "widgets", "#7"],
        &["ingest", "gh", "Widgets", "7"],
        &["doctor", "--repo", "Widgets"],
        &["check-holdout", "widgets"],
        &["check-holdout", "widgets", "../greets"],
        &["mcp", "extra"],
        &["status", "--home"],
    ];
    for args in refused {
        world.expect(2, args)?;
    }
    for command in [
        "run",
        "status",
        "publish",
        "doctor",
        "resume",
        "override-verifier",
        "merge",
        "close",
        "ingest",
        "mcp",
        "check-holdout",
    ] {
        let done = world.start(&[command, "--help"])?.finish()?;
        ensure!(done.exit == 0, "{command} --help ended with {}", done.exit);
        ensure!(!done.stdout.is_empty(), "{command} --help says nothing");
    }
    let done = world.start(&["--version"])?.finish()?;
    let words: Vec<&str> = done.stdout.split_whitespace().collect();
    ensure!(
        done.exit == 0 && words.len() == 2 && words[0] == "hstack",
        "--version says {:?}",
        done.stdout
    );
    // Commands that name a run which the ledger does not hold.
    world.expect(1, &["status", id])?;
    world.expect(1, &["publish", id, "--sha", &sha])?;
    world.expect(1, &["merge", id, "--sha", &sha])?;
    world.expect(1, &["close", id, "--reason", "not needed"])?;
    let override_it = [
        "override-verifier",
        id,
        "--sha",
        &sha,
        "--reason",
        "read it",
    ];
    world.expect(1, &override_it)?;
    Ok(())
}

fn refused_playbook(world: &mut World) -> Result<()> {
    world.full_text = true;
    let spec = world.write_spec(&Spec::with("playbook: sprint"))?;
    world.refused("a playbook that is not known", &["run", &spec])
}

fn refused_empty_test_paths(world: &mut World) -> Result<()> {
    world.full_text = true;
    world.config["verification"]["test_paths"] = json!([]);
    world.write_config()?;
    world.refused("an empty test paths list", &READ_CONFIG)
}

fn refused_bad_test_paths(world: &mut World) -> Result<()> {
    world.full_text = true;
    world.config["verification"]["test_paths"] = json!(["."]);
    world.write_config()?;
    world.refused("a test path that is not repository-relative", &READ_CONFIG)
}

fn refused_unknown_skill(world: &mut World) -> Result<()> {
    world.full_text = true;
    world.config["skills"] = json!(["rust", "python"]);
    world.write_config()?;
    world.refused("an unknown language skill", &READ_CONFIG)
}

fn refused_repeated_skill(world: &mut World) -> Result<()> {
    world.full_text = true;
    world.config["skills"] = json!(["rust", "rust"]);
    world.write_config()?;
    world.refused("a language skill that is listed twice", &READ_CONFIG)
}

fn both_keys(cases: &mut Vec<(&'static str, &'static str, Value)>, path: &Path) {
    let value = json!([path.to_string_lossy()]);
    cases.push(("", "tool_dirs", value.clone()));
    cases.push(("drivers", "read_only_dirs", value));
}

fn tool_dirs_refusals(world: &mut World) -> Result<()> {
    world.full_text = true;
    let user = world.user_home();
    for folder in [
        ".cargo/bin",
        ".cargo/registry/src",
        ".local/share/mise",
        ".docker",
        ".docker/sub",
        ".kube",
        ".password-store",
        ".gemini/antigravity-cli",
        ".rustup/toolchains",
        ".nvm/versions",
    ] {
        fs::create_dir_all(user.join(folder))?;
    }
    // The credential and keyring paths do not exist yet, but their parents are refused.
    let mut missing = Vec::new();
    for folder in [".cargo", ".local", ".local/share"] {
        both_keys(&mut missing, &user.join(folder));
        missing.push(("", "toolchain_path", json!(user.join(folder))));
    }
    // Also a folder that is not there yet, and a way through one that is not there.
    for folder in [".aws/bin", ".gnupg", "no-such-folder/../.docker"] {
        missing.push(("", "toolchain_path", json!(user.join(folder))));
    }
    let hidden_tests = world.home().join("holdouts");
    missing.push(("", "toolchain_path", json!(hidden_tests)));
    missing.push(("", "toolchain_path", json!(world.home())));
    missing.push(("", "toolchain_path", json!(user)));
    refuse_values(world, &missing)?;
    for folder in [
        ".local/share/keyrings",
        ".cargo/credentials.toml",
        ".cargo/credentials",
    ] {
        fs::create_dir_all(user.join(folder))?;
    }
    let mut present = Vec::new();
    for folder in [
        ".gemini",
        ".gemini/antigravity-cli",
        ".docker",
        ".docker/sub",
        ".kube",
        ".password-store",
        ".local/share/keyrings",
        ".cargo/credentials.toml",
        ".cargo/credentials",
    ] {
        both_keys(&mut present, &user.join(folder));
    }
    present.push(("", "tool_dirs", json!(["relative"])));
    present.push(("", "tool_dirs", json!(["/no/such/folder"])));
    present.push(("", "tool_dirs", json!(["~"])));
    present.push(("", "tool_dirs", json!(["~/no-such-folder"])));
    present.push(("", "tool_dirs", json!([world.owner().to_string_lossy()])));
    present.push((
        "",
        "tool_dirs",
        json!([
            user.join(".rustup").to_string_lossy(),
            user.join(".rustup").to_string_lossy()
        ]),
    ));
    present.push((
        "",
        "tool_dirs",
        json!([
            user.join(".rustup").to_string_lossy(),
            user.join(".rustup/toolchains").to_string_lossy()
        ]),
    ));
    present.push((
        "",
        "tool_dirs",
        json!([
            user.join(".rustup/toolchains").to_string_lossy(),
            user.join(".rustup").to_string_lossy()
        ]),
    ));
    refuse_values(world, &present)
}

fn tool_dirs_accepted(world: &mut World) -> Result<()> {
    let user = world.user_home();
    for folder in [
        ".rustup",
        ".cargo/bin",
        ".cargo/registry/src",
        ".local/share/mise",
        ".nvm/versions",
    ] {
        fs::create_dir_all(user.join(folder))?;
    }
    world.config["tool_dirs"] = json!([
        "~/.rustup",
        "~/.cargo/bin",
        "~/.cargo/registry/src",
        "~/.local/share/mise",
        "~/.nvm/versions",
    ]);
    world.write_config()?;
    world.add_hidden_set("greets", "hello world\n", &[])?;
    let edits = json!({"src/app.txt": "hello world\n"});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    let spec = world.write_spec(&Spec::with("playbook: feature"))?;
    world.expect(0, &["run", &spec])?;
    let run = world.newest_run()?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

/// All three new keys are present, and a run still goes to a pull request.
fn new_keys_accepted(world: &mut World) -> Result<()> {
    world.config["skills"] = json!(["rust", "typescript", "kotlin", "swift", "sql"]);
    world.config["verification"]["test_paths"] = json!(["tests/**", "**/*_test.rs"]);
    world.add_hidden_set("greets", "hello world\n", &[])?;
    let edits = json!({"src/app.txt": "hello world\n"});
    world.claude(json!({"builder-1": {"edits": edits}}))?;
    let spec = world.write_spec(&Spec::with("playbook: feature"))?;
    world.expect(0, &["run", &spec])?;
    let run = world.newest_run()?;
    world.then(0, "publish", &run, "PR_OPENED")?;
    Ok(())
}

fn home_folders(world: &mut World) -> Result<()> {
    let none = OsStr::new("");
    let other = world.root().join("other").to_string_lossy().into_owned();
    let in_tilde = OsStr::new("~/from-tilde");
    world.expect(0, &["--home", &other, "status"])?;
    world.expect(0, &["status", "--home", &other])?;
    world.expect(0, &["--home", "/no/such/home", "status", "--home", &other])?;
    world.expect(0, &["--home", "~/from-option", "status"])?;
    world.expect(0, &["--home", "relative", "status"])?;
    world.hstack_with(&["status"], &[("HSTACK_HOME", in_tilde)])?;
    world.hstack_with(&["status"], &[("HSTACK_HOME", none)])?;
    // A read-only view makes no ledger.
    world.expect(0, &["status", "--json", "--home", "empty"])?;
    let made = world.root().join("empty").exists();
    ensure!(!made, "a read-only view made a home folder");
    Ok(())
}
