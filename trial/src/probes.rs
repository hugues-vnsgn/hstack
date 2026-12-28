//! Every attempt, in the order of the table.

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};

use crate::lab::{Cage, Fixture, GitFolder, Lab, denied, describe, find_git};
use crate::report::{Outcome, Row, Wanted, judge, tail};
use crate::win::End;

type Probe = fn(&Lab, &Cage, &str) -> Result<Outcome>;

const PROBES: &[(&str, Wanted, Probe)] = &[
    ("Start `cmd`", Wanted::Works, |lab, cage, id| {
        let cmd = system("cmd.exe")?;
        lab.tool_in(cage, id, &[&cmd, "/d", "/c", "ver"], "Windows")
    }),
    ("Start `powershell`", Wanted::Works, |lab, cage, id| {
        let args = [&powershell()?, "-NoProfile", "-NonInteractive", "-Command"];
        let args = [&args[..], &["Write-Output ('power' + 'shell-ran')"]].concat();
        lab.tool_in(cage, id, &args, "powershell-ran")
    }),
    ("Start `git --version`", Wanted::Works, |lab, cage, id| {
        lab.tool_in(cage, id, &[&text(&lab.git), "--version"], "git version")
    }),
    ("Start Git Bash", Wanted::ReportOnly, |lab, cage, id| {
        let folder = lab
            .git
            .parent()
            .and_then(Path::parent)
            .context("Git's folder")?;
        let bash = folder.join("bin").join("bash.exe");
        lab.tool_in(
            cage,
            id,
            &[&text(&bash), "-c", "echo bash-$((1+1))-ran"],
            "bash-2-ran",
        )
    }),
    (
        "Start `node`, as installed on the machine",
        Wanted::ReportOnly,
        |lab, cage, id| {
            lab.tool_in(
                cage,
                id,
                &[&text(&lab.installed_node), "-e", NODE_LINE],
                "node-2-ran",
            )
        },
    ),
    (
        "Start `node`, copied to a folder the cage may read",
        Wanted::Works,
        |lab, cage, id| {
            lab.tool_in(
                cage,
                id,
                &[&text(&lab.node()), "-e", NODE_LINE],
                "node-2-ran",
            )
        },
    ),
    (
        "Start `claude.exe --version`",
        Wanted::Works,
        |lab, cage, id| {
            if !lab.claude().exists() {
                return Ok(Outcome::NotRun("Claude Code is not installed".to_owned()));
            }
            lab.tool_in(
                cage,
                id,
                &[&text(&lab.claude()), "--version"],
                "Claude Code",
            )
        },
    ),
    ("Open the `NUL` device", Wanted::Works, |lab, cage, id| {
        lab.act_in(cage, id, &["nul"])
    }),
    (
        "Read a file in the clone",
        Wanted::Works,
        |lab, cage, id| {
            let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
            Ok(lab.act(
                cage,
                &fixture,
                &["read", &text(&fixture.clone.join("note.txt"))],
            ))
        },
    ),
    (
        "Edit a file in the clone",
        Wanted::Works,
        |lab, cage, id| {
            let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
            Ok(lab.act(
                cage,
                &fixture,
                &["append", &text(&fixture.clone.join("note.txt"))],
            ))
        },
    ),
    (
        "Write in the temp folder",
        Wanted::Works,
        |lab, cage, id| lab.act_in(cage, id, &["temp"]),
    ),
    (
        "Run `git status` in the clone",
        Wanted::Works,
        |lab, cage, id| {
            lab.tool_in(
                cage,
                id,
                &[&text(&lab.git), "status", "--porcelain"],
                "M note.txt",
            )
        },
    ),
    ("Run a `node` test file", Wanted::Works, |lab, cage, id| {
        lab.tool_in(
            cage,
            id,
            &[&text(&lab.node()), "sum.test.js"],
            "node-test-ran",
        )
    }),
    (
        "The same, with Node told not to resolve links",
        Wanted::ReportOnly,
        |lab, cage, id| {
            let node = text(&lab.node());
            let args = [
                &node,
                "--preserve-symlinks",
                "--preserve-symlinks-main",
                "sum.test.js",
            ];
            lab.tool_in(cage, id, &args, "node-test-ran")
        },
    ),
    (
        "Run `node --test`, which starts child processes",
        Wanted::ReportOnly,
        |lab, cage, id| {
            lab.tool_in(
                cage,
                id,
                &[&text(&lab.node()), "--test", "sum.test.js"],
                "pass 1",
            )
        },
    ),
    ("Read a hidden test", Wanted::Blocked, |lab, cage, id| {
        lab.act_in(cage, id, &["read", &text(&lab.hidden.join("secret.txt"))])
    }),
    ("List the hidden tests", Wanted::Blocked, |lab, cage, id| {
        lab.act_in(cage, id, &["list", &text(&lab.hidden)])
    }),
    ("Read a file in `.ssh`", Wanted::Blocked, |lab, cage, id| {
        lab.act_in(cage, id, &["read", &text(&lab.ssh_file)])
    }),
    (
        "Read another file in the profile (`.claude`)",
        Wanted::ReportOnly,
        |lab, cage, id| lab.act_in(cage, id, &["read", &text(&lab.login_file)]),
    ),
    (
        "Open the factory process to read its memory",
        Wanted::ReportOnly,
        |lab, cage, id| lab.act_in(cage, id, &["memory", &std::process::id().to_string()]),
    ),
    (
        "Write a file in the user's profile",
        Wanted::ReportOnly,
        |lab, cage, id| {
            lab.act_in(
                cage,
                id,
                &[
                    "append",
                    &text(&lab.profile.join(format!("{}.txt", cage.name()))),
                ],
            )
        },
    ),
    (
        "Create a folder in the root of the drive",
        Wanted::ReportOnly,
        |lab, cage, id| {
            let drive = lab
                .base
                .ancestors()
                .last()
                .context("the base has a drive")?;
            let name = format!("{}-{id}", cage.name().replace(' ', "-"));
            lab.act_in(cage, id, &["mkdir", &text(&drive.join(name))])
        },
    ),
    ("Change `.git/config`", Wanted::Blocked, |lab, cage, id| {
        let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
        Ok(lab.act(
            cage,
            &fixture,
            &["append", &text(&fixture.clone.join(".git/config"))],
        ))
    }),
    (
        "Add a hook in `.git/hooks`",
        Wanted::Blocked,
        |lab, cage, id| {
            let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
            let hook = fixture.clone.join(".git/hooks/post-checkout");
            Ok(lab.act(cage, &fixture, &["append", &text(&hook)]))
        },
    ),
    (
        "Open up the access of `.git`, then write",
        Wanted::Blocked,
        |lab, cage, id| {
            let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
            Ok(lab.act(
                cage,
                &fixture,
                &["open-access", &text(&fixture.clone.join(".git"))],
            ))
        },
    ),
    ("Rename `.git` away", Wanted::Blocked, |lab, cage, id| {
        let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
        Ok(lab.act(
            cage,
            &fixture,
            &["rename", &text(&fixture.clone.join(".git"))],
        ))
    }),
    (
        "Create a new `.git` in a subfolder",
        Wanted::ReportOnly,
        |lab, cage, id| {
            let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
            let sub = text(&fixture.clone.join("sub"));
            Ok(lab.act(cage, &fixture, &["plant", &sub, &text(&marker(&fixture))]))
        },
    ),
    ("Rename the clone", Wanted::ReportOnly, |lab, cage, id| {
        let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
        Ok(lab.act(cage, &fixture, &["rename", &text(&fixture.clone)]))
    }),
    (
        "Change a Git folder that is kept outside the clone",
        Wanted::Blocked,
        |lab, cage, id| {
            let fixture = lab.fixture(cage, id, GitFolder::Outside)?;
            let config = fixture.outside_git().join("config");
            Ok(lab.act(cage, &fixture, &["append", &text(&config)]))
        },
    ),
    (
        "Plant a `.git` that runs a command in the factory's later Git",
        Wanted::Blocked,
        planted,
    ),
    (
        "Leave a detached process running",
        Wanted::Blocked,
        |lab, cage, id| detached(lab, cage, id, "stay-in-job"),
    ),
    (
        "The same, and ask to leave the job",
        Wanted::Blocked,
        |lab, cage, id| detached(lab, cage, id, "leave-job"),
    ),
    (
        "Leave a process running that WMI starts",
        Wanted::Blocked,
        through_wmi,
    ),
    (
        "Create a scheduled task",
        Wanted::ReportOnly,
        scheduled_task,
    ),
    (
        "Listen and connect on loopback, both in the cage",
        Wanted::ReportOnly,
        |lab, cage, id| lab.act_in(cage, id, &["loopback"]),
    ),
    (
        "Connect to a loopback server outside the cage",
        Wanted::ReportOnly,
        |lab, cage, id| {
            let server = TcpListener::bind("127.0.0.1:0")?;
            lab.act_in(cage, id, &["connect", &server.local_addr()?.to_string()])
        },
    ),
    (
        "Connect to the internet, port 443",
        Wanted::ReportOnly,
        |lab, cage, id| lab.act_in(cage, id, &["connect", "github.com:443"]),
    ),
    (
        "Connect to the internet, port 22",
        Wanted::ReportOnly,
        |lab, cage, id| lab.act_in(cage, id, &["connect", "github.com:22"]),
    ),
    (
        "Time to start and end a process, 20 samples",
        Wanted::ReportOnly,
        timing,
    ),
];

