# Command-line tools

## Arguments

Use `clap` with the derive API when the crate has it. Parse arguments into typed fields: `PathBuf`, an enum with `ValueEnum`, a number with a `value_parser` range. Do not parse strings again later in the program.

```rust
// Bad. A string mode checked at runtime, deep in the program.
#[derive(Parser)]
struct Args { mode: String }

// Good. clap rejects a bad value and lists the valid ones.
#[derive(Parser)]
struct Args {
    #[arg(value_enum)]
    mode: Mode,
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
    port: u16,
}

#[derive(Clone, Copy, ValueEnum)]
enum Mode { Fast, Safe }
```

## Exit and output

- `main` returns `anyhow::Result<()>` or `std::process::ExitCode`. Return a distinct exit code for each failure a script needs to tell apart.
- Program output goes to stdout. Logs, progress and errors go to stderr.
- Print the error chain once, at the top, with `{:#}` or `{:?}` for `anyhow`. Do not log the same error at each level.
- Lock stdout once, wrap it in a `BufWriter` for large output, and treat a broken pipe as a normal exit.

## Tests

Test the logic as library functions. Test the binary end to end with `assert_cmd` when it is a dev-dependency, else with `std::process::Command` on `env!("CARGO_BIN_EXE_<name>")`. Assert the exit code, stdout and stderr for a success and for each failure.
