use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::process::Command;

use super::*;

const NOT_THERE: i32 = libc::ENOSYS;
const NO_FAMILY: i32 = libc::EAFNOSUPPORT;

/// Makes a call that the kernel refuses in any case, because its arguments make no sense. So it
/// changes nothing, and the number of the error tells who refused it.
#[expect(unsafe_code, reason = "no crate has a safe call for these")]
fn error_of(call: libc::c_long, first: u64) -> i32 {
    const NEITHER_ADDRESS_NOR_KIND_OF_SOCKET: u64 = 0x70;
    // SAFETY: nothing of this process lies at these addresses, and the kernel checks them itself.
    let answer = unsafe {
        libc::syscall(
            call,
            first,
            NEITHER_ADDRESS_NOR_KIND_OF_SOCKET,
            0_u64,
            0_u64,
            0_u64,
        )
    };
    assert_eq!(answer, -1, "call {call} did something");
    io::Error::last_os_error().raw_os_error().unwrap()
}

/// Every call that the filter names, with the error that it gives.
fn answers() -> Vec<(&'static str, i32, i32)> {
    let vsock = u64::from(AF_VSOCK);
    [
        ("io_uring_setup", libc::SYS_io_uring_setup, 1, NOT_THERE),
        (
            "io_uring_enter",
            libc::SYS_io_uring_enter,
            u64::MAX,
            NOT_THERE,
        ),
        (
            "io_uring_register",
            libc::SYS_io_uring_register,
            u64::MAX,
            NOT_THERE,
        ),
        ("add_key", libc::SYS_add_key, 0, NOT_THERE),
        ("request_key", libc::SYS_request_key, 0, NOT_THERE),
        ("keyctl", libc::SYS_keyctl, u64::MAX, NOT_THERE),
        ("the VM's host", libc::SYS_socket, vsock, NO_FAMILY),
        (
            "the same, with a bit that the kernel ignores",
            libc::SYS_socket,
            1 << 32 | vsock,
            NO_FAMILY,
        ),
    ]
    .map(|(name, call, first, refused)| (name, error_of(call, first), refused))
    .into()
}

#[test]
#[ignore = "only `the_filter_refuses_what_a_private_view_leaves_open` starts it, under the filter"]
fn under_the_filter() {
    for (name, error, refused) in answers() {
        assert_eq!(error, refused, "{name}");
    }
    // What a tool needs still works: its own sockets, and a shell that starts a program.
    std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    std::os::unix::net::UnixStream::pair().unwrap();
    assert!(
        Command::new("/bin/sh")
            .args(["-c", "true"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn the_filter_refuses_what_a_private_view_leaves_open() {
    if !Path::new("/usr/bin/bwrap").exists() {
        crate::os::testing::cage_not_run("bubblewrap is not installed");
        return;
    }
    for (name, error, refused) in answers() {
        assert_ne!(error, refused, "{name} fails the same way without a filter");
    }
    let folder = tempfile::tempdir().unwrap();
    let filter = folder.path().join("filter");
    fs::write(&filter, program()).unwrap();
    let inside = "os::linux::filter::tests::under_the_filter";
    let done = Command::new("/usr/bin/bwrap")
        .args(["--bind", "/", "/", "--dev", "/dev", "--seccomp", "0", "--"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", inside, "--ignored"])
        .stdin(File::open(&filter).unwrap())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout) + String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success() && said.contains("1 passed"), "{said}");
}

/// The bytes that the trial's `cage.py` made for x86-64. They held on GitHub, with every attack.
#[test]
fn the_filter_for_x64_is_the_one_that_was_tried_there() {
    let tried = [
        "2000000004000000",
        "1500000c3e0000c0",
        "2000000000000000",
        "35000a0000000040",
        "15000900f8000000",
        "15000800f9000000",
        "15000700fa000000",
        "15000600a9010000",
        "15000500aa010000",
        "15000400ab010000",
        "1500000229000000",
        "2000000010000000",
        "1500020028000000",
        "060000000000ff7f",
        "0600000026000500",
        "0600000061000500",
    ];
    let hex: Vec<String> = program_for(&X64)
        .chunks(8)
        .map(|step| step.iter().map(|byte| format!("{byte:02x}")).collect())
        .collect();
    assert_eq!(hex, tried);
}