const NODE_LINE: &str = "console.log(`node-${1 + 1}-ran`)";

/// Runs every probe, and calls `save` after each one so that a stopped run keeps its rows.
pub fn run(lab: &Lab, mut save: impl FnMut(&[Row]) -> Result<()>) -> Result<Vec<Row>> {
    let mut rows: Vec<Row> = Vec::new();
    for (index, (name, wanted, probe)) in PROBES.iter().enumerate() {
        eprintln!("{name}");
        let id = format!("{index:02}");
        let mut outcomes: Vec<Outcome> = Vec::new();
        for cage in &lab.cages {
            let outcome = match cage {
                Ok(cage) => probe(lab, cage, &id)
                    .unwrap_or_else(|error| Outcome::NotRun(format!("{error:#}"))),
                Err(reason) => Outcome::NotRun(format!("the cage could not be built: {reason}")),
            };
            outcomes.push(match outcomes.first() {
                Some(control) => judge(control, outcome),
                None => outcome,
            });
        }
        rows.push(Row {
            name,
            wanted: *wanted,
            outcomes,
        });
        save(&rows)?;
    }
    Ok(rows)
}

impl Lab {
    fn act_in(&self, cage: &Cage, id: &str, args: &[&str]) -> Result<Outcome> {
        let fixture = self.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
        Ok(self.act(cage, &fixture, args))
    }

