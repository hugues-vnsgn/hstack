//! Safe wrappers around the Windows calls. Every `unsafe` block of the trial is in this file.
//!
//! The file uses no `std::os::windows`, so `cargo check` and `clippy` read all of it on a Mac too.

use std::ffi::c_void;
use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile,
};
use windows_sys::Win32::Security::{
    ACL, CheckTokenMembership, CreateRestrictedToken, DACL_SECURITY_INFORMATION,
    DISABLE_MAX_PRIVILEGE, FreeSid, GetKernelObjectSecurity, GetSecurityDescriptorDacl,
    GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
    SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SetKernelObjectSecurity, SetTokenInformation,
    TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DEFAULT_DACL, TOKEN_DUPLICATE, TOKEN_GROUPS,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenDefaultDacl, TokenLogonSid, TokenUser,
};
use windows_sys::Win32::Security::{InitializeSecurityDescriptor, SECURITY_DESCRIPTOR};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_FIRST_PIPE_INSTANCE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    READ_CONTROL, WRITE_DAC,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW,
    GetProcessWindowStation, GetUserObjectInformationW, HDESK, HWINSTA, SetProcessWindowStation,
    UOI_NAME,
};
use windows_sys::Win32::System::SystemServices::SECURITY_DESCRIPTOR_REVISION;
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_UNICODE_ENVIRONMENT,
    CreateProcessAsUserW, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetCurrentThread, GetCurrentThreadId,
    GetExitCodeProcess, GetStartupInfoW, InitializeProcThreadAttributeList, OpenProcess,
    OpenProcessToken, OpenThread, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_DUP_HANDLE, PROCESS_INFORMATION, PROCESS_QUERY_INFORMATION, PROCESS_TERMINATE,
    PROCESS_VM_READ, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, THREAD_GET_CONTEXT,
    TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

const SE_GROUP_ENABLED: u32 = 4;
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    wide(&path.to_string_lossy())
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn check_code(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.cast_signed()))
    }
}

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).expect("a Windows struct is smaller than 4 GB")
}

/// A kernel handle that this program opened.
pub struct Handle(HANDLE);

impl Handle {
    fn new(raw: HANDLE) -> io::Result<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: `new` accepts only an open handle, and nothing else closes it.
        unsafe { CloseHandle(self.0) };
    }
}

/// Memory that Windows allocated with `LocalAlloc`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a call that documents `LocalFree`, and is freed once.
        unsafe { LocalFree(self.0) };
    }
}

/// Copies a string that Windows allocated with `LocalAlloc`, and frees it.
fn take_string(raw: *mut u16) -> String {
    let owned = Local(raw.cast());
    let mut text = Vec::new();
    let mut at = owned.0.cast::<u16>().cast_const();
    loop {
        // SAFETY: Windows ends the string with a zero, and the loop stops there.
        let unit = unsafe { *at };
        if unit == 0 {
            return String::from_utf16_lossy(&text);
        }
        text.push(unit);
        // SAFETY: the unit was not the last one, so the next one is in the same string.
        at = unsafe { at.add(1) };
    }
}

pub struct Sid {
    memory: Local,
    pub text: String,
}

impl Sid {
    pub fn parse(text: &str) -> io::Result<Self> {
        let mut raw: PSID = null_mut();
        // SAFETY: the text ends with a zero, and `raw` receives a pointer that `Local` frees.
        check(unsafe { ConvertStringSidToSidW(wide(text).as_ptr(), &raw mut raw) })?;
        Ok(Self {
            memory: Local(raw),
            text: text.to_owned(),
        })
    }

    fn raw(&self) -> PSID {
        self.memory.0
    }
}

fn sid_text(sid: PSID) -> io::Result<String> {
    let mut raw = null_mut();
    // SAFETY: every caller passes a SID that Windows just returned and that is still alive.
    check(unsafe { ConvertSidToStringSidW(sid, &raw mut raw) })?;
    Ok(take_string(raw))
}

/// An access list in the binary form that Windows calls take, parsed from SDDL.
struct Descriptor(Local);

