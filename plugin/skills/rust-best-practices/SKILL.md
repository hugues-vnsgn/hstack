---
name: rust-best-practices
description: Rust types, ownership, errors, unsafe and async guidance with the cargo gates to pass and conditional references. Use when reading or editing .rs files or Cargo.toml.
paths: ["**/*.rs", "**/Cargo.toml"]
disable-model-invocation: true
---

## Host invocation contract

Before tools, read [host contract](../../adapters/host.md) in full, then apply.
The host contract governs how this skill reaches any sibling dependency.

# Rust best practices

Before you write Rust, read the crate's and the workspace's `Cargo.toml`: `edition`, `rust-version`, workspace members, `[lints]`, and the crates already in `[dependencies]`. Write code that builds on that `rust-version`. Use the crates already there before you add one.

| Rule | Summary |
|------|---------|
| Types do the work | Newtypes for IDs and units. Enums for states, never a `bool` plus `Option` fields. Parse at the boundary with `TryFrom` or `FromStr`, or `#[serde(try_from)]`, into a type with private fields. Apply the **type-system-discipline** and **boundary-discipline** principle skills. |
| Ownership | Borrow in parameters (`&str`, `&[T]`), own in structs. Every `.clone()` has a reason. `Rc<RefCell<T>>` and `Arc<Mutex<T>>` only for shared mutable state that ownership cannot express. |
| Errors | A library returns its own error enum that implements `std::error::Error` and keeps the `source`. Use `thiserror` when the crate has it. A binary uses `anyhow` or `eyre` with `.context()`. No `unwrap()` outside tests. `expect("...")` names the invariant that holds. Bad input returns `Err`, never a panic. |
| Unsafe | `#![forbid(unsafe_code)]` in a crate with no `unsafe`. Keep each `unsafe` block small, behind a safe function, with a `// SAFETY:` comment that names the invariant. In edition 2024, write `unsafe extern` and `#[unsafe(no_mangle)]`. |
| Async | No blocking call or long CPU loop in async code. Use the async API or `spawn_blocking`. Never hold a `std::sync::MutexGuard` or a `RefCell` borrow across `.await`. Only cancel-safe futures go in `select!` branches. Every spawned task has an owner: a `JoinSet` or a kept `JoinHandle`. |
| API shape | `as_`, `to_` and `into_` conversions. Derive `Debug` and the common traits that make sense. Private fields. An enum instead of a `bool` argument. Public functions document `# Errors`, `# Panics` and `# Safety`. |
| Speed | Measure before you tune, with `criterion` or a timed `--release` run. Apply the **explain-the-number** principle skill to the result. |

## Gates

Pass every gate before you say done, in the playbook's verification step. The gates grant no new permission to run commands. Report each command and its exit code. A tool that is not installed is a gate not run, never a pass. On a shared machine, run one cargo command at a time with `-j 2`.

1. `cargo fmt --all --check`
2. `cargo clippy --all-targets --all-features -j 2 -- -D warnings`
3. `cargo clippy -j 2 -- -D clippy::unwrap_used -D clippy::undocumented_unsafe_blocks`. Fix every hit in code you wrote. List older hits as pre-existing.
4. `cargo nextest run --build-jobs 2` when `cargo-nextest` is installed, else `cargo test -j 2`. Each behavior you changed has a test, including the error paths.
5. `cargo deny check` when `deny.toml` exists. `cargo audit` when the repository already runs it.
6. A crate with `unsafe` code: `cargo +nightly miri test`. Without a nightly Miri, report the gap.
7. An invariant such as a round trip or an ordering: a `proptest` test when `proptest` is a dev-dependency, else a table of edge cases.

## References

Load only the references whose condition holds.

- Writing a type, an error enum or a conversion: [patterns](references/patterns.md).
- `async`, `tokio` or another runtime: [async and tokio](references/async-tokio.md).
- `unsafe`, `extern`, FFI or raw pointers: [unsafe and FFI](references/unsafe-ffi.md).
- `axum`, `actix-web`, `sqlx` or `diesel`: [web services](references/web-services.md).
- `clap` or a binary that parses arguments: [CLI](references/cli.md).
- A `wasm32` target or `wasm-bindgen`: [WebAssembly](references/wasm.md).
- `#![no_std]` or an embedded target: [no_std](references/no-std.md).