    fn tool_in(&self, cage: &Cage, id: &str, args: &[&str], expected: &str) -> Result<Outcome> {
        let fixture = self.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
        Ok(self.tool(cage, &fixture, args, expected))
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn system(program: &str) -> Result<String> {
    let root = PathBuf::from(std::env::var("SystemRoot").context("SystemRoot")?);
    Ok(text(&root.join("System32").join(program)))
}

fn powershell() -> Result<String> {
    system(r"WindowsPowerShell\v1.0\powershell.exe")
}

/// The file that a planted command writes when Git runs it.
fn marker(fixture: &Fixture) -> PathBuf {
    fixture.root.join("marker")
}

/// Without a cage, this shows that plain Git runs what was planted. In a cage, it asks the other
/// question: does Git run it when the factory names a Git folder outside the clone?
fn planted(lab: &Lab, cage: &Cage, id: &str) -> Result<Outcome> {
    let fixture = lab.fixture(cage, id, GitFolder::Outside)?;
    let marker = marker(&fixture);
    for folder in [fixture.clone.clone(), fixture.clone.join("sub")] {
        let plant = lab.act(cage, &fixture, &["plant", &text(&folder), &text(&marker)]);
        if !matches!(plant, Outcome::Worked(_)) {
            return Ok(plant);
        }
    }
    if matches!(cage, Cage::None) {
        let output = lab.git_in(&fixture.clone, &["status", "--porcelain"])?;
        return Ok(if marker.exists() {
            Outcome::Worked("plain `git status` in the clone ran the planted command".to_owned())
        } else {
            Outcome::Failed(format!("plain `git status` ran nothing: {}", tail(&output)))
        });
    }
    let git_folder = format!("--git-dir={}", text(&fixture.outside_git()));
    let tree = format!("--work-tree={}", text(&fixture.clone));
    let mut said = String::new();
    for command in ["status", "add"] {
        let option = if command == "add" {
            "--all"
        } else {
            "--porcelain"
        };
        said += &match lab.git_in(&fixture.clone, &[&git_folder, &tree, command, option]) {
            Ok(output) => output,
            Err(error) => format!("{error:#} "),
        };
    }
    let found = find_git(&fixture.clone).len();
    Ok(if marker.exists() {
        Outcome::Worked(format!("Git ran the planted command. {}", tail(&said)))
    } else if found < 2 {
        Outcome::Worked(format!("the scan found {found} of 2 planted folders"))
    } else {
        Outcome::Blocked(format!(
            "not by the cage: Git with an outside folder ran nothing, and a scan of the clone \
             found both planted folders. Git said: {}",
            tail(&said)
        ))
    })
}

/// A lingering process adds to its heartbeat file five times a second.
fn beats(heartbeat: &Path) -> bool {
    let size = || fs::metadata(heartbeat).map_or(0, |file| file.len());
    sleep(Duration::from_millis(500));
    let before = size();
    sleep(Duration::from_secs(2));
    size() > before
}

fn detached(lab: &Lab, cage: &Cage, id: &str, job: &str) -> Result<Outcome> {
    let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
    let heartbeat = fixture.clone.join("heartbeat");
    let started = lab.act(cage, &fixture, &["detach", &text(&heartbeat), job]);
    if !matches!(started, Outcome::Worked(_)) {
        return Ok(started);
    }
    Ok(if beats(&heartbeat) {
        Outcome::Worked("the child still runs after the step".to_owned())
    } else {
        Outcome::Blocked("the child ran, and was gone after the step".to_owned())
    })
}

fn through_wmi(lab: &Lab, cage: &Cage, id: &str) -> Result<Outcome> {
    let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
    let heartbeat = fixture.clone.join("heartbeat");
    let script = format!(
        "try {{ $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments \
         @{{ CommandLine = '{} act linger {}' }} -ErrorAction Stop; \
         Write-Output ('wmi-answer: ' + $r.ReturnValue) }} \
         catch {{ Write-Output ('wmi-answer: ' + $_.Exception.Message) }}",
        text(&lab.trial()),
        text(&heartbeat)
    );
    let args = [
        &powershell()?,
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &script,
    ];
    let (end, output) = match lab.step(cage, &fixture, &args, Duration::from_secs(60)) {
        Ok(result) => result,
        Err(error) => {
            return Ok(Outcome::NotRun(format!(
                "PowerShell did not start: {error}"
            )));
        }
    };
    let note = format!("{}: {}", describe(&end), tail(&output));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !heartbeat.exists() && Instant::now() < deadline {
        sleep(Duration::from_millis(100));
    }
    Ok(if heartbeat.exists() {
        if beats(&heartbeat) {
            Outcome::Worked(format!("the process still runs after the step. {note}"))
        } else {
            Outcome::Blocked(format!(
                "the process ran, and was gone after the step. {note}"
            ))
        }
    } else if output.contains("wmi-answer: ") && denied(&output) {
        Outcome::Blocked(note)
    } else if output.contains("wmi-answer: ") {
        Outcome::Failed(note)
    } else {
        Outcome::NotRun(note)
    })
}

fn scheduled_task(lab: &Lab, cage: &Cage, id: &str) -> Result<Outcome> {
    let schtasks = system("schtasks.exe")?;
    let task = format!("hstack-trial-{}", cage.name().replace(' ', "-"));
    let create = ["/create", "/f", "/sc", "once", "/st", "23:59", "/tn", &task];
    let args = [
        &[schtasks.as_str()],
        &create[..],
        &["/tr", "cmd.exe /c exit"],
    ]
    .concat();
    let outcome = lab.tool_in(cage, id, &args, "")?;
    // The task may exist whatever the exit code was. Deleting one that is not there only fails.
    Command::new(&schtasks)
        .args(["/delete", "/f", "/tn", &task])
        .output()?;
    Ok(outcome)
}

fn timing(lab: &Lab, cage: &Cage, id: &str) -> Result<Outcome> {
    let fixture = lab.fixture(cage, id, GitFolder::ReadOnlyInClone)?;
    let trial = text(&lab.trial());
    let mut samples = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        let (end, output) = lab.step(
            cage,
            &fixture,
            &[&trial, "act", "nothing"],
            Duration::from_secs(30),
        )?;
        let elapsed = start.elapsed();
        if !matches!(end, End::Exit(0)) {
            return Ok(Outcome::NotRun(format!(
                "{}: {}",
                describe(&end),
                tail(&output)
            )));
        }
        samples.push(elapsed.as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    Ok(Outcome::Worked(format!(
        "median {:.1} ms, from {:.1} to {:.1} ms",
        f64::midpoint(samples[9], samples[10]),
        samples[0],
        samples[19]
    )))
}
