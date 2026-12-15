# Unsafe code and FFI

Write `unsafe` only when safe Rust cannot express the operation. Look for a safe API in `std` or in a crate already in use first.

## One invariant per block

```rust
// Bad. A wide block, and no record of why it is sound.
pub fn first_byte(v: &[u8]) -> u8 {
    unsafe {
        let p = v.as_ptr();
        *p
    }
}

// Good. The check that makes it sound sits next to a small block.
pub fn first_byte(v: &[u8]) -> Option<u8> {
    if v.is_empty() {
        return None;
    }
    // SAFETY: `v` is non-empty, so `as_ptr()` points at an initialized byte.
    Some(unsafe { *v.as_ptr() })
}
```

A `// SAFETY:` comment states the invariant that makes the block sound. It is the one comment the **no-comments** skill keeps. A public `unsafe fn` documents its contract in a `# Safety` section. In edition 2024, each unsafe operation inside an `unsafe fn` needs its own `unsafe` block, because `unsafe_op_in_unsafe_fn` warns by default.

## FFI declarations

```rust
// Edition 2024 requires `unsafe extern`. Mark the items that are safe to call.
unsafe extern "C" {
    pub safe fn sqrt(x: f64) -> f64;
    pub unsafe fn strlen(p: *const core::ffi::c_char) -> usize;
}

// SAFETY: no other symbol in the program is named `hstack_version`.
#[unsafe(no_mangle)]
pub extern "C" fn hstack_version() -> u32 { 1 }
```

- Wrap every foreign call in a safe Rust function that checks its inputs and converts the result.
- Use `CStr` and `CString` at the boundary. Never pass a Rust `&str` as a C string.
- Name who frees each pointer. Memory from C goes back to C's allocator, and memory from Rust goes back to Rust.
- Use `#[repr(C)]` for every struct that crosses the boundary.
- A panic must not unwind into C. Catch it with `std::panic::catch_unwind`, or declare the function `extern "C-unwind"` when the caller expects unwinding.
- Generate large bindings with `bindgen` instead of writing them by hand.

## Gates

- `cargo clippy -- -D clippy::undocumented_unsafe_blocks -D clippy::multiple_unsafe_ops_per_block`
- `cargo +nightly miri test`. Miri cannot run foreign calls, so test the pointer and layout logic around them under Miri, and test the calls themselves in a normal `cargo test`.
- Run the tests under AddressSanitizer on nightly when the crate allocates across the boundary: `RUSTFLAGS=-Zsanitizer=address cargo +nightly test --target <host-triple>`.
