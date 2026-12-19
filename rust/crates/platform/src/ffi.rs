//! The only place with `unsafe`: thin wrappers around libc (Unix) and Win32 (Windows, ADR 0064) calls that return
//! safe types.
#![allow(unsafe_code)]

/// Askpass peer check, process lookups, LocalAuthentication (auth port) – `ffi/auth.rs`.
#[cfg(unix)]
pub mod auth;

/// Keychain export of a client certificate (ADR 0070) – `ffi/keychain.rs`.
#[cfg(target_os = "macos")]
pub mod keychain;

/// Win32 calls (ADR 0064) – `ffi/windows.rs`.
#[cfg(windows)]
pub mod windows;

/// Win32 named pipes (ADR 0064) – `ffi/pipe.rs`.
#[cfg(windows)]
pub mod pipe;

/// Local broken-down time of `secs` (Unix time) as (year, month 1-12, day, hour, minute, second).
#[cfg(unix)]
pub fn local_time(secs: i64) -> Option<(i32, u32, u32, u32, u32, u32)> {
    #[allow(clippy::useless_conversion)] // time_t is i64 on 64-bit macOS/Linux, i32 on some targets
    let t: libc::time_t = secs.try_into().ok()?;
    // SAFETY: `tm` is a plain C struct that localtime_r fully initializes on success; both pointers are valid for
    // the duration of the call and not aliased.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&raw const t, &raw mut tm).is_null() {
            return None;
        }
        Some((
            tm.tm_year + 1900,
            u32::try_from(tm.tm_mon + 1).ok()?,
            u32::try_from(tm.tm_mday).ok()?,
            u32::try_from(tm.tm_hour).ok()?,
            u32::try_from(tm.tm_min).ok()?,
            u32::try_from(tm.tm_sec).ok()?,
        ))
    }
}

/// Local broken-down time of `secs` (Unix time) as (year, month 1-12, day, hour, minute, second) – the current time
/// zone rules of Windows (`SystemTimeToTzSpecificLocalTime` with the active zone).
#[cfg(windows)]
pub fn local_time(secs: i64) -> Option<(i32, u32, u32, u32, u32, u32)> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // FILETIME counts 100 ns since 1601-01-01; 11 644 473 600 s lie between 1601 and 1970.
    let ticks = u64::try_from(secs.checked_add(11_644_473_600)?)
        .ok()?
        .checked_mul(10_000_000)?;
    let file_time = FILETIME {
        dwLowDateTime: u32::try_from(ticks & 0xFFFF_FFFF).ok()?,
        dwHighDateTime: u32::try_from(ticks >> 32).ok()?,
    };
    // SAFETY: both SYSTEMTIME values are plain structs written completely on success; all pointers are valid for the
    // calls, the time zone pointer may be null (= the active zone).
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&raw const file_time, &raw mut utc) == 0 {
            return None;
        }
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &raw const utc, &raw mut local) == 0 {
            return None;
        }
        Some((
            i32::from(local.wYear),
            u32::from(local.wMonth),
            u32::from(local.wDay),
            u32::from(local.wHour),
            u32::from(local.wMinute),
            u32::from(local.wSecond),
        ))
    }
}

/// An anonymous file in memory (`memfd_create`, close-on-exec, ADR 0052) – Linux only.
#[cfg(target_os = "linux")]
pub fn memfd(name: &str) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd as _;
    let name = std::ffi::CString::new(name).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: `name` is a valid NUL-terminated string for the duration of the call; a non-negative result is a new
    // descriptor this process owns exclusively, handed to `OwnedFd` once.
    let fd = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: see above – `fd` is open and owned by nobody else.
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

/// Real user id of this process.
#[cfg(unix)]
pub fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}