impl Descriptor {
    fn parse(sddl: &str) -> io::Result<Self> {
        let mut raw = null_mut();
        // SAFETY: the text ends with a zero, `raw` receives a pointer that `Local` frees, and the
        // size is optional.
        check(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                SDDL_REVISION_1,
                &raw mut raw,
                null_mut(),
            )
        })?;
        Ok(Self(Local(raw)))
    }

    /// The access list inside this descriptor. It lives as long as the descriptor.
    fn dacl(&self) -> io::Result<*mut ACL> {
        let (mut present, mut defaulted, mut acl) = (0, 0, null_mut());
        // SAFETY: the descriptor is valid, and the three results are local variables.
        check(unsafe {
            GetSecurityDescriptorDacl(self.0.0, &raw mut present, &raw mut acl, &raw mut defaulted)
        })?;
        // A missing list would mean "everybody may do everything".
        if present == 0 || acl.is_null() {
            return Err(io::Error::other("the SDDL text has no access list"));
        }
        Ok(acl)
    }
}

/// Replaces the access list of `path` and updates what the files below inherit.
pub fn set_access(path: &Path, sddl: &str) -> io::Result<()> {
    let descriptor = Descriptor::parse(sddl)?;
    let acl = descriptor.dacl()?;
    // SAFETY: the path ends with a zero, and `acl` lives in `descriptor` until the call returns.
    check_code(unsafe {
        SetNamedSecurityInfoW(
            wide_path(path).as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null(),
        )
    })
}

fn open_for_access(path: &Path, access: u32) -> io::Result<Handle> {
    // SAFETY: the path ends with a zero, and the optional pointers are null.
    Handle::new(unsafe {
        CreateFileW(
            wide_path(path).as_ptr(),
            access,
            SHARE_ALL,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        )
    })
}

/// Replaces the access list of this one folder. Unlike [`set_access`], it does not walk the tree
/// below, which matters on a whole user profile.
pub fn set_access_here(path: &Path, sddl: &str) -> io::Result<()> {
    let descriptor = Descriptor::parse(sddl)?;
    let handle = open_for_access(path, READ_CONTROL | WRITE_DAC)?;
    // SAFETY: the handle is open for WRITE_DAC and the descriptor is valid.
    check(unsafe { SetKernelObjectSecurity(handle.0, DACL_SECURITY_INFORMATION, descriptor.0.0) })
}

/// The access list of a file, a folder or a device, as SDDL.
pub fn access_of(path: &Path) -> io::Result<String> {
    access_of_object(open_for_access(path, READ_CONTROL)?.0)
}

/// The access list of this program's own process, as SDDL.
pub fn access_of_this_process() -> io::Result<String> {
    // SAFETY: the pseudo handle of this process is always valid.
    access_of_object(unsafe { GetCurrentProcess() })
}

fn access_of_object(object: HANDLE) -> io::Result<String> {
    let mut needed = 0;
    // SAFETY: a null buffer of size zero only asks for the size.
    unsafe {
        GetKernelObjectSecurity(
            object,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            0,
            &raw mut needed,
        )
    };
    let mut buffer = aligned(needed);
    // SAFETY: the buffer holds `needed` bytes and is aligned for a descriptor.
    check(unsafe {
        GetKernelObjectSecurity(
            object,
            DACL_SECURITY_INFORMATION,
            buffer.as_mut_ptr().cast(),
            needed,
            &raw mut needed,
        )
    })?;
    let mut text = null_mut();
    // SAFETY: the buffer holds the descriptor that the call above wrote.
    check(unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            buffer.as_mut_ptr().cast(),
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut text,
            null_mut(),
        )
    })?;
    Ok(take_string(text))
}

/// At least `bytes` bytes, aligned for a pointer. It is never empty.
fn aligned(bytes: u32) -> Vec<u64> {
    vec![0; (bytes as usize).div_ceil(8).max(1)]
}

fn own_token() -> io::Result<Handle> {
    let mut raw = null_mut();
    // SAFETY: the pseudo handle of this process is always valid, and `raw` is a local variable.
    check(unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
            &raw mut raw,
        )
    })?;
    Handle::new(raw)
}

