//! A Node addon that lets Node start child processes with pipes in the cage.
//!
//! Node names no access list for the pipes of a child. Windows then uses a fixed list that lets
//! only the user, the administrators and the system write, and a restricted token passes no such
//! list. This file makes Node use the token's own default list, as its library `libuv` plans to do
//! (<https://github.com/libuv/libuv/pull/5467>). It runs in the cage and opens nothing there: a
//! caged program may set the access of its own pipes anyway.

use core::ffi::c_void;
use core::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{
    InitializeSecurityDescriptor, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_NT_HEADERS64,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Pipes::CreateNamedPipeA;
use windows_sys::Win32::System::SystemServices::{
    IMAGE_DOS_HEADER, IMAGE_IMPORT_DESCRIPTOR, SECURITY_DESCRIPTOR_REVISION,
};
use windows_sys::core::{s, w};

static REPLACED: AtomicBool = AtomicBool::new(false);

/// Node calls this when it loads the addon, once per thread that loads it.
///
/// # Safety
/// Only Node calls it, with its own environment and the addon's empty `exports`.
// SAFETY: Node looks the function up by this name, and each addon is a library of its own.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn napi_register_module_v1(
    _environment: *mut c_void,
    exports: *mut c_void,
) -> *mut c_void {
    // SAFETY: the main program is loaded for as long as the process lives.
    unsafe { replace_import() };
    if !REPLACED.load(Ordering::Relaxed) {
        eprintln!("pipefix: this program does not import CreateNamedPipeA, so nothing changed");
    }
    exports
}

/// Points the main program's import of `CreateNamedPipeA` at [`create_named_pipe`]. A second call
/// finds nothing left to replace.
///
/// # Safety
/// The main program must be a loaded 64-bit image, which every Node with this addon is.
unsafe fn replace_import() {
    // SAFETY: a null name asks for the main program, and the names end with a zero.
    let (base, original) = unsafe {
        let kernel = GetModuleHandleW(w!("kernel32.dll"));
        (
            GetModuleHandleW(null()).cast::<u8>(),
            GetProcAddress(kernel, s!("CreateNamedPipeA")),
        )
    };
    let Some(original) = original else { return };
    let original = original as usize;
    // SAFETY: a loaded image starts with these headers, and its import table ends with an entry
    // of zeros, as does each list of addresses in it.
    unsafe {
        let dos = &*base.cast::<IMAGE_DOS_HEADER>();
        let headers = &*base
            .offset(dos.e_lfanew as isize)
            .cast::<IMAGE_NT_HEADERS64>();
        let table = headers.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT as usize];
        if table.VirtualAddress == 0 {
            return;
        }
        let mut library = base
            .add(table.VirtualAddress as usize)
            .cast::<IMAGE_IMPORT_DESCRIPTOR>();
        while (*library).FirstThunk != 0 {
            let mut address = base.add((*library).FirstThunk as usize).cast::<usize>();
            while *address != 0 {
                if *address == original {
                    write(address, create_named_pipe as *const () as usize);
                }
                address = address.add(1);
            }
            library = library.add(1);
        }
    }
}

/// # Safety
/// `address` must be an entry of the main program's import table.
unsafe fn write(address: *mut usize, value: usize) {
    let mut before = 0;
    // SAFETY: the entry is one aligned word in a page of the loaded program. The page gets its old
    // protection back.
    unsafe {
        if VirtualProtect(
            address.cast(),
            size_of::<usize>(),
            PAGE_READWRITE,
            &raw mut before,
        ) != 0
        {
            address.write_volatile(value);
            REPLACED.store(true, Ordering::Relaxed);
            VirtualProtect(address.cast(), size_of::<usize>(), before, &raw mut before);
        }
    }
}

/// `CreateNamedPipeA`, with the token's default access list where the caller names none.
#[allow(clippy::too_many_arguments, reason = "Windows sets the signature")]
unsafe extern "system" fn create_named_pipe(
    name: *const u8,
    open_mode: u32,
    pipe_mode: u32,
    instances: u32,
    out_buffer: u32,
    in_buffer: u32,
    timeout: u32,
    security: *const SECURITY_ATTRIBUTES,
) -> HANDLE {
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    let mut with_descriptor = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: (&raw mut descriptor).cast(),
        bInheritHandle: 0,
    };
    // SAFETY: `security` is null or points at the caller's struct.
    let caller = unsafe { security.as_ref() };
    let names_none = caller.is_none_or(|caller| caller.lpSecurityDescriptor.is_null());
    if let Some(caller) = caller {
        with_descriptor.bInheritHandle = caller.bInheritHandle;
    }
    // SAFETY: the call fills a struct of its own type. It holds no access list afterwards, which
    // tells Windows to use the token's.
    let ready = unsafe {
        InitializeSecurityDescriptor((&raw mut descriptor).cast(), SECURITY_DESCRIPTOR_REVISION)
    } != 0;
    let security = if names_none && ready {
        &raw const with_descriptor
    } else {
        security
    };
    // SAFETY: the caller keeps the rules of this call. This library's own import still points at
    // Windows, because only the main program's was replaced.
    unsafe {
        CreateNamedPipeA(
            name, open_mode, pipe_mode, instances, out_buffer, in_buffer, timeout, security,
        )
    }
}
