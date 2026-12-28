//! The `hstack` program: what the user types, and what it prints.
//!
//! From `factory/cli.py`. A command that worked exits 0. One that did not, or whose run stopped in
//! a blocked state, exits 1. A wrong command line exits 2, and a signal gives the exit code that a
//! shell expects.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::config::{ConfigError, resolve_home};
use crate::engine::{
    EngineError, Workers, merge_verified_run, override_verifier, publish_verified_run, resume_run,
    run_work_item,
};
use crate::forge::ingest::IngestError;
use crate::os::stop::{self, StopSignal, Stopped};
use crate::store::{Ledger, StoreError};
use crate::text::redact::redact_secrets;
use crate::types::{CommitId, HstackHome, PullRequest, Reason, RunId, RunRecord, RunState, Slug};

mod status;

/// hStack Control Plane.
#[derive(Debug, Parser)]
#[command(name = "hstack", version, infer_long_args = true)]
struct Args {
    /// hStack home directory (default: $HSTACK_HOME or ~/.hstack)
    #[arg(long, global = true)]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run a work item locally until VERIFIED or blocked
    Run {
        /// Path to the work item spec (.md)
        spec: PathBuf,
    },
    /// Show runs, or one run
    Status {
        /// Run to show in detail
        run_id: Option<RunId>,
        /// Print the board, or one run, as JSON
        #[arg(long, conflicts_with = "watch")]
        json: bool,
        /// Redraw the active runs until Ctrl-C
        #[arg(long, conflicts_with = "run_id")]
        watch: bool,
    },
    /// Push a VERIFIED run and open its pull request
    Publish {
        run_id: RunId,
        /// The run's verified head_sha
        #[arg(long)]
        sha: CommitId,
    },
    /// Check CLIs, quotas, forge auth, sandbox and ledger
    Doctor {
        /// Check only one repo config
        #[arg(long)]
        repo: Option<Slug>,
    },
    /// Reconcile Safe Outputs or resume a blocked/crashed run
    Resume { run_id: RunId },
    /// Owner only: override BLOCKED_VERIFIER_UNAVAILABLE with a human reason
    OverrideVerifier {
        run_id: RunId,
        /// The run's current head_sha
        #[arg(long)]
        sha: CommitId,
        /// Single-line human override reason
        #[arg(long)]
        reason: Reason,
    },
    /// Check CI and squash-merge a PR_OPENED run at head_sha
    Merge {
        run_id: RunId,
        /// The PR's verified head_sha
        #[arg(long)]
        sha: CommitId,
    },
    /// End a run that will not be published, on the owner's go-ahead
    Close {
        run_id: RunId,
        /// Single-line reason for closing the run
        #[arg(long)]
        reason: Reason,
    },
    /// Turn an external work item into a local spec
    Ingest {
        #[command(subcommand)]
        source: Source,
    },
    /// Serve the read-only factory board to a chat over stdio MCP
    Mcp,
    /// Run a holdout set on the base, alone and with each reference patch
    CheckHoldout {
        /// Configured repo id
        repo_id: Slug,
        /// Name of the holdout set
        name: Slug,
        /// Branch to check on (default: the one of the repo)
        #[arg(long)]
        base_branch: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum Source {
    /// Ingest one GitHub issue into a local work item spec
    Gh {
        /// Configured repo id
        repo_id: Slug,
        /// GitHub issue number
        #[arg(value_parser = issue_number)]
        issue_number: u64,
        /// Overwrite an existing spec whose contents changed
        #[arg(long)]
        refresh: bool,
    },
}

/// 1 to 10 digits, the first one not 0.
fn issue_number(text: &str) -> Result<u64, String> {
    let is_number = matches!(text.len(), 1..=10)
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && !text.starts_with('0');
    text.parse()
        .ok()
        .filter(|_| is_number)
        .ok_or_else(|| "issue number must be a positive integer".to_owned())
}

/// Why a command failed. The program prints it as `hstack: <message>`.
#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error("{0}")]
    Config(#[from] ConfigError),
    #[error("{0}")]
    Store(#[from] StoreError),
    #[error("{0}")]
    Engine(#[from] EngineError),
    #[error("{0}")]
    Ingest(#[from] IngestError),
    /// The output is gone, or the system refused something at the start.
    #[error("{0}")]
    System(#[from] std::io::Error),
    #[error("{0}")]
    Stopped(#[from] Stopped),
}

/// Runs the command that the user typed and gives the exit code of the program.
pub fn main() -> ExitCode {
    let args = Args::parse();
    show_notices();
    match run(args) {
        Ok(code) => code,
        Err(error) => match Stopped::cause_of(&error) {
            Some(Stopped(signal)) => ExitCode::from(signal.exit_code()),
            None => {
                eprintln!("hstack: {}", redact_secrets(&error.to_string()));
                ExitCode::FAILURE
            }
        },
    }
}

/// Prints what other modules log, such as an upgrade of the ledger, as `hstack: <message>`.
fn show_notices() {
    struct Notices;

    impl log::Log for Notices {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Warn && metadata.target().starts_with("hstack_factory")
        }

        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata()) {
                eprintln!("hstack: {}", record.args());
            }
        }

        fn flush(&self) {}
    }

    if log::set_logger(&Notices).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
}

fn run(args: Args) -> Result<ExitCode, CliError> {
    let home = crate::config::hstack_home(args.home.as_deref())?;
    match args.command {
        Command::Mcp | Command::Status { watch: true, .. } => stop::end_at_once(0)?,
        Command::Status { .. } => stop::end_at_once(StopSignal::Interrupt.exit_code())?,
        _ => stop::listen()?,
    }
    // `status` without runs prints the home as the user named it. All else needs
    // `config::resolve_home` of it.
    match args.command {
        Command::Run { spec } => {
            let home = resolve_home(&home);
            let run = run_work_item(&home, &spec, Workers::default())?;
            show(home, &run, &[RunState::Verified])
        }
        Command::Status {
            run_id,
            json,
            watch,
        } => {
            status::run(&home, run_id.as_ref(), json, watch)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Publish { run_id, sha } => {
            let pr = publish_verified_run(&resolve_home(&home), &run_id, &sha)?;
            show_pr("opened", &pr)
        }
        Command::Doctor { repo: _ } => todo!("engine::run_doctor"),
        Command::Resume { run_id } => {
            let home = resolve_home(&home);
            let run = resume_run(&home, &run_id, Workers::default())?;
            show(
                home,
                &run,
                &[RunState::Verified, RunState::PrOpened, RunState::Merged],
            )
        }
        Command::OverrideVerifier {
            run_id,
            sha,
            reason,
        } => {
            let home = resolve_home(&home);
            let run = override_verifier(&home, &run_id, &sha, &reason)?;
            show(home, &run, &[RunState::Verified])
        }
        Command::Merge { run_id, sha } => {
            let pr = merge_verified_run(&resolve_home(&home), &run_id, &sha)?;
            show_pr("merged", &pr)
        }
        Command::Close {
            run_id: _,
            reason: _,
        } => todo!("engine::close_run"),
        Command::Ingest {
            source:
                Source::Gh {
                    repo_id,
                    issue_number,
                    refresh,
                },
        } => {
            let resolved = crate::config::resolve_home(&home);
            let path = crate::forge::ingest::ingest_github_issue(
                &resolved,
                &repo_id,
                issue_number,
                refresh,
            )?;
            writeln!(std::io::stdout().lock(), "{}", path.display())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Mcp => {
            let ledger = Ledger::read_only(resolve_home(&home));
            let stdin = std::io::stdin();
            crate::mcp::serve(
                &ledger,
                env!("CARGO_PKG_VERSION"),
                stdin.lock(),
                std::io::stdout(),
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Command::CheckHoldout {
            repo_id: _,
            name: _,
            base_branch: _,
        } => {
            todo!("engine::check_holdout")
        }
    }
}

/// Prints a run. The command worked if the run ended in one of these states.
fn show(home: HstackHome, run: &RunRecord, good: &[RunState]) -> Result<ExitCode, CliError> {
    status::show(&Ledger::new(home), &run.run_id)?;
    Ok(if good.contains(&run.state) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn show_pr(done: &str, pr: &PullRequest) -> Result<ExitCode, CliError> {
    let PullRequest {
        number,
        url,
        head_sha,
        ..
    } = pr;
    writeln!(
        std::io::stdout().lock(),
        "{done} PR #{number} {url} at {head_sha}"
    )?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn parse(line: &[&str]) -> Result<Args, i32> {
        Args::try_parse_from([&["hstack"], line].concat()).map_err(|error| error.exit_code())
    }

    #[test]
    fn every_command_of_0_3_1_is_known() {
        for line in [
            &["run", "spec.md"][..],
            &["status"],
            &["status", "r1"],
            &["status", "r1", "--json"],
            &["status", "--watch"],
            &["publish", "r1", "--sha", SHA],
            &["doctor"],
            &["doctor", "--repo", "example"],
            &["resume", "r1"],
            &[
                "override-verifier",
                "r1",
                "--sha",
                SHA,
                "--reason",
                "read it",
            ],
            &["merge", "r1", "--sha", SHA],
            &["close", "r1", "--reason", "not needed"],
            &["ingest", "gh", "example", "17", "--refresh"],
            &["mcp"],
            &["check-holdout", "example", "login", "--base-branch", "main"],
        ] {
            assert!(parse(line).is_ok(), "{line:?}");
            let with_home = [line, &["--home", "/h"]].concat();
            let home = parse(&with_home).expect("--home goes anywhere").home;
            assert_eq!(home, Some(PathBuf::from("/h")), "{line:?}");
        }
    }

    #[test]
    fn a_wrong_command_line_exits_2() {
        for line in [
            &[][..],
            &["fly"],
            &["run"],
            &["status", "--watch", "--json"],
            &["status", "--watch", "r1"],
            &["status", "-r1"],
            &["publish", "r1"],
            &["publish", "r1", "--sha", "0123"],
            &["publish", "../r1", "--sha", SHA],
            &["resume"],
            &["resume", "../r1"],
            &["resume", "r1", "r2"],
            &["override-verifier", "r1", "--sha", SHA],
            &["override-verifier", "r1", "--reason", "read it"],
            &["override-verifier", "r1", "--sha", "0123", "--reason", "ok"],
            &["override-verifier", "r1", "--sha", SHA, "--reason", " "],
            &["override-verifier", "r1", "--sha", SHA, "--reason", "a\nb"],
            &["merge", "r1"],
            &["merge", "r1", "--sha", "0123"],
            &["merge", "../r1", "--sha", SHA],
            &["auto-merge", "r1"],
            &["init-repo", "example"],
            &["doctor", "--repo", "Example"],
            &["close", "r1", "--reason", " "],
            &["close", "r1", "--reason", "a\nb"],
            &["ingest", "gh", "example", "0"],
            &["ingest", "gh", "example", "+7"],
            &["ingest", "gh", "example", "12345678901"],
            &["check-holdout", "example", "a/b"],
        ] {
            assert_eq!(parse(line).err(), Some(2), "{line:?}");
        }
    }

    #[test]
    fn the_help_names_the_commands_of_0_3_1_and_the_version_is_that_of_the_program() {
        let said = |word| {
            let shown = Args::try_parse_from(["hstack", word]).unwrap_err();
            assert_eq!(shown.exit_code(), 0);
            shown.to_string()
        };
        let help = said("--help");
        let (_, commands) = help.split_once("Commands:\n").unwrap();
        let named: Vec<_> = commands
            .lines()
            .map_while(|line| line.split_whitespace().next())
            .collect();
        assert_eq!(
            named,
            [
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
                // clap adds this one.
                "help",
            ]
        );
        let version = format!("hstack {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(said("--version"), version);
    }
}