fn token_information(token: &Handle, class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<u64>> {
    let mut needed = 0;
    // SAFETY: a null buffer of size zero only asks for the size.
    unsafe { GetTokenInformation(token.0, class, null_mut(), 0, &raw mut needed) };
    let mut buffer = aligned(needed);
    // SAFETY: the buffer holds `needed` bytes and is aligned for the token structs.
    check(unsafe {
        GetTokenInformation(
            token.0,
            class,
            buffer.as_mut_ptr().cast(),
            needed,
            &raw mut needed,
        )
    })?;
    Ok(buffer)
}

pub fn user_sid() -> io::Result<String> {
    let buffer = token_information(&own_token()?, TokenUser)?;
    // SAFETY: Windows filled the buffer with a TOKEN_USER, and it is aligned for one.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_text(user.User.Sid)
}

pub fn logon_sid() -> io::Result<String> {
    let buffer = token_information(&own_token()?, TokenLogonSid)?;
    // SAFETY: Windows filled the buffer with a TOKEN_GROUPS, and it is aligned for one.
    let groups = unsafe { &*buffer.as_ptr().cast::<TOKEN_GROUPS>() };
    if groups.GroupCount == 0 {
        return Err(io::Error::other("this logon session has no logon SID"));
    }
    sid_text(groups.Groups[0].Sid)
}

pub fn is_administrator() -> io::Result<bool> {
    let administrators = Sid::parse("S-1-5-32-544")?;
    let mut member = 0;
    // SAFETY: a null token means the caller's own, and the SID lives until the call returns.
    check(unsafe { CheckTokenMembership(null_mut(), administrators.raw(), &raw mut member) })?;
    Ok(member != 0)
}

/// A copy of this program's token that passes an access check only where `own`, or one of the
/// groups that every Windows program needs, is allowed as well.
///
/// `logon` adds the logon session, which may use the user's desktop. It may also read the memory
/// of every program there. Without it the cage needs a [`Station`] of its own.
pub fn restricted_token(own: &Sid, logon: bool) -> io::Result<Handle> {
    let mut groups = vec![
        "S-1-1-0".to_owned(),      // Everyone, for devices such as NUL
        "S-1-5-32-545".to_owned(), // Users, for Windows and Program Files
        "S-1-5-12".to_owned(),     // RESTRICTED, which Windows allows to read the registry
    ];
    if logon {
        groups.push(logon_sid()?);
    }
    let groups = groups
        .iter()
        .map(|text| Sid::parse(text))
        .collect::<io::Result<Vec<_>>>()?;
    let restricting: Vec<_> = groups
        .iter()
        .chain([own])
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: sid.raw(),
            Attributes: 0,
        })
        .collect();
    let base = own_token()?;
    let mut raw = null_mut();
    // SAFETY: `restricting` and the SIDs that it points to live until the call returns.
    check(unsafe {
        CreateRestrictedToken(
            base.0,
            DISABLE_MAX_PRIVILEGE,
            0,
            null(),
            0,
            null(),
            u32::try_from(restricting.len()).expect("five groups at most"),
            restricting.as_ptr(),
            &raw mut raw,
        )
    })?;
    let token = Handle::new(raw)?;

    // Without `own` here, a caged program may not open the processes and pipes that it creates.
    let access = format!(
        "D:(A;;GA;;;{})(A;;GA;;;SY)(A;;GA;;;{})",
        user_sid()?,
        own.text
    );
    set_default_access(&token, &access)?;
    Ok(token)
}

/// Sets the access list that new processes, threads and unnamed pipes of `token` get.
fn set_default_access(token: &Handle, sddl: &str) -> io::Result<()> {
    let descriptor = Descriptor::parse(sddl)?;
    let default = TOKEN_DEFAULT_DACL {
        DefaultDacl: descriptor.dacl()?,
    };
    // SAFETY: Windows copies the list, which lives in `descriptor` until the call returns.
    check(unsafe {
        SetTokenInformation(
            token.0,
            TokenDefaultDacl,
            (&raw const default).cast(),
            size_of_u32::<TOKEN_DEFAULT_DACL>(),
        )
    })
}

