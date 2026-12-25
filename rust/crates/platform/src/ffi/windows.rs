//! Win32 calls (ADR 0064). Each function returns safe types; callers live in the platform modules.
#![allow(unsafe_code)]

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The SID of the user this process runs as, as text (`S-1-5-21-…`). Windows' answer to the Unix uid: pipe names
/// carry it (the pipe namespace is shared by every session of the machine) and the control pipe compares it with
/// the client's.
pub fn user_sid() -> Option<String> {
    // SAFETY: GetCurrentProcess returns a pseudo handle that needs no closing.
    token_user_sid(unsafe { GetCurrentProcess() })
}

/// The user SID of another process (pipe peer checks); None when it cannot be opened – usually another user's.
pub fn process_user_sid(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
    let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    token_user_sid(process.0)
}

fn token_user_sid(process: HANDLE) -> Option<String> {
    // SAFETY: the token handle is opened here and closed before returning; the buffer is sized by the first
    // GetTokenInformation call and holds a TOKEN_USER whose SID points into the same buffer; the string from
    // ConvertSidToStringSidW is NUL-terminated and released with LocalFree after copying.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &raw mut token) == 0 {
            return None;
        }
        let mut needed = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &raw mut needed);
        // u64 elements keep the buffer aligned for TOKEN_USER
        let mut buffer = vec![0u64; usize::try_from(needed).ok()?.div_ceil(8)];
        let ok = GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), needed, &raw mut needed);
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &raw mut text) == 0 || text.is_null() {
            return None;
        }
        let mut length = 0usize;
        while *text.add(length) != 0 {
            length += 1;
        }
        let sid = String::from_utf16(std::slice::from_raw_parts(text, length)).ok();
        LocalFree(text.cast());
        sid
    }
}

/// Fills `buffer` from the system's preferred random generator (`BCryptGenRandom`, the source behind Rust's own
/// randomness on Windows) – the counterpart of `/dev/urandom`.
pub fn random_fill(buffer: &mut [u8]) -> std::io::Result<()> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    for chunk in buffer.chunks_mut(u32::MAX as usize) {
        let length = u32::try_from(chunk.len()).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        // SAFETY: `chunk` is writable for `length` bytes; a null algorithm handle is allowed together with
        // BCRYPT_USE_SYSTEM_PREFERRED_RNG.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                chunk.as_mut_ptr(),
                length,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status != 0 {
            return Err(std::io::Error::other(format!("BCryptGenRandom failed: 0x{status:08X}")));
        }
    }
    Ok(())
}

/// One row of the process snapshot: pid, parent pid, executable file name (no path).
pub type ProcessRow = (u32, u32, String);

/// Every process of the machine with its parent (`CreateToolhelp32Snapshot`). Windows reuses pids quickly and a
/// parent pid may already belong to another process – callers compare image paths, never trust the pid alone.
pub fn processes() -> Option<Vec<ProcessRow>> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    // SAFETY: the snapshot handle is checked and closed before returning; `entry` is a plain struct whose dwSize is
    // set as the API requires, and szExeFile is NUL-terminated within its fixed length.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut rows = Vec::new();
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0);
        let mut ok = Process32FirstW(snapshot, &raw mut entry);
        while ok != 0 {
            let length = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            rows.push((
                entry.th32ProcessID,
                entry.th32ParentProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..length]),
            ));
            ok = Process32NextW(snapshot, &raw mut entry);
        }
        CloseHandle(snapshot);
        Some(rows)
    }
}

/// An open process handle, closed on drop.
struct Process(HANDLE);

