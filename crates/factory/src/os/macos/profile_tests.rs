//! The text of both profiles, without a start of `sandbox-exec`.

use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

use super::*;
use crate::os::testing::{Recorded, ask_python, make_link, portable, with_names};

#[path = "../../../tests/support/mod.rs"]
mod support;

const LOCKS: [&str; 2] = [".oauth_refresh.lock", ".storage-write.lock"];

/// The rules that the driver for `claude` asks for, in `home`.
fn user_home(home: &Path) -> Login {
    Login::UserHome {
        read: vec![home.join(".claude.json")],
        locks: LOCKS
            .iter()
            .map(|name| home.join(".claude").join(name))
            .collect(),
    }
}

/// The folders of a run, as 0.3.1 lays them out in the home of the owner.
struct Layout {
    _folder: TempDir,
    /// Leads through a link, because macOS keeps its folders for temporary files behind one.
    root: PathBuf,
}

impl Layout {
    fn new() -> Self {
        let folder = tempdir().unwrap();
        let real = resolve(folder.path());
        fs::create_dir(real.join("real")).unwrap();
        make_link(Path::new("real"), &real.join("link"));
        let layout = Self {
            root: real.join("link"),
            _folder: folder,
        };
        for folder in [
            "owner/.hstack/work/run-1",
            "owner/.hstack/work/run 1 (x) it's; ü $HOME #|",
            "owner/.hstack/runs/run-1/attempts/builder-1/tmp",
            "owner/.hstack/runs/run-1/attempts/builder-1/home",
            "owner/.local/bin",
            "owner/.local/share/cli/versions",
            "owner/.cargo/registry/src/axum-0.8.1",
            "tmp",
        ] {
            fs::create_dir_all(layout.at(folder)).unwrap();
        }
        fs::write(layout.at("owner/.local/share/cli/versions/9.9.9"), "").unwrap();
        for (target, link) in [
            ("../share/cli/versions/9.9.9", "owner/.local/bin/cli"),
            ("owner/.hstack/work/run-1", "clone link"),
            ("owner/.cargo", "cargo"),
            ("owner", "owner link"),
            ("bad\"target", "bad link"),
        ] {
            make_link(Path::new(target), &layout.at(link));
        }
        layout
    }