/// Takes this process, its current thread, and every program that it starts from now on away from
/// a caged program. Windows lets the whole logon session read a process, and a cage needs the
/// logon SID. Afterwards only the user and the system may open them, which a cage does not pass.
pub fn protect_this_process() -> io::Result<()> {
    let user = user_sid()?;
    set_default_access(&own_token()?, &format!("D:(A;;GA;;;{user})(A;;GA;;;SY)"))?;
    // 0x1FFFFF is every right on a process, and on a thread.
    let descriptor = Descriptor::parse(&format!("D:P(A;;0x1FFFFF;;;{user})(A;;0x1FFFFF;;;SY)"))?;
    // SAFETY: the pseudo handles of this process and thread are always valid.
    for object in unsafe { [GetCurrentProcess(), GetCurrentThread()] } {
        // SAFETY: the handle has every right, and the descriptor is valid.
        check(unsafe {
            SetKernelObjectSecurity(object, DACL_SECURITY_INFORMATION, descriptor.0.0)
        })?;
    }
    Ok(())
}

/// An AppContainer that may use the internet and holds no other capability.
pub struct Container {
    pub name: String,
    pub sid: Sid,
    internet: Sid,
}

impl Container {
    pub fn create(name: &str) -> io::Result<Self> {
        let internet = Sid::parse("S-1-15-3-1")?;
        let capability = SID_AND_ATTRIBUTES {
            Sid: internet.raw(),
            Attributes: SE_GROUP_ENABLED,
        };
        let title = wide(name);
        let mut raw: PSID = null_mut();
        // SAFETY: the strings end with a zero, and the capability lives until the call returns.
        let result = unsafe {
            CreateAppContainerProfile(
                title.as_ptr(),
                title.as_ptr(),
                title.as_ptr(),
                &raw const capability,
                1,
                &raw mut raw,
            )
        };
        if result < 0 {
            return Err(io::Error::other(format!(
                "CreateAppContainerProfile: 0x{:08X}",
                result.cast_unsigned()
            )));
        }
        let text = sid_text(raw);
        // SAFETY: this call documents `FreeSid`, and the text above is already a copy.
        unsafe { FreeSid(raw) };
        Ok(Self {
            name: name.to_owned(),
            sid: Sid::parse(&text?)?,
            internet,
        })
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: the name ends with a zero.
        unsafe { DeleteAppContainerProfile(wide(&self.name).as_ptr()) };
    }
}

/// A Job Object that ends everything in it when it is dropped, and that nothing may leave.
struct Job(Handle);

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: both pointers are optional.
        let handle = Handle::new(unsafe { CreateJobObjectW(null(), null()) })?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the class, the struct and the size belong together.
        check(unsafe {
            SetInformationJobObject(
                handle.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_u32::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>(),
            )
        })?;
        Ok(Self(handle))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle is open until this struct is gone.
        unsafe { TerminateJobObject(self.0.0, 1) };
    }
}

/// The extra settings of a new process.
struct Attributes(Vec<u64>);

