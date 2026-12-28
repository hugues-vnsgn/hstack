//! What a driver is made of, without a start of a tool where that is possible.

use std::thread;

use super::*;
use crate::drivers::attempt::{Attempt, Sight};
use crate::os::cage::Access;
use crate::os::testing::{another_hstack, ask_python, python};
use crate::os::user;

/// The `first` folders of a call of [`worker_env`].
const FIRST_FOLDERS: [&[&str]; 4] = [
    &[],
    &["/a/bin"],
    &["/b/bin", "/a/bin", "/b/bin", "/a b/é"],
    &["<home>/.local/bin", "/a/bin"],
];

const ENV_OF_PYTHON: &str = "import json, sys
from pathlib import Path
from factory.drivers import build_worker_env
tmp, home, first = json.loads(sys.argv[1])
print(json.dumps([build_worker_env(Path(tmp), home_dir=Path(home), binary_dirs=list(map(Path, each)))
    for each in first]))";

/// Writes the variables of a worker to a file, for the test below.
#[test]
#[ignore = "another test starts it as a process of its own"]
fn says_what_a_worker_gets() {
    if let Some(file) = env::var_os("HSTACK_TEST_FILE") {
        let given: (PathBuf, PathBuf, Vec<Vec<PathBuf>>) =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let (tmp, home, first) = given;
        let env = |first: &Vec<PathBuf>| {
            let first: Vec<&Path> = first.iter().map(PathBuf::as_path).collect();
            let env = worker_env(&tmp, &first, &home).unwrap().into_iter();
            env.map(|(name, value)| (name, value.into_string().unwrap()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let said: Vec<_> = first.iter().map(env).collect();
        fs::write(file, json!(said).to_string()).unwrap();
    }
}

#[test]
fn a_worker_gets_the_variables_of_python_and_none_that_hstack_has() {
    let rig = Rig::recorded("a_worker_gets_the_variables_of_python_and_none_that_hstack_has");
    // Both lead through a link, and a worker gets the real path.
    make_link(&rig.at("home"), &rig.at("home link"));
    make_link(&rig.at("attempt/tmp"), &rig.at("tmp link"));
    let home = rig.at("home").display().to_string();
    let first = FIRST_FOLDERS.map(|folders| {
        let folders = folders.iter().map(|folder| folder.replace("<home>", &home));
        folders.collect::<Vec<_>>()
    });
    let given = json!([rig.at("tmp link"), rig.at("home link"), first]).to_string();
    let file = rig.at("said");
    for user in [Some("builder"), None] {
        let mut hstack = another_hstack(module_path!(), "says_what_a_worker_gets");
        let mut python = python(ENV_OF_PYTHON);
        fs::write(&file, &given).unwrap();
        for program in [hstack.env("HSTACK_TEST_FILE", &file), python.arg(&given)] {
            program
                .env("GH_TOKEN", SECRET)
                .env("ANTHROPIC_API_KEY", SECRET);
            program
                .env_remove("USER")
                .envs(user.map(|user| ("USER", user)));
        }
        // The name of the user is another one elsewhere.
        let own_name = user::name().unwrap();
        let shown = |said: &[u8]| {
            let mut said: Value = serde_json::from_slice(said).unwrap();
            for env in said.as_array_mut().unwrap() {
                let name = env.as_object_mut().unwrap().shift_remove("USER").unwrap();
                assert_eq!(name, user.unwrap_or(&own_name));
            }
            rig.plain(&said)
        };
        assert!(hstack.status().unwrap().success());
        let said = fs::read(&file).unwrap();
        let recorded = rig.recorded.as_ref().unwrap();
        recorded.check("the variables", &shown(&said), || {
            shown(&python.output().unwrap().stdout)
        });
        let said: Value = serde_json::from_slice(&said).unwrap();
        assert_eq!(said[0].as_object().unwrap().len(), 8);
        assert!(!said.to_string().contains(SECRET));
    }
}

#[test]
fn a_driver_knows_its_tool_and_its_vendor() {
    let rig = Rig::new();
    let names = |driver: &dyn WorkerDriver| (driver.driver_name(), driver.vendor());
    for driver in DriverName::ALL {
        for vendor in Vendor::ALL {
            let builder = make_builder_driver(*driver, *vendor, rig.tools());
            let verifier = make_verifier_driver(*driver, *vendor, rig.tools());
            if driver.supports(*vendor) {
                assert_eq!(names(&*builder.unwrap()), (*driver, *vendor));
                assert_eq!(names(&*verifier.unwrap()), (*driver, *vendor));
            } else {
                let text = format!("{driver} driver does not support vendor '{vendor}'");
                assert_eq!(builder.err().unwrap().to_string(), text);
                assert_eq!(verifier.err().unwrap().to_string(), text);
            }
        }
    }
}

const MODEL_ID_OF_PYTHON: &str = "import json, sys
from factory.drivers import DriverError, agy_model_id
def answer(model, effort):
    try:
        return agy_model_id(model, effort)
    except DriverError as error:
        return 'refused: ' + str(error)
print(json.dumps([answer(*each) for each in json.loads(sys.argv[1])]))";

#[test]
fn a_model_gets_its_effort_at_the_end_of_its_name() {
    let mut asked = Vec::new();
    for model in [
        "claude-opus-5-5",
        "claude-opus-5-5-high",
        "claude-opus-5-5-xhigh",
        "gemini-4-neon-low",
        "gemini-4-neon-medium",
        "gemini-high",
        "claude-low",
        "claude-xhigh",
        "claude-high-low",
        "gemini-4-high-neon",
        "gemini-4-neon-max",
        "claude-it's",
        "claude-it's-low",
    ] {
        asked.extend(EffortLevel::ALL.iter().map(|effort| (model, *effort)));
    }
    let answer = |(model, effort): &(&str, EffortLevel)| {
        let answer = agy_model_id(&model.parse().unwrap(), *effort);
        answer.unwrap_or_else(|error| format!("refused: {error}"))
    };
    let answers: Vec<String> = asked.iter().map(answer).collect();
    let ask = || ask_python(MODEL_ID_OF_PYTHON, &json!(asked));
    Recorded::of("drivers/model_ids").check("the ids", &json!(answers), ask);
    assert_eq!(answers[2], "claude-opus-5-5-high");
}

const MISSING_IN_PYTHON: &str = "import json, sys
from factory import drivers
def why(name, path):
    try:
        return drivers._resolve(name, {'PATH': path})
    except OSError as error:
        return f'could not start {name}: {error}'
path = json.loads(sys.argv[1])
print(json.dumps([why(name, path) for name in ('claude', 'agy')]))";

/// This does not ask the driver itself, because a system folder on the `PATH` of a worker could
/// hold a real `claude`. The driver treats this reason as the one of any other failed start.
#[test]
fn a_tool_that_is_missing_is_a_reason() {
    let rig = Rig::new();
    // Neither a folder nor a file without the right to start is a tool.
    rig.write("no tools/claude/a", "");
    rig.write("no tools/agy", "");
    let path = rig.at("no tools");
    let mut reasons = Vec::new();
    for driver in DriverName::ALL {
        let folder = rig.at("attempt");
        let mut attempt = Attempt::open(*driver, &folder, "work", &rig.tools()).unwrap();
        attempt.env.insert("PATH".to_owned(), path.clone().into());
        let cwd = rig.at("clone");
        let sight = Sight {
            cwd: &cwd,
            cwd_access: Access::ReadOnly,
            read_files: Vec::new(),
            read_dirs: &[],
        };
        let tried = attempt.or_reason(attempt.confine(sight)).unwrap();
        reasons.push(tried.err().unwrap());
    }
    let ask = || rig.plain(&ask_python(MISSING_IN_PYTHON, &json!(path)));
    let recorded = Recorded::of("drivers/missing_tools");
    recorded.check("the reasons", &rig.plain(&json!(reasons)), ask);
}

/// This takes as long as one heartbeat, because a run has no quicker one.
#[test]
fn a_worker_beats_with_its_last_tool_and_the_quota_check_does_not_beat() {
    if !has_cage() {
        return;
    }
    let claude_event = json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "name": "Read", "input": {"file_path": "src/a.py"}}]}});
    let agy_event = json!({"event": "step_update", "step_update": {"tool_name": "read_file",
        "tool_info": {"parameters": {"Path": "src/a.py"}}}});
    let beats_of = |role: &'static str, driver: DriverName, event: &Value, tool: &str| {
        let rig = Rig::new();
        rig.stage("run.stdout", &format!("{event}\n{{\"cut"));
        for order in ["run.waits", "run.holds"] {
            rig.stage(order, "");
        }
        let task = rig.task(role, driver, Vendor::Anthropic);
        let beats = RefCell::new(Vec::new());
        task.run(&|beat| {
            let orders = ["run.start", "run.go"];
            rig.stage(orders[beats.borrow().len().min(1)], "");
            beats.borrow_mut().push(beat.clone());
        })
        .unwrap();
        let pid = rig.seen("run.pid").parse().unwrap();
        let beat = |last_activity| WorkerBeat { pid, last_activity };
        let expected = [beat(None), beat(Some(format!("{tool} src/a.py")))];
        assert_eq!(beats.into_inner(), expected, "{role} {driver}");
    };
    thread::scope(|scope| {
        for role in ["builder", "verifier"] {
            scope.spawn(|| beats_of(role, DriverName::Claude, &claude_event, "Read"));
            scope.spawn(|| beats_of(role, DriverName::Agy, &agy_event, "read_file"));
        }
    });
}