    fn at(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn worker(&self, login: Option<Login>) -> WorkerCage {
        let attempt = self.at("owner/.hstack/runs/run-1/attempts/builder-1");
        WorkerCage {
            workspace: self.at("owner/.hstack/work/run-1"),
            workspace_access: Access::ReadWrite,
            tmp: attempt.join("tmp"),
            home: if login.is_some() {
                self.at("owner")
            } else {
                attempt.join("home")
            },
            login: login.unwrap_or(Login::OwnHome),
            programs: vec![self.at("owner/.local/bin/cli")],
            read_files: Vec::new(),
            read_dirs: Vec::new(),
        }
    }

    fn workers(&self) -> [WorkerCage; 2] {
        [
            self.worker(None),
            self.worker(Some(user_home(&self.at("owner")))),
        ]
    }

    fn check(&self, allow: &[SandboxAllow]) -> CheckCage {
        CheckCage {
            checkout: self.at("owner/.hstack/work/run-1"),
            tmp: self.at("tmp"),
            hidden_home: self.at("owner"),
            allow: allow.to_vec(),
        }
    }
}

fn shown(profile: Result<String, CageError>) -> Value {
    match profile {
        Ok(text) => json!({"text": text}),
        Err(error) => json!({"error": error.to_string()}),
    }
}

const WRITE_WITH_PYTHON: &str = "import json, sys
from pathlib import Path
from factory.gates import build_sandbox_profile
from factory.sandbox import build_worker_profile
def paths(names):
    return [Path(name) for name in names]
def write(case):
    if 'cli' in case:
        return build_worker_profile(case['cli'], workspace_dir=Path(case['workspace']),
            tmp_dir=Path(case['tmp']), home_dir=Path(case['home']),
            binaries=paths(case['programs']), read_files=paths(case['read_files']),
            read_dirs=paths(case['read_dirs']), read_only_workspace=case['read_only'])
    return build_sandbox_profile(Path(case['checkout']), Path(case['tmp']),
        tuple(case['allow']), home_dir=Path(case['home']),
        darwin_temp_dir=Path(case['user_tmp']) if case['user_tmp'] else None)
answers = []
for case in json.load(open(json.loads(sys.argv[1]))):
    try:
        answers.append({'text': write(case)})
    except ValueError as error:
        answers.append({'error': str(error)})
print(json.dumps(answers))";

/// Compares with 0.3.1. Gives how many cases both wrote a profile for, and how many both refused.
fn compare(test: &str, layout: &Layout, cases: Vec<(Value, Value)>) -> (usize, usize) {
    let (questions, answers): (Vec<Value>, Vec<Value>) = cases.into_iter().unzip();
    let ask = || {
        let folder = tempdir().unwrap();
        let file = folder.path().join("cases.json");
        fs::write(&file, json!(questions).to_string()).unwrap();
        by_line(layout, &ask_python(WRITE_WITH_PYTHON, &json!(file)))
    };
    let shown = by_line(layout, &json!(answers));
    Recorded::of(&format!("profiles/{test}")).check(test, &shown, ask);
    let written = answers.iter().filter(|answer| answer["text"].is_string());
    let written = written.count();
    (written, answers.len() - written)
}

/// Each line of the profiles once, and for each profile the numbers of its lines. A refusal has
/// one line.
fn by_line(layout: &Layout, answers: &Value) -> Value {
    let real = resolve(&layout.root);
    let user_tmp = user_temporary_folder().unwrap();
    let names = [
        (&real, "$ROOT/real"),
        (&layout.root, "$ROOT/link"),
        (&user_tmp, "$USER_TMP"),
    ];
    let names = names.map(|(from, to)| (from.to_str().unwrap(), to));
    let mut lines: Vec<String> = Vec::new();
    let mut number_of = |line: &str| {
        let known = lines.iter().position(|known| known == line);
        known.unwrap_or_else(|| {
            lines.push(line.to_owned());
            lines.len() - 1
        })
    };
    let mut profiles = Vec::new();
    for answer in answers.as_array().unwrap() {
        let shown = |text: &Value| {
            let text = portable(text.as_str().unwrap(), &[&real, &user_tmp]);
            with_names(&json!(text), &names)
                .as_str()
                .unwrap()
                .to_owned()
        };
        let numbers: Vec<usize> = match answer.get("error") {
            Some(error) => vec![number_of(&format!("refused: {}", shown(error)))],
            None => shown(&answer["text"])
                .split('\n')
                .map(&mut number_of)
                .collect(),
        };
        profiles.push(numbers);
    }
    json!({"lines": lines, "profiles": profiles})
}

fn ask_worker(cage: &WorkerCage) -> (Value, Value) {
    let question = json!({
        "cli": if cage.login == Login::OwnHome { "agy" } else { "claude" },
        "workspace": cage.workspace,
        "tmp": cage.tmp,
        "home": cage.home,
        "programs": cage.programs,
        "read_files": cage.read_files,
        "read_dirs": cage.read_dirs,
        "read_only": cage.workspace_access == Access::ReadOnly,
    });
    (question, shown(worker_profile(cage)))
}

fn ask_check(cage: &CheckCage, user_tmp: Option<&Path>) -> (Value, Value) {
    let question = json!({
        "checkout": cage.checkout,
        "tmp": cage.tmp,
        "home": cage.hidden_home,
        "allow": cage.allow,
        "user_tmp": user_tmp,
    });
    let answer = match user_tmp {
        Some(folder) => check_profile(cage, || Ok(folder.to_owned())),
        None => check_profile(cage, user_temporary_folder),
    };
    (question, shown(answer))
}

#[test]
fn a_worker_profile_equals_that_of_python() {
    let layout = Layout::new();
    let at = |name: &str| layout.at(name);
    let workspaces = [
        at("owner/.hstack/work/run-1"),
        at("owner/.hstack/work/run 1 (x) it's; ü $HOME #|"),
        at("clone link"),
        at("clone link/../run 1 (x) it's; ü $HOME #|/deep/er"),
        at("owner link/.hstack/./work/gone/../new"),
        "/private/tmp/no such/folder".into(),
    ];
    let program_sets = [
        vec![at("owner/.local/bin/cli")],
        vec![
            at("owner/.local/share/../bin/cli"),
            "/usr/bin/env".into(),
            "/bin/sh".into(),
            "/usr/bin/env".into(),
        ],
    ];
    let file_sets = [
        vec![],
        vec![
            at("owner/.hstack/runs/run-1/attempts/builder-1/verdict.schema.json"),
            at("clone link/brief.md"),
            "/etc/hosts".into(),
        ],
    ];
    let dir_sets = [
        vec![],
        vec![at("cargo/registry/src/axum-0.8.1"), at("tmp"), at("tmp")],
    ];
    let mut cases = Vec::new();
    for mut cage in layout.workers() {
        let homes = [cage.home.clone(), at("owner link")];
        for workspace in &workspaces {
            for programs in &program_sets {
                for files in &file_sets {
                    for dirs in &dir_sets {
                        for access in [Access::ReadWrite, Access::ReadOnly] {
                            for home in &homes {
                                cage.workspace.clone_from(workspace);
                                cage.programs.clone_from(programs);
                                cage.read_files.clone_from(files);
                                cage.read_dirs.clone_from(dirs);
                                cage.workspace_access = access;
                                cage.home.clone_from(home);
                                if cage.login != Login::OwnHome {
                                    cage.login = user_home(home);
                                }
                                cases.push(ask_worker(&cage));
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(compare("worker", &layout, cases), (384, 0));
}

#[test]
fn no_rule_of_a_worker_holds_for_every_path() {
    let layout = Layout::new();
    let login = Login::UserHome {
        read: Vec::new(),
        locks: Vec::new(),
    };
    let rules = worker_profile(&layout.worker(Some(login))).unwrap();
    for rule in rules.lines().filter(|rule| rule.starts_with("(allow file")) {
        assert!(
            rule.contains("(literal \"") || rule.contains("(subpath \""),
            "{rule}"
        );
    }
    assert!(matches!(literals([]), Err(CageError::NoPath)));
}

#[test]
fn a_worker_cage_is_refused_as_in_python() {
    let layout = Layout::new();
    let mut cases = Vec::new();
    for cage in layout.workers() {
        let mut add = |change: &dyn Fn(&mut WorkerCage)| {
            let mut changed = cage.clone();
            change(&mut changed);
            cases.push(ask_worker(&changed));
        };
        for bad in [
            "q\"uote",
            "back\\slash",
            "new\nline",
            "return\r",
            "nul\0byte",
            "bad link",
        ] {
            let bad = layout.at(bad);
            add(&|cage| cage.workspace = bad.join("a"));
            add(&|cage| cage.tmp = bad.join("a"));
            add(&|cage| cage.home = bad.join("a"));
            add(&|cage| cage.programs.push(bad.clone()));
            add(&|cage| cage.read_files.push(bad.clone()));
            add(&|cage| cage.read_dirs.push(bad.clone()));
        }
        for holds_home in [
            cage.home.clone(),
            cage.home.join(".."),
            "/".into(),
            layout.at("owner link"),
        ] {
            add(&|cage| cage.workspace.clone_from(&holds_home));
            add(&|cage| cage.tmp.clone_from(&holds_home));
            add(&|cage| cage.read_dirs.push(holds_home.clone()));
        }
        add(&|cage| cage.programs.clear());
    }
    assert_eq!(compare("worker_refused", &layout, cases), (0, 98));
}

#[test]
fn a_check_profile_equals_that_of_python() {
    let layout = Layout::new();
    let user_tmp = Path::new("/private/var/folders/a+b/us[er]1/T (x)");
    let mut cases = Vec::new();
    // Each choice of the six rules that a repo can ask for.
    for choice in 0..1 << SandboxAllow::ALL.len() {
        let entries = SandboxAllow::ALL.iter().enumerate();
        let chosen = entries.filter(|(number, _)| choice >> number & 1 == 1);
        let allow: Vec<SandboxAllow> = chosen.map(|(_, entry)| *entry).collect();
        cases.push(ask_check(&layout.check(&allow), Some(user_tmp)));
    }
    let all = layout.check(SandboxAllow::ALL);
    let mut asks_macos = all.clone();
    asks_macos.hidden_home = "/Users/nobody at all".into();
    cases.push(ask_check(&asks_macos, None));
    for (checkout, tmp) in [
        ("clone link", "tmp"),
        ("clone link/../run 1 (x) it's; ü $HOME #|", "owner/.hstack"),
        ("tmp", "tmp"),
        ("gone/deep", "owner link/.hstack/work"),
    ] {
        let mut cage = all.clone();
        cage.checkout = layout.at(checkout);
        cage.tmp = layout.at(tmp);
        cases.push(ask_check(&cage, Some(user_tmp)));
        cage.hidden_home = layout.at("owner link");
        cases.push(ask_check(&cage, Some(user_tmp)));
    }
    assert_eq!(compare("check", &layout, cases), (64 + 1 + 8, 0));
}

#[test]
fn a_check_cage_is_refused_as_in_python() {
    let layout = Layout::new();
    let user_tmp = Path::new("/private/var/folders/ab/user1/T");
    let mut cases = Vec::new();
    let mut add = |change: &dyn Fn(&mut CheckCage), user_tmp: &Path| {
        let mut cage = layout.check(SandboxAllow::ALL);
        change(&mut cage);
        cases.push(ask_check(&cage, Some(user_tmp)));
    };
    for bad in [
        "q\"uote",
        "back\\slash",
        "new\nline",
        "return\r",
        "bad link",
    ] {
        let bad = layout.at(bad);
        add(&|cage| cage.checkout.clone_from(&bad), user_tmp);
        add(&|cage| cage.tmp.clone_from(&bad), user_tmp);
        add(&|cage| cage.hidden_home.clone_from(&bad), user_tmp);
        add(&|_| (), &bad);
    }
    for holds_home in ["owner", "owner link", "owner/..", "."] {
        let holds_home = layout.at(holds_home);
        add(&|cage| cage.checkout.clone_from(&holds_home), user_tmp);
        add(&|cage| cage.tmp.clone_from(&holds_home), user_tmp);
        add(&|_| (), &holds_home);
    }
    add(&|_| (), &layout.at("owner/T"));
    assert_eq!(compare("check_refused", &layout, cases), (0, 33));
}

/// Both profiles as text to read.
#[test]
fn the_profiles_are_these() {
    let mut layout = Layout::new();
    layout.root = resolve(&layout.root);
    let [own_home, mut user_home] = layout.workers();
    user_home.workspace_access = Access::ReadOnly;
    user_home.read_files = vec![layout.at("tmp/brief.md")];
    user_home.read_dirs = vec![layout.at("cargo/registry/src/axum-0.8.1")];
    let check = check_profile(&layout.check(SandboxAllow::ALL), || {
        Ok("/private/var/folders/a+b/T".into())
    });
    let profiles = [worker_profile(&own_home), worker_profile(&user_home), check];
    let expected = [
        include_str!("profiles/own_home.sb"),
        include_str!("profiles/user_home.sb"),
        include_str!("profiles/check.sb"),
    ];
    for (profile, expected) in profiles.into_iter().zip(expected) {
        let text = portable(&profile.unwrap(), &[&layout.root]);
        assert_eq!(
            text.replace(layout.root.to_str().unwrap(), "{root}"),
            expected
        );
    }
}

#[test]
fn the_rules_are_written_to_a_file_beside_the_run() {
    let layout = Layout::new();
    let cage = Cage::Check(layout.check(&[]));
    cage.ready(&layout.at("tmp/profile")).unwrap();
    let written = fs::read_to_string(layout.at("tmp/profile.sb")).unwrap();
    let expected = check_profile(&layout.check(&[]), user_temporary_folder);
    assert_eq!(written, expected.unwrap());
    let missing = cage.ready(&layout.at("gone/profile"));
    assert!(matches!(missing.err().unwrap(), CageError::File(_)));
}

#[test]
fn a_path_that_could_end_its_quotes_is_refused() {
    for good in ["/a b/it's; ü $HOME #|()", "/漢字"] {
        assert!(check_path(Path::new(good)).is_ok(), "{good}");
    }
    for bad in ["/q\"", "/b\\", "/n\n", "/r\r", "/z\0"] {
        let refused = check_path(Path::new(bad)).unwrap_err();
        assert!(matches!(refused, CageError::UnsafePath(path) if path == bad));
    }
    use std::os::unix::ffi::OsStrExt;
    assert!(check_path(Path::new(OsStr::from_bytes(b"/\xff"))).is_err());
}

fn path_list(args: &Value, key: &str) -> Result<Vec<PathBuf>, String> {
    support::arg(args, key)
        .as_array()
        .ok_or_else(|| format!("{key} is not a list"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(PathBuf::from)
                .ok_or_else(|| format!("{key} holds a non-string"))
        })
        .collect()
}

fn tier1_cage_dispatch(_call: &str, args: &Value) -> Result<Value, String> {
    let words: Vec<String> = support::arg(args, "sandbox_allow")
        .as_array()
        .ok_or_else(|| "sandbox_allow is not a list".to_owned())?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "sandbox_allow entry is not a string".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let mut allow = Vec::with_capacity(words.len());
    let mut unknown = std::collections::BTreeSet::new();
    for word in words {
        match word.parse::<SandboxAllow>() {
            Ok(entry) => allow.push(entry),
            Err(_) => {
                unknown.insert(word);
            }
        }
    }
    if !unknown.is_empty() {
        let shown = unknown
            .iter()
            .map(|word| crate::pystr::repr(word))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!("unknown sandbox_allow entries: [{shown}]"));
    }
    let user_temp = PathBuf::from(support::arg_str(args, "user_temp_dir"));
    let cage = CheckCage {
        checkout: PathBuf::from(support::arg_str(args, "checkout")),
        tmp: PathBuf::from(support::arg_str(args, "tmp")),
        hidden_home: PathBuf::from(support::arg_str(args, "home")),
        allow,
    };
    check_profile(&cage, || Ok(user_temp.clone()))
        .map(Value::String)
        .map_err(|error| error.to_string())
}

fn worker_cage_dispatch(_call: &str, args: &Value) -> Result<Value, String> {
    let cli = support::arg_str(args, "cli");
    let home = PathBuf::from(support::arg_str(args, "home"));
    let login = match cli {
        "claude" => Login::UserHome {
            read: vec![home.join(".claude.json")],
            locks: LOCKS
                .iter()
                .map(|name| home.join(".claude").join(name))
                .collect(),
        },
        "agy" => Login::OwnHome,
        other => return Err(format!("unknown cli {other}")),
    };
    let read_only = support::arg(args, "read_only_workspace")
        .as_bool()
        .ok_or_else(|| "read_only_workspace is not a bool".to_owned())?;
    let cage = WorkerCage {
        workspace: PathBuf::from(support::arg_str(args, "workspace")),
        workspace_access: if read_only {
            Access::ReadOnly
        } else {
            Access::ReadWrite
        },
        tmp: PathBuf::from(support::arg_str(args, "tmp")),
        home,
        login,
        programs: path_list(args, "binaries")?,
        read_files: path_list(args, "read_files")?,
        read_dirs: path_list(args, "read_dirs")?,
    };
    let text = worker_profile(&cage).map_err(|error| error.to_string())?;
    let real = getuid().as_raw();
    let case_uid = support::arg(args, "uid")
        .as_u64()
        .ok_or_else(|| "uid is not an integer".to_owned())? as u32;
    let text = if case_uid == real {
        text
    } else {
        text.replace(
            &format!("messages/{real}\""),
            &format!("messages/{case_uid}\""),
        )
    };
    Ok(Value::String(text))
}

#[test]
fn tier1_cage() {
    let (report, _lock) =
        support::run_area_without_env("tier1_cage", &tier1_cage_dispatch, &|_id, _outcome| None);
    eprintln!("{}", report.summary("tier1_cage"));
    report.assert_clean("tier1_cage");
}

#[test]
fn worker_cage() {
    let (report, _lock) =
        support::run_area_without_env("worker_cage", &worker_cage_dispatch, &|_id, _outcome| None);
    eprintln!("{}", report.summary("worker_cage"));
    report.assert_clean("worker_cage");
}

#[test]
fn repo_config_refuses_an_unknown_sandbox_allow_entry() {
    let folder = tempdir().unwrap();
    let root = folder.path();
    let quote = |path: PathBuf| serde_json::to_string(&path.to_string_lossy()).unwrap();
    let config = format!(
        "repo_id = \"widgets\"\nrepo_path = {}\ndefault_base_branch = \"main\"\n\
         forge_account = \"octo\"\ntoolchain_path = {}\n\n\
         [drivers]\nbuilder_driver = \"claude\"\nbuilder_model = \"claude-opus-5-5\"\n\
         builder_effort = \"high\"\nverifier_driver = \"agy\"\nverifier_model = \"gemini-4-neon\"\n\
         verifier_effort = \"high\"\n\n[budgets]\nmax_fix_rounds = 2\n\
         max_builder_turns = 30\nmax_builder_budget_usd = 5.0\nmax_worker_timeout_s = 600\n\n\
         [setup]\ndeps_cache_dir = {}\nlockfiles = []\ninstall_commands = [[\"true\"]]\n\n\
         [verification]\ntier1_commands = [[\"true\"]]\nprotected_paths = []\n\
         protected_existing_paths = []\nprotected_package_json_keys = []\n\
         sandbox_allow = [\"network\"]\n",
        quote(root.join("repo")),
        quote(root.join("tools")),
        quote(root.join("deps")),
    );
    let path = root.join("widgets.toml");
    fs::write(&path, config).unwrap();
    let home = crate::types::HstackHome::new(root.join("home"));
    let error = crate::config::load_repo_config(&path, &home).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("sandbox_allow"), "{text}");
    assert!(text.contains("network"), "{text}");
}