impl Attributes {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: a null list only asks for the size.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &raw mut size) };
        let mut buffer = aligned(u32::try_from(size).map_err(io::Error::other)?);
        // SAFETY: the buffer holds `size` bytes.
        check(unsafe {
            InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), count, 0, &raw mut size)
        })?;
        Ok(Self(buffer))
    }

    /// Windows keeps the pointer, so `values` must outlive this list.
    fn set<T>(&mut self, attribute: u32, values: &[T]) -> io::Result<()> {
        // SAFETY: the list is initialized, and the pointer and the size describe `values`. The one
        // caller declares every value before the list, so the list is dropped first.
        check(unsafe {
            UpdateProcThreadAttribute(
                self.0.as_mut_ptr().cast(),
                0,
                attribute as usize,
                values.as_ptr().cast(),
                size_of_val(values),
                null_mut(),
                null(),
            )
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: `new` returns only an initialized list.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

/// Opens a file that the new process inherits.
fn inheritable(path: &Path, access: u32, disposition: u32) -> io::Result<Handle> {
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of_u32::<SECURITY_ATTRIBUTES>(),
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    // SAFETY: the path ends with a zero, and `security` lives until the call returns.
    Handle::new(unsafe {
        CreateFileW(
            wide_path(path).as_ptr(),
            access,
            SHARE_ALL,
            &raw const security,
            disposition,
            0,
            null_mut(),
        )
    })
}

/// A window station with one desktop, apart from the user's windows and clipboard.
pub struct Station {
    station: HWINSTA,
    desktop: HDESK,
    /// As a new process takes it: the station, a backslash and the desktop.
    name: String,
}

impl Station {
    /// Creates a station that the user, the system and `own` may use.
    pub fn create(own: &Sid) -> io::Result<Self> {
        const DESKTOP: &str = "cage";
        let descriptor = Descriptor::parse(&format!(
            "D:P(A;;GA;;;{})(A;;GA;;;SY)(A;;GA;;;{})",
            user_sid()?,
            own.text
        ))?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of_u32::<SECURITY_ATTRIBUTES>(),
            lpSecurityDescriptor: descriptor.0.0,
            bInheritHandle: 0,
        };
        // SAFETY: the call takes nothing.
        let before = unsafe { GetProcessWindowStation() };
        // SAFETY: Windows picks the name when it is null, and `security` lives until the end.
        let station = unsafe { CreateWindowStationW(null(), 0, GENERIC_ALL, &raw const security) };
        if station.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut made = Self {
            station,
            desktop: null_mut(),
            name: String::new(),
        };
        // A new desktop goes to the station of the process, so the process visits the new one.
        // SAFETY: the station is open.
        check(unsafe { SetProcessWindowStation(station) })?;
        // SAFETY: the name ends with a zero, the two reserved pointers are null, and `security`
        // lives until the call returns.
        made.desktop = unsafe {
            CreateDesktopW(
                wide(DESKTOP).as_ptr(),
                null(),
                null(),
                0,
                GENERIC_ALL,
                &raw const security,
            )
        };
        let result = io::Error::last_os_error();
        // SAFETY: the process still owns its first station.
        check(unsafe { SetProcessWindowStation(before) })?;
        if made.desktop.is_null() {
            return Err(result);
        }
        let mut text = [0_u16; 128];
        let mut needed = 0;
        // SAFETY: the station is open, and the size is that of the buffer.
        check(unsafe {
            GetUserObjectInformationW(
                station,
                UOI_NAME,
                text.as_mut_ptr().cast(),
                size_of_u32::<[u16; 128]>(),
                &raw mut needed,
            )
        })?;
        let end = text.iter().position(|unit| *unit == 0).unwrap_or(0);
        made.name = format!(r"{}\{DESKTOP}", String::from_utf16_lossy(&text[..end]));
        Ok(made)
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        if !self.desktop.is_null() {
            // SAFETY: the desktop is open, and closed once.
            unsafe { CloseDesktop(self.desktop) };
        }
        // SAFETY: the station is open, and closed once.
        unsafe { CloseWindowStation(self.station) };
    }
}

/// Which limits a new process gets.
pub enum Confine<'a> {
    Nothing,
    Container(&'a Container),
    /// The token, and the station if the cage has its own.
    Token(&'a Handle, Option<&'a Station>),
}

pub struct Start<'a> {
    pub command_line: &'a str,
    pub folder: &'a Path,
    /// `NAME=value` pairs, sorted by name.
    pub environment: &'a [String],
    pub output: &'a Path,
    pub confine: Confine<'a>,
    pub limit: Duration,
}

pub enum End {
    Exit(u32),
    TimedOut,
}

/// Starts a process, waits for it, and ends its job. Without a cage there is no job.
pub fn run(start: &Start<'_>) -> io::Result<End> {
    let input = inheritable(Path::new(r"\\.\NUL"), GENERIC_READ, OPEN_EXISTING)?;
    let output = inheritable(start.output, GENERIC_WRITE, CREATE_ALWAYS)?;
    let job = match start.confine {
        Confine::Nothing => None,
        Confine::Container(_) | Confine::Token(..) => Some(Job::new()?),
    };

    let handles = [input.0, output.0];
    let jobs: Vec<HANDLE> = job.iter().map(|job| job.0.0).collect();
    let mut capabilities = Vec::new();
    let mut container = Vec::new();
    if let Confine::Container(profile) = start.confine {
        capabilities.push(SID_AND_ATTRIBUTES {
            Sid: profile.internet.raw(),
            Attributes: SE_GROUP_ENABLED,
        });
        container.push(SECURITY_CAPABILITIES {
            AppContainerSid: profile.sid.raw(),
            Capabilities: capabilities.as_mut_ptr(),
            CapabilityCount: 1,
            Reserved: 0,
        });
    }
    let mut attributes = Attributes::new(3)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    if !jobs.is_empty() {
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    }
    if !container.is_empty() {
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &container)?;
    }

    // PowerShell does not start with a restricted token unless the desktop is named.
    let mut desktop = wide(&match (&start.confine, desktop()) {
        (Confine::Token(_, Some(station)), _) => station.name.clone(),
        (_, inherited) if inherited.is_empty() => r"winsta0\default".to_owned(),
        (_, inherited) => inherited,
    });
    let mut info = STARTUPINFOEXW::default();
    if matches!(start.confine, Confine::Token(..)) {
        info.StartupInfo.lpDesktop = desktop.as_mut_ptr();
    }
    info.StartupInfo.cb = size_of_u32::<STARTUPINFOEXW>();
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = input.0;
    info.StartupInfo.hStdOutput = output.0;
    info.StartupInfo.hStdError = output.0;
    info.lpAttributeList = attributes.0.as_mut_ptr().cast();

    let mut command_line = wide(start.command_line);
    let environment: Vec<u16> = start
        .environment
        .iter()
        .flat_map(|pair| wide(pair))
        .chain([0])
        .collect();
    let folder = wide_path(start.folder);
    let flags = CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT;
    let mut process = PROCESS_INFORMATION::default();
    if let Confine::Token(token, _) = start.confine {
        // SAFETY: every pointer is to a local value that lives until the call returns, the strings
        // end with a zero, and the flags match the environment and the startup struct.
        check(unsafe {
            CreateProcessAsUserW(
                token.0,
                null(),
                command_line.as_mut_ptr(),
                null(),
                null(),
                1,
                flags,
                environment.as_ptr().cast(),
                folder.as_ptr(),
                (&raw const info).cast(),
                &raw mut process,
            )
        })?;
    } else {
        // SAFETY: as above.
        check(unsafe {
            CreateProcessW(
                null(),
                command_line.as_mut_ptr(),
                null(),
                null(),
                1,
                flags,
                environment.as_ptr().cast(),
                folder.as_ptr(),
                (&raw const info).cast(),
                &raw mut process,
            )
        })?;
    }
    let _thread = Handle::new(process.hThread)?;
    let child = Handle::new(process.hProcess)?;

    let limit = u32::try_from(start.limit.as_millis()).map_err(io::Error::other)?;
    // SAFETY: the handle is open.
    match unsafe { WaitForSingleObject(child.0, limit) } {
        WAIT_OBJECT_0 => {
            let mut code = 0;
            // SAFETY: the handle is open, and `code` is a local variable.
            check(unsafe { GetExitCodeProcess(child.0, &raw mut code) })?;
            Ok(End::Exit(code))
        }
        WAIT_TIMEOUT => {
            // SAFETY: the handle is of the process that this function started.
            unsafe { TerminateProcess(child.0, 1) };
            Ok(End::TimedOut)
        }
        _ => Err(io::Error::last_os_error()),
    }
}