impl Process {
    fn open(pid: u32, access: u32) -> Option<Self> {
        use windows_sys::Win32::System::Threading::OpenProcess;
        // SAFETY: OpenProcess has no memory preconditions; a null result means failure.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        (!handle.is_null()).then_some(Self(handle))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by OpenProcess and is closed exactly once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Full path of the executable of `pid` (`QueryFullProcessImageNameW`).
pub fn image_path(pid: u32) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    use windows_sys::Win32::System::Threading::{PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buffer = vec![0u16; 32_768];
    let mut length = u32::try_from(buffer.len()).ok()?;
    // SAFETY: the buffer is writable for `length` UTF-16 units; the call writes at most that many and stores the
    // written length (without NUL) back into `length`.
    let ok = unsafe { QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &raw mut length) };
    if ok == 0 {
        return None;
    }
    buffer.truncate(usize::try_from(length).ok()?);
    Some(std::ffi::OsString::from_wide(&buffer).into())
}

/// The process exists and has not exited (`GetExitCodeProcess` = `STILL_ACTIVE`). A process that exited with code 259
/// itself would read as alive – Windows' documented caveat; the app's own children never use that code.
pub fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::STILL_ACTIVE;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let Some(process) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return false;
    };
    let mut code = 0u32;
    // SAFETY: `code` is a valid out-parameter for the duration of the call.
    let ok = unsafe { GetExitCodeProcess(process.0, &raw mut code) };
    ok != 0 && i32::try_from(code).is_ok_and(|c| c == STILL_ACTIVE)
}

/// Ends `pid` at once (`TerminateProcess`, exit code 1) – Windows has no graceful stop for console programs like
/// `ssh.exe`, so Term and Kill are the same here (ADR 0064).
pub fn terminate(pid: u32) -> std::io::Result<()> {
    use windows_sys::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
    let process = Process::open(pid, PROCESS_TERMINATE).ok_or_else(std::io::Error::last_os_error)?;
    // SAFETY: the handle has PROCESS_TERMINATE access and stays open for the call.
    if unsafe { TerminateProcess(process.0, 1) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// UTF-16 with a closing NUL for a `PCWSTR` argument.
pub fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt as _;
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// Lets the process `pid` bring a window to the front once (`AllowSetForegroundWindow`) – only works while this process
/// has that right itself, i.e. was just started by the user.
pub fn allow_foreground(pid: i32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    if let Ok(pid) = u32::try_from(pid) {
        // SAFETY: only a process id is passed.
        unsafe {
            AllowSetForegroundWindow(pid);
        }
    }
}

/// A plain Yes / No system message box, "No" preselected – for questions before the app has any window.
pub fn ask_yes_no(title: &str, text: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO, MessageBoxW,
    };
    let (title, text) = (wide(title.as_ref()), wide(text.as_ref()));
    // SAFETY: both texts are NUL-terminated and live for the call; no owner window.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND,
        )
    };
    answer == IDYES
}

/// The 8.3 short form of an existing path (`GetShortPathNameW`), None when the volume keeps no short names.
pub fn short_path(path: &std::path::Path) -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let long = wide(path.as_os_str());
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: `long` is NUL-terminated; the buffer is writable for its length; the result is the written length
    // without NUL (0 = failure, larger than the buffer = too small, both refused).
    let length = unsafe { GetShortPathNameW(long.as_ptr(), buffer.as_mut_ptr(), u32::try_from(buffer.len()).ok()?) };
    let length = usize::try_from(length).ok()?;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    buffer.truncate(length);
    Some(std::ffi::OsString::from_wide(&buffer).into())
}

/// `path` is a directory reparse point (`GetFileAttributesW` – the attributes of the link itself, read from the
/// parent volume, never from a file system mounted there). `WinFsp` mounts a file system on a folder by creating the
/// folder as such a reparse point and removes it when the file system process ends (ADR 0064 addendum 2026-12-14).
pub fn is_directory_reparse_point(path: &std::path::Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
    };
    let wide_path = wide(path.as_os_str());
    // SAFETY: `wide_path` is NUL-terminated and outlives the call; the function only reads it.
    let attributes = unsafe { GetFileAttributesW(wide_path.as_ptr()) };
    attributes != INVALID_FILE_ATTRIBUTES
        && attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        && attributes & FILE_ATTRIBUTE_DIRECTORY != 0
}

