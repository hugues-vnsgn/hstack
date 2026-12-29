//! The calls of the kernel that a private view leaves open.
//!
//! Three things lead out of a cage without a file or a network of its own: a socket to the host of
//! a virtual machine, the kernel's store for keys, and `io_uring`, which does what other calls do
//! without being asked about them. `bwrap --seccomp` gives this program to the kernel, which runs
//! it before each call of everything in the cage. All that it does not name is allowed.

#[cfg(test)]
mod tests;

/// What the program has to know of a processor type.
struct Processor {
    /// `AUDIT_ARCH_*`, how the kernel names it.
    name: u32,
    /// The number of the call `socket`.
    socket: u32,
    /// The numbers of `add_key`, `request_key` and `keyctl`.
    keys: [u32; 3],
}

#[cfg(any(test, target_arch = "x86_64"))]
const X64: Processor = Processor {
    name: 0xC000_003E,
    socket: 41,
    keys: [248, 249, 250],
};
#[cfg(any(test, target_arch = "aarch64"))]
const ARM64: Processor = Processor {
    name: 0xC000_00B7,
    socket: 198,
    keys: [217, 218, 219],
};

#[cfg(target_arch = "x86_64")]
const THIS: Processor = X64;
#[cfg(target_arch = "aarch64")]
const THIS: Processor = ARM64;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("the filter of the Linux cage knows only x86-64 and arm64");

/// `io_uring_setup`, `io_uring_enter` and `io_uring_register`, the same for all processors.
const IO_URING: [u32; 3] = [425, 426, 427];
/// The calls of x86-64 with short pointers have this bit in their number.
const X32: u32 = 0x4000_0000;
const AF_VSOCK: u32 = 40;

/// Where the kernel puts what the program can look at: the `struct seccomp_data`.
const CALL: u32 = 0;
const PROCESSOR: u32 = 4;
/// The low half, and the kernel looks at no more of a socket's family either.
const FIRST_ARGUMENT: u32 = 16;

/// The codes of `linux/bpf_common.h`: load a word, jump if equal, jump if not less, end.
const LOAD: u16 = 0x20;
const IF_EQUAL: u16 = 0x15;
const IF_AT_LEAST: u16 = 0x35;
const END: u16 = 0x06;

const ALLOW: u32 = 0x7FFF_0000;
/// Together with the number of an error, the call fails with that error.
const FAIL: u32 = 0x0005_0000;
const NOT_IMPLEMENTED: u32 = FAIL | 38;
const NO_SUCH_FAMILY: u32 = FAIL | 97;

/// The bytes for `bwrap --seccomp`, for the processor type that hStack was built for.
pub(super) fn program() -> Vec<u8> {
    program_for(&THIS)
}

fn program_for(processor: &Processor) -> Vec<u8> {
    let refused = [&processor.keys[..], &IO_URING].concat();
    // How many steps a jump leaves out. The program ends with the three answers.
    let to_not_implemented = |left: usize| u8::try_from(left + 4).expect("the program is short");
    let mut steps = vec![
        (LOAD, 0, 0, PROCESSOR),
        (
            IF_EQUAL,
            0,
            to_not_implemented(refused.len() + 2),
            processor.name,
        ),
        (LOAD, 0, 0, CALL),
        (IF_AT_LEAST, to_not_implemented(refused.len()), 0, X32),
    ];
    steps.extend(refused.iter().enumerate().map(|(at, call)| {
        let left = refused.len() - at - 1;
        (IF_EQUAL, to_not_implemented(left), 0, *call)
    }));
    steps.extend([
        (IF_EQUAL, 0, 2, processor.socket),
        (LOAD, 0, 0, FIRST_ARGUMENT),
        (IF_EQUAL, 2, 0, AF_VSOCK),
        (END, 0, 0, ALLOW),
        (END, 0, 0, NOT_IMPLEMENTED),
        (END, 0, 0, NO_SUCH_FAMILY),
    ]);
    let bytes = |(code, yes, no, value): (u16, u8, u8, u32)| {
        let [a, b] = code.to_ne_bytes();
        let [c, d, e, f] = value.to_ne_bytes();
        [a, b, yes, no, c, d, e, f]
    };
    steps.into_iter().flat_map(bytes).collect()
}
