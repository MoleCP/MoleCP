//! The only place with `unsafe`: thin wrappers around libc calls that return safe types.
#![allow(unsafe_code)]

/// Askpass peer check, process lookups, LocalAuthentication (auth port) – `ffi/auth.rs`.
pub mod auth;

/// Local broken-down time of `secs` (Unix time) as (year, month 1-12, day, hour, minute, second).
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

/// Real user id of this process.
pub fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}