/// The command line of `pid` split like the C runtime does (`NtQueryInformationProcess` with
/// `ProcessCommandLineInformation`, Windows 8.1+, then `CommandLineToArgvW`). Needs only limited query access – the
/// askpass peer check reads the asking `ssh.exe`'s argv for `LoginContext` (ADR 0064).
pub fn command_line(pid: u32) -> Option<Vec<String>> {
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
    use windows_sys::Win32::Foundation::UNICODE_STRING;
    use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;
    let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut needed = 0u32;
    // SAFETY: a null buffer of length 0 only asks for the needed size.
    unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessCommandLineInformation,
            std::ptr::null_mut(),
            0,
            &raw mut needed,
        );
    }
    if needed == 0 || needed > 1 << 20 {
        return None;
    }
    // u64 elements keep the buffer aligned for the UNICODE_STRING header
    let mut buffer = vec![0u64; usize::try_from(needed).ok()?.div_ceil(8)];
    // SAFETY: the buffer is writable for `needed` bytes; on success it starts with a UNICODE_STRING whose Buffer
    // points into the same allocation and holds Length bytes.
    let text = unsafe {
        let status = NtQueryInformationProcess(
            process.0,
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            needed,
            &raw mut needed,
        );
        if status < 0 {
            return None;
        }
        let header = &*buffer.as_ptr().cast::<UNICODE_STRING>();
        if header.Buffer.is_null() {
            return None;
        }
        std::slice::from_raw_parts(header.Buffer, usize::from(header.Length) / 2).to_vec()
    };
    if text.iter().all(|c| *c == u16::from(b' ')) {
        return Some(Vec::new());
    }
    let mut line = text;
    line.push(0);
    let mut count = 0i32;
    // SAFETY: `line` is NUL-terminated; the returned array holds `count` NUL-terminated strings and is released
    // with LocalFree after copying.
    unsafe {
        let argv = CommandLineToArgvW(line.as_ptr(), &raw mut count);
        if argv.is_null() {
            return None;
        }
        let mut arguments = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
        for i in 0..usize::try_from(count).unwrap_or(0) {
            let item = *argv.add(i);
            let mut length = 0usize;
            while *item.add(length) != 0 {
                length += 1;
            }
            arguments.push(String::from_utf16_lossy(std::slice::from_raw_parts(item, length)));
        }
        LocalFree(argv.cast());
        Some(arguments)
    }
}

/// A security descriptor from SDDL text, released on drop.
#[derive(Debug)]
pub struct Descriptor(pub windows_sys::Win32::Security::PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub fn from_sddl(sddl: &str) -> std::io::Result<Self> {
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        let text = wide(std::ffi::OsStr::new(sddl));
        let mut descriptor: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `text` is NUL-terminated; the descriptor is allocated by the call and released in Drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &raw mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || descriptor.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW, released exactly once.
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// `D:P(A;<flags>;FA;;;<user>)(A;<flags>;FA;;;SY)` – a protected DACL (nothing inherited from the folder above) with
/// full access for this user and SYSTEM only: the Windows twin of 0600 / 0700 (ADR 0064). Win32-OpenSSH accepts key
/// files with exactly these readers (spike 2026-12-13). `inherit` adds container/object inheritance for folders.
fn private_sddl(inherit: bool) -> std::io::Result<String> {
    let user = user_sid().ok_or_else(|| std::io::Error::other("the user's SID is unknown"))?;
    let flags = if inherit { "OICI" } else { "" };
    Ok(format!("D:P(A;{flags};FA;;;{user})(A;{flags};FA;;;SY)"))
}

/// Replaces the DACL of `path` with [`private_sddl`]. For folders the new inheritable entries reach the existing
/// children too (`SetNamedSecurityInfoW` propagates).
pub fn set_private_acl(path: &std::path::Path, folder: bool) -> std::io::Result<()> {
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
    };
    let descriptor = Descriptor::from_sddl(&private_sddl(folder)?)?;
    let mut present = 0;
    let mut defaulted = 0;
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: the descriptor is valid while `descriptor` lives; `dacl` points into it.
    if unsafe { GetSecurityDescriptorDacl(descriptor.0, &raw mut present, &raw mut dacl, &raw mut defaulted) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let name = wide(path.as_os_str());
    // SAFETY: `name` is NUL-terminated; the DACL stays valid for the call (owned by `descriptor`).
    let status = unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(
            i32::try_from(status).unwrap_or(i32::MAX),
        ));
    }
    Ok(())
}

