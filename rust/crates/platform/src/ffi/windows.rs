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
