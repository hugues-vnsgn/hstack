# no_std and embedded

Read the crate root for `#![no_std]`, the `alloc` and `std` features, and the target triple in `.cargo/config.toml`.

- Import from `core` and, with an allocator, from `alloc`. Code that names `std` breaks the build for the target.
- Put `std`-only code behind a `std` feature that is off by default for an embedded crate, and turn on `#![no_std]` with `#![cfg_attr(not(feature = "std"), no_std)]`.
- Errors implement `core::fmt::Display` and `core::error::Error`, which needs Rust 1.81 or later. Under an older `rust-version`, implement `std::error::Error` behind the `std` feature.
- No heap in an interrupt handler or a hot loop. Use fixed-capacity types such as `heapless::Vec` when the crate has them.
- Share state between an interrupt and the main loop with `critical-section` or the HAL's mutex, never with `static mut`.
- A binary crate defines one `#[panic_handler]`, usually from a crate such as `panic-halt` or `panic-probe`.
- Volatile reads and writes to registers go through the HAL or PAC. Write raw pointers only with a `// SAFETY:` comment, per [unsafe and FFI](unsafe-ffi.md).

## Gates

Add to the core gates:

1. `cargo build --target <target-triple> -j 2` for each embedded target the crate supports.
2. `cargo clippy --target <target-triple> -j 2 -- -D warnings -D clippy::std_instead_of_core -D clippy::std_instead_of_alloc`.
3. Host tests with `cargo test` for logic that has no hardware dependency. Run on-target tests, such as `probe-rs` with `defmt-test`, only when the repository already has them and a board is attached.