/// Puts this process into a new Job Object that ends every member when its last handle closes
/// (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) – the handle is never closed, so the job ends with the app, also after a
/// crash, and every ssh / curl / database client started after this call (children inherit the job) ends with it.
/// `BREAKAWAY_OK` lets the terminal launcher start a window that outlives the app (`CREATE_BREAKAWAY_FROM_JOB`).
pub fn join_kill_on_close_job() -> std::io::Result<()> {
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    // SAFETY: CreateJobObjectW with null attributes/name has no memory preconditions.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a zeroed JOBOBJECT_EXTENDED_LIMIT_INFORMATION is valid (plain integers); only LimitFlags is set.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    let size = u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(0);
    // SAFETY: `limits` is valid for `size` bytes during the call; the job handle came from CreateJobObjectW.
    let set =
        unsafe { SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) };
    // SAFETY: both handles are valid; the job handle is deliberately kept open for the life of the process.
    if set == 0 || unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) } == 0 {
        let error = std::io::Error::last_os_error();
        // SAFETY: the handle came from CreateJobObjectW and is not used after this.
        unsafe {
            CloseHandle(job);
        }
        return Err(error);
    }
    Ok(())
}

/// Generic credentials in Credential Manager (ADR 0064: the master key of `secrets.bin`). `Err` carries the Win32
/// error code.
pub mod credentials {
    use super::wide;
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree, CredReadW,
        CredWriteW,
    };

    fn last() -> u32 {
        // SAFETY: no preconditions.
        unsafe { GetLastError() }
    }

    /// The secret of `target`; Ok(None) when no such credential exists.
    pub fn read(target: &str) -> Result<Option<Vec<u8>>, u32> {
        let name = wide(std::ffi::OsStr::new(target));
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` is NUL-terminated; on success `credential` points to a block released with CredFree after
        // the blob was copied.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &raw mut credential) == 0 {
                return match last() {
                    ERROR_NOT_FOUND => Ok(None),
                    code => Err(code),
                };
            }
            let item = &*credential;
            let blob = if item.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(item.CredentialBlob, item.CredentialBlobSize as usize).to_vec()
            };
            if !item.CredentialBlob.is_null() {
                // the copy is the caller's; the system's buffer is cleared before it is freed
                std::ptr::write_bytes(item.CredentialBlob, 0, item.CredentialBlobSize as usize);
            }
            CredFree(credential.cast());
            Ok(Some(blob))
        }
    }

    /// Creates or replaces `target` (local machine persistence – never roams to another computer).
    pub fn write(target: &str, user: &str, comment: &str, secret: &[u8]) -> Result<(), u32> {
        let mut name = wide(std::ffi::OsStr::new(target));
        let mut user = wide(std::ffi::OsStr::new(user));
        let mut comment = wide(std::ffi::OsStr::new(comment));
        let mut blob = secret.to_vec();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            Comment: comment.as_mut_ptr(),
            CredentialBlobSize: u32::try_from(blob.len()).map_err(|_| 87u32)?, // ERROR_INVALID_PARAMETER
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: user.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: every pointer in `credential` points into a buffer that lives until after the call.
        let ok = unsafe { CredWriteW(&raw const credential, 0) };
        blob.fill(0);
        if ok == 0 { Err(last()) } else { Ok(()) }
    }

    /// Removes `target`; a missing one is fine.
    pub fn delete(target: &str) -> Result<(), u32> {
        let name = wide(std::ffi::OsStr::new(target));
        // SAFETY: `name` is NUL-terminated.
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            return match last() {
                ERROR_NOT_FOUND => Ok(()),
                code => Err(code),
            };
        }
        Ok(())
    }

    /// Target names matching `filter` (`MoleCP/*`).
    pub fn list(filter: &str) -> Result<Vec<String>, u32> {
        let filter = wide(std::ffi::OsStr::new(filter));
        let mut count = 0u32;
        let mut items: *mut *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `filter` is NUL-terminated; on success `items` holds `count` credential pointers, released with
        // CredFree after the names were copied.
        unsafe {
            if CredEnumerateW(filter.as_ptr(), 0, &raw mut count, &raw mut items) == 0 {
                return match last() {
                    ERROR_NOT_FOUND => Ok(Vec::new()),
                    code => Err(code),
                };
            }
            let mut names = Vec::new();
            for i in 0..count as usize {
                let item = &**items.add(i);
                if item.TargetName.is_null() {
                    continue;
                }
                let mut length = 0usize;
                while *item.TargetName.add(length) != 0 {
                    length += 1;
                }
                names.push(String::from_utf16_lossy(std::slice::from_raw_parts(
                    item.TargetName,
                    length,
                )));
            }
            CredFree(items.cast());
            Ok(names)
        }
    }
}

/// One network adapter that is up (`net::NetworkWatcher`, ADR 0064).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    /// The adapter's GUID name – stable, unlike the friendly name the user can change.
    pub name: String,
    /// Loopback, or a virtual switch of Hyper-V / WSL, `VirtualBox` or `VMware`: comes and goes with VMs, never a
    /// network change (the `docker0` / `vboxnet` rule of Unix).
    pub virtual_switch: bool,
    pub addresses: Vec<std::net::IpAddr>,
    pub gateways: Vec<std::net::IpAddr>,
}

/// Every adapter whose state is up, with its unicast addresses and default gateways (`GetAdaptersAddresses`).
pub fn network_adapters() -> std::io::Result<Vec<Adapter>> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;

    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    // u64 elements keep the buffer aligned for IP_ADAPTER_ADDRESSES_LH; a few tries – adapters may appear between
    // the size query and the read
    for _ in 0..4 {
        let mut buffer = vec![0u64; usize::try_from(size).unwrap_or(16 * 1024).div_ceil(8)];
        let first: *mut IP_ADAPTER_ADDRESSES_LH = buffer.as_mut_ptr().cast();
        // SAFETY: the buffer holds `size` bytes, aligned; GetAdaptersAddresses writes a linked list into it whose
        // pointers stay inside the buffer, which lives until the list was copied into owned values below.
        let status =
            unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, std::ptr::null(), first, &raw mut size) };
        match status {
            ERROR_SUCCESS => {}
            ERROR_NO_DATA => return Ok(Vec::new()),
            ERROR_BUFFER_OVERFLOW => continue,
            code => {
                return Err(std::io::Error::from_raw_os_error(
                    i32::try_from(code).unwrap_or(i32::MAX),
                ));
            }
        }
        let mut adapters = Vec::new();
        let mut current = first;
        // SAFETY: walks the list GetAdaptersAddresses returned (NULL-terminated `Next` chains); strings are
        // NUL-terminated and read through `wide_text`.
        unsafe {
            while let Some(a) = current.as_ref() {
                current = a.Next;
                if a.OperStatus != IfOperStatusUp {
                    continue;
                }
                let name = if a.AdapterName.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(a.AdapterName.cast())
                        .to_string_lossy()
                        .into_owned()
                };
                let description = wide_text(a.Description).to_ascii_lowercase();
                let friendly = wide_text(a.FriendlyName).to_ascii_lowercase();
                let virtual_switch = a.IfType == IF_TYPE_SOFTWARE_LOOPBACK
                    || friendly.starts_with("vethernet")
                    || ["hyper-v virtual", "virtualbox host-only", "vmware virtual", "loopback"]
                        .iter()
                        .any(|v| description.contains(v));
                let mut addresses = Vec::new();
                let mut unicast = a.FirstUnicastAddress;
                while let Some(u) = unicast.as_ref() {
                    addresses.extend(socket_address(&u.Address));
                    unicast = u.Next;
                }
                let mut gateways = Vec::new();
                let mut gateway = a.FirstGatewayAddress;
                while let Some(g) = gateway.as_ref() {
                    gateways.extend(socket_address(&g.Address));
                    gateway = g.Next;
                }
                adapters.push(Adapter {
                    name,
                    virtual_switch,
                    addresses,
                    gateways,
                });
            }
        }
        return Ok(adapters);
    }
    Err(std::io::Error::other("the adapter list kept growing"))
}

/// A NUL-terminated wide string (NULL → empty).
///
/// # Safety
/// `text` is NULL or points to a NUL-terminated UTF-16 string.
unsafe fn wide_text(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees the NUL terminator.
    unsafe {
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

/// IPv4 / IPv6 address of a `SOCKET_ADDRESS` (None for other families or a short buffer).
///
/// # Safety
/// `address.lpSockaddr` is NULL or points to `iSockaddrLength` readable bytes.
unsafe fn socket_address(
    address: &windows_sys::Win32::Networking::WinSock::SOCKET_ADDRESS,
) -> Option<std::net::IpAddr> {
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6};
    let length = usize::try_from(address.iSockaddrLength).ok()?;
    // SAFETY: the family is read only after checking the pointer; each struct is read only when the length the
    // system reported covers it (read_unaligned: no alignment assumption).
    unsafe {
        let raw = address.lpSockaddr.as_ref()?;
        match raw.sa_family {
            AF_INET if length >= std::mem::size_of::<SOCKADDR_IN>() => {
                let v4 = std::ptr::read_unaligned(address.lpSockaddr.cast::<SOCKADDR_IN>());
                Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(
                    v4.sin_addr.S_un.S_addr,
                ))))
            }
            AF_INET6 if length >= std::mem::size_of::<SOCKADDR_IN6>() => {
                let v6 = std::ptr::read_unaligned(address.lpSockaddr.cast::<SOCKADDR_IN6>());
                Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(v6.sin6_addr.u.Byte)))
            }
            _ => None,
        }
    }
}

/// Present HID devices as (instance id, hardware + compatible ids) – `fido` picks the FIDO ones by the usage page in the ids
/// (`HID_DEVICE_UP:F1D0_U:0001`). Registry data of the device manager only: the device is never opened (Windows
/// refuses that to non-admin processes for FIDO keys anyway, and it would compete with ssh's `WebAuthn` call).
/// The usage page is in the **hardware** ids; a `YubiKey` 5 has no compatible ids at all – reading only those, the app
/// waited for a plugged-in key forever (test PC, 2026-12-23).
pub fn hid_devices() -> std::io::Result<Vec<(String, Vec<String>)>> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_ALLCLASSES, DIGCF_PRESENT, SP_DEVINFO_DATA, SPDRP_COMPATIBLEIDS, SPDRP_HARDWAREID,
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
        SetupDiGetDeviceRegistryPropertyW,
    };

    let enumerator = wide(std::ffi::OsStr::new("HID"));
    // SAFETY: the enumerator is a NUL-terminated wide string; the returned set is destroyed below on every path.
    let set = unsafe {
        SetupDiGetClassDevsW(
            std::ptr::null(),
            enumerator.as_ptr(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    };
    if set == -1 {
        return Err(std::io::Error::last_os_error());
    }
    let mut devices = Vec::new();
    for index in 0u32..4096 {
        let mut data = SP_DEVINFO_DATA {
            cbSize: u32::try_from(std::mem::size_of::<SP_DEVINFO_DATA>()).unwrap_or(0),
            ..SP_DEVINFO_DATA::default()
        };
        // SAFETY: `data` is initialized with its size; the set is valid until destroyed below.
        if unsafe { SetupDiEnumDeviceInfo(set, index, &raw mut data) } == 0 {
            break; // ERROR_NO_MORE_ITEMS (or a broken entry – the rest is not reachable either)
        }
        let mut id = [0u16; 512];
        let mut needed = 0u32;
        // SAFETY: the buffer length is passed in wide characters, as the API expects.
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(
                set,
                &raw const data,
                id.as_mut_ptr(),
                u32::try_from(id.len()).unwrap_or(0),
                &raw mut needed,
            )
        };
        if ok == 0 {
            continue;
        }
        let id_len = id.iter().position(|c| *c == 0).unwrap_or(id.len());
        let mut names: Vec<String> = Vec::new();
        for property in [SPDRP_HARDWAREID, SPDRP_COMPATIBLEIDS] {
            // u16 elements keep the REG_MULTI_SZ buffer aligned; the length is passed in bytes
            let mut ids = [0u16; 2048];
            // SAFETY: the buffer size in bytes matches the array; the property is a REG_MULTI_SZ of wide strings.
            let ok = unsafe {
                SetupDiGetDeviceRegistryPropertyW(
                    set,
                    &raw const data,
                    property,
                    std::ptr::null_mut(),
                    ids.as_mut_ptr().cast(),
                    u32::try_from(ids.len() * 2).unwrap_or(0),
                    &raw mut needed,
                )
            };
            if ok != 0 {
                names.extend(
                    ids.split(|c| *c == 0)
                        .take_while(|s| !s.is_empty())
                        .map(String::from_utf16_lossy),
                );
            }
        }
        devices.push((String::from_utf16_lossy(&id[..id_len]), names));
    }
    // SAFETY: `set` came from SetupDiGetClassDevsW and is destroyed once.
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    Ok(devices)
}

/// One string value below `HKEY_CURRENT_USER` – "Open at login" is the value `MoleCP` of
/// `Software\Microsoft\Windows\CurrentVersion\Run` (ADR 0064).
pub mod user_registry {
    use std::io;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };

    use super::wide;

    fn error(code: WIN32_ERROR) -> io::Error {
        io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX))
    }

    /// `Ok(None)` when the value does not exist.
    pub fn get(key: &str, name: &str) -> io::Result<Option<String>> {
        let (key, name) = (wide(key.as_ref()), wide(name.as_ref()));
        let mut buffer = vec![0u16; 1024];
        for _ in 0..3 {
            let mut bytes = u32::try_from(buffer.len() * 2).unwrap_or(u32::MAX);
            // SAFETY: key and name are NUL-terminated; the buffer holds `bytes` bytes; RRF_RT_REG_SZ makes the
            // system NUL-terminate the string it writes.
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    buffer.as_mut_ptr().cast(),
                    &raw mut bytes,
                )
            };
            match status {
                ERROR_SUCCESS => {
                    let length = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
                    return Ok(Some(String::from_utf16_lossy(&buffer[..length])));
                }
                ERROR_FILE_NOT_FOUND => return Ok(None),
                ERROR_MORE_DATA => buffer.resize(usize::try_from(bytes).unwrap_or(0) / 2 + 1, 0),
                code => return Err(error(code)),
            }
        }
        Err(io::Error::other("registry value keeps growing"))
    }

    pub fn set(key: &str, name: &str, value: &str) -> io::Result<()> {
        let (key, name, data) = (wide(key.as_ref()), wide(name.as_ref()), wide(value.as_ref()));
        // SAFETY: all strings are NUL-terminated; the size covers the data including its terminator.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                u32::try_from(data.len() * 2).unwrap_or(u32::MAX),
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(error(status))
        }
    }

    /// Removes the value; a missing one is fine.
    pub fn delete(key: &str, name: &str) -> io::Result<()> {
        let (key, name) = (wide(key.as_ref()), wide(name.as_ref()));
        // SAFETY: both strings are NUL-terminated.
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        match status {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            code => Err(error(code)),
        }
    }
}

/// One certificate of the user's personal store (`CurrentUser\MY`): its DER bytes, the SHA-1 thumbprint (how
/// Schannel's curl names it – ADR 0070) and whether the store holds a private key for it.
#[derive(Debug, Clone)]
pub struct StoreCertificate {
    pub der: Vec<u8>,
    pub thumbprint: String,
    pub has_key: bool,
}

/// The certificates of `CurrentUser\MY` (`CertOpenSystemStoreW("MY")`) – only reads, never opens a key (a smart card
/// asks for its PIN only when curl uses it).
pub fn personal_certificates() -> std::io::Result<Vec<StoreCertificate>> {
    use windows_sys::Win32::Security::Cryptography::{
        CERT_CONTEXT, CERT_KEY_PROV_INFO_PROP_ID, CERT_SHA1_HASH_PROP_ID, CertCloseStore, CertEnumCertificatesInStore,
        CertGetCertificateContextProperty, CertOpenSystemStoreW,
    };
    let name = wide(std::ffi::OsStr::new("MY"));
    // SAFETY: `name` is a NUL-terminated wide string that lives for the call; a zero provider is allowed.
    let store = unsafe { CertOpenSystemStoreW(0, name.as_ptr()) };
    if store.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let mut out = Vec::new();
    let mut context: *mut CERT_CONTEXT = std::ptr::null_mut();
    loop {
        // SAFETY: `store` is open; `context` is null or the previous context of this enumeration, which the call frees.
        context = unsafe { CertEnumCertificatesInStore(store, context) };
        if context.is_null() {
            break;
        }
        // SAFETY: a non-null context from the enumeration points to a valid CERT_CONTEXT until the next call.
        let (encoded, length) = unsafe { ((*context).pbCertEncoded, (*context).cbCertEncoded) };
        if encoded.is_null() {
            continue;
        }
        // SAFETY: the store keeps `length` bytes at `encoded` alive while the context is current; copied at once.
        let der = unsafe { std::slice::from_raw_parts(encoded, length as usize) }.to_vec();
        let mut hash = [0u8; 20];
        let mut hash_len = 20u32;
        // SAFETY: `hash` is writable for `hash_len` bytes; the property call writes at most that and updates it.
        let have_hash = unsafe {
            CertGetCertificateContextProperty(
                context,
                CERT_SHA1_HASH_PROP_ID,
                hash.as_mut_ptr().cast(),
                &raw mut hash_len,
            )
        } != 0;
        if !have_hash {
            continue;
        }
        let mut key_len = 0u32;
        // SAFETY: a null buffer asks only for the size; the result says whether the property exists.
        let has_key = unsafe {
            CertGetCertificateContextProperty(
                context,
                CERT_KEY_PROV_INFO_PROP_ID,
                std::ptr::null_mut(),
                &raw mut key_len,
            )
        } != 0;
        let thumbprint = hash[..hash_len.min(20) as usize]
            .iter()
            .fold(String::new(), |mut text, b| {
                let _ = std::fmt::Write::write_fmt(&mut text, format_args!("{b:02x}"));
                text
            });
        out.push(StoreCertificate {
            der,
            thumbprint,
            has_key,
        });
    }
    // SAFETY: `store` was opened above; the enumeration ended with a null context (nothing left to free).
    unsafe { CertCloseStore(store, 0) };
    Ok(out)
}
