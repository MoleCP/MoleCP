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
    // SAFETY: the token handle is opened here and closed before returning; the buffer is sized by the first
    // GetTokenInformation call and holds a TOKEN_USER whose SID points into the same buffer; the string from
    // ConvertSidToStringSidW is NUL-terminated and released with LocalFree after copying.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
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