/// Starts a process that shares nothing with this one, and does not wait for it.
pub fn start_detached(command_line: &str, leave_job: bool) -> io::Result<()> {
    let mut command_line = wide(command_line);
    let mut info = STARTUPINFOW {
        cb: size_of_u32::<STARTUPINFOW>(),
        ..Default::default()
    };
    let mut flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    if leave_job {
        flags |= CREATE_BREAKAWAY_FROM_JOB;
    }
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is null or to a local value that lives until the call returns.
    check(unsafe {
        CreateProcessW(
            null(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            0,
            flags,
            null(),
            null(),
            &raw mut info,
            &raw mut process,
        )
    })?;
    drop(Handle::new(process.hThread)?);
    drop(Handle::new(process.hProcess)?);
    Ok(())
}

/// Asks for one right on another process, and does nothing with it.
pub fn may_open_process(pid: u32, right: &str) -> io::Result<()> {
    let access = match right {
        "memory" => PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
        "handles" => PROCESS_DUP_HANDLE,
        "change-access" => WRITE_DAC,
        "stop" => PROCESS_TERMINATE,
        _ => return Err(io::Error::other(format!("unknown right {right}"))),
    };
    // SAFETY: the call takes no pointer.
    Handle::new(unsafe { OpenProcess(access, 0, pid) }).map(drop)
}

pub fn this_thread() -> u32 {
    // SAFETY: the call takes nothing and cannot fail.
    unsafe { GetCurrentThreadId() }
}

/// Asks for the right to read a thread's registers. It reads nothing.
pub fn may_open_thread(thread: u32) -> io::Result<()> {
    // SAFETY: the call takes no pointer.
    Handle::new(unsafe { OpenThread(THREAD_GET_CONTEXT, 0, thread) }).map(drop)
}

/// Whose access list a new named pipe gets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PipeAccess {
    /// The fixed list that Windows uses when the program names none.
    Windows,
    /// The default list of the program's token.
    Token,
}

