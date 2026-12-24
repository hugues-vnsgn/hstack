# WebAssembly

Read the target first: `wasm32-unknown-unknown` for the browser with `wasm-bindgen`, or `wasm32-wasip1` and `wasm32-wasip2` for WASI.

- Keep the exported API small. Pass numbers, strings and byte slices across the boundary, and keep complex types on the Rust side.
- Return `Result<T, JsValue>` from exported functions, or a `JsError` built from your error. A panic aborts the instance, so do not panic on input.
- Install `console_error_panic_hook` in debug builds so a panic prints a message.
- `std::thread`, `std::time::Instant::now`, the filesystem and blocking I/O do not work on `wasm32-unknown-unknown`. Use the browser APIs through `web-sys` or `js-sys`, and use `wasm-bindgen-futures` for promises.
- A dependency that needs randomness, such as `rand` or `uuid`, needs a wasm backend for `getrandom`. Read the setup for the `getrandom` version in `Cargo.lock`, because it changed between 0.2 and 0.3.
- Check size with `twiggy` or the `.wasm` file size before you add a dependency.

## Gates

Add to the core gates:

1. `cargo build --target <wasm-target> -j 2`. If the target is missing, install it first with `rustup target add`, only with the user's go-ahead.
2. `wasm-pack test --headless --chrome` or `--node` when the crate uses `wasm-bindgen-test`.
3. `cargo clippy --target <wasm-target> -j 2 -- -D warnings`, because code behind `cfg(target_arch = "wasm32")` is not checked by a host build.