/// Creates a named pipe with one instance, and does not wait for a client.
pub fn create_pipe(name: &str, access: PipeAccess) -> io::Result<Handle> {
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    // SAFETY: the call fills a struct of its own type. It holds no access list afterwards, which
    // tells Windows to use the token's.
    check(unsafe {
        InitializeSecurityDescriptor((&raw mut descriptor).cast(), SECURITY_DESCRIPTOR_REVISION)
    })?;
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of_u32::<SECURITY_ATTRIBUTES>(),
        lpSecurityDescriptor: (&raw mut descriptor).cast(),
        bInheritHandle: 0,
    };
    // SAFETY: the name ends with a zero, and the descriptor lives until the call returns.
    Handle::new(unsafe {
        CreateNamedPipeW(
            wide(name).as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | WRITE_DAC,
            PIPE_TYPE_BYTE,
            1,
            4096,
            4096,
            0,
            match access {
                PipeAccess::Windows => null(),
                PipeAccess::Token => &raw const security,
            },
        )
    })
}

pub fn access_of_pipe(pipe: &Handle) -> io::Result<String> {
    access_of_object(pipe.0)
}

/// Opens the other end of a named pipe with the rights that Node asks for.
pub fn open_pipe_as_node(name: &str) -> io::Result<()> {
    // SAFETY: the name ends with a zero, and the optional pointers are null.
    Handle::new(unsafe {
        CreateFileW(
            wide(name).as_ptr(),
            GENERIC_READ | GENERIC_WRITE | WRITE_DAC,
            0,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    })
    .map(drop)
}

/// The window station and desktop that this program was given. Empty means "not told".
pub fn desktop() -> String {
    let mut info = STARTUPINFOW::default();
    // SAFETY: the call fills a struct of its own type, and cannot fail.
    unsafe { GetStartupInfoW(&raw mut info) };
    let mut text = Vec::new();
    let mut at = info.lpDesktop.cast_const();
    while !at.is_null() {
        // SAFETY: the string ends with a zero, where the loop stops. It is never freed.
        let unit = unsafe { *at };
        if unit == 0 {
            break;
        }
        text.push(unit);
        // SAFETY: the unit was not the last one.
        at = unsafe { at.add(1) };
    }
    String::from_utf16_lossy(&text)
}
