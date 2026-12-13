//! Win32 named pipe calls (ADR 0064) behind safe types – `pipe.rs` builds the listener/stream API on them.
//!
//! Every handle is opened overlapped: a read waits on an event with a timeout (the askpass server polls a touch
//! notice) and can be cancelled from another thread (`CancelIoEx` – "Cancel" in the touch notice), which blocking
//! pipe reads cannot.
#![allow(unsafe_code)]

use super::windows::{process_user_sid, wide};
use std::io;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

/// Buffer sizes of a pipe instance – the protocol lines are short; a larger request simply waits for the reader.
const BUFFER: u32 = 64 * 1024;

/// An owned handle, closed on drop. Pipe handles may be used from several threads at once (each call has its own
/// OVERLAPPED and event), so the wrapper is `Send + Sync`.
#[derive(Debug)]
pub struct Handle(HANDLE);

// SAFETY: a Win32 pipe handle is not tied to the creating thread; concurrent overlapped operations on it are allowed
// as long as each uses its own OVERLAPPED structure, which every function here does.
unsafe impl Send for Handle {}
// SAFETY: see `Send` – shared references only issue independent overlapped calls.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by CreateNamedPipeW / CreateFileW and is closed exactly once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// A manual-reset event for one overlapped call, closed on drop.
struct Event(HANDLE);

impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: no attributes, no name – no memory preconditions.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(event))
    }

    fn overlapped(&self) -> OVERLAPPED {
        // SAFETY: OVERLAPPED is plain data; zeroed with only the event set is the documented initial state.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = self.0;
        overlapped
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed exactly once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn last_error() -> u32 {
    // SAFETY: no preconditions.
    unsafe { GetLastError() }
}

fn os_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX))
}

/// The pipe is gone or was disconnected by the other side.
fn is_closed(code: u32) -> bool {
    matches!(code, ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED | ERROR_NO_DATA)
}

/// Waits for a started overlapped call; `timeout` None = until it completes. On timeout the call is cancelled and
/// waited for (its buffer must stay valid) – a call that completed meanwhile still counts.
fn finish(handle: &Handle, event: &Event, overlapped: &mut OVERLAPPED, timeout: Option<Duration>) -> io::Result<u32> {
    let millis = timeout.map_or(INFINITE, |t| {
        u32::try_from(t.as_millis()).unwrap_or(INFINITE - 1).max(1)
    });
    // SAFETY: the event belongs to `overlapped`, which outlives the wait.
    let waited = unsafe { WaitForSingleObject(event.0, millis) };
    let mut transferred = 0u32;
    if waited == WAIT_TIMEOUT {
        // SAFETY: cancels only this call (its OVERLAPPED); GetOverlappedResult with wait = TRUE then returns once the
        // system released the buffer.
        unsafe {
            CancelIoEx(handle.0, overlapped);
            if GetOverlappedResult(handle.0, overlapped, &raw mut transferred, 1) != 0 {
                return Ok(transferred);
            }
        }
        return match last_error() {
            ERROR_OPERATION_ABORTED => Err(io::Error::new(io::ErrorKind::TimedOut, "pipe read timed out")),
            code => Err(os_error(code)),
        };
    }
    if waited != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call completed (event signalled); this only reads its result.
    if unsafe { GetOverlappedResult(handle.0, overlapped, &raw mut transferred, 0) } == 0 {
        return Err(os_error(last_error()));
    }
    Ok(transferred)
}

/// `D:P(A;;GA;;;<user>)` – only this user may open the pipe (ADR 0064: the Windows twin of the 0600 socket file).
fn user_only_descriptor() -> io::Result<super::windows::Descriptor> {
    let user = super::windows::user_sid().ok_or_else(|| io::Error::other("the user's SID is unknown"))?;
    super::windows::Descriptor::from_sddl(&format!("D:P(A;;GA;;;{user})"))
}

/// One server instance of the pipe `name` (`\\.\pipe\…`): byte mode, local clients only
/// (`PIPE_REJECT_REMOTE_CLIENTS`), this user only (DACL). `first`: `FILE_FLAG_FIRST_PIPE_INSTANCE` – fails with
/// `PermissionDenied` when any process (another instance, or another user who created the name first) already
/// serves it, so the app never joins a foreign pipe.
pub fn create(name: &str, first: bool) -> io::Result<Handle> {
    let descriptor = user_only_descriptor()?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let name = wide(std::ffi::OsStr::new(name));
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: `name` is NUL-terminated, the attributes and their descriptor live for the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            &raw const attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(match last_error() {
            ERROR_ACCESS_DENIED => io::Error::new(io::ErrorKind::PermissionDenied, "the pipe is served already"),
            code => os_error(code),
        });
    }
    Ok(Handle(handle))
}

/// Waits until a client opened this server instance.
pub fn accept(handle: &Handle) -> io::Result<()> {
    let event = Event::new()?;
    let mut overlapped = event.overlapped();
    // SAFETY: `overlapped` and its event live until `finish` returned.
    if unsafe { ConnectNamedPipe(handle.0, &raw mut overlapped) } != 0 {
        return Ok(());
    }
    match last_error() {
        ERROR_PIPE_CONNECTED => Ok(()), // the client came between CreateNamedPipeW and this call
        ERROR_IO_PENDING => finish(handle, &event, &mut overlapped, None).map(|_| ()),
        code => Err(os_error(code)),
    }
}

/// Opens the pipe `name` as a client. `SECURITY_IDENTIFICATION`: the server may learn who connects but never act as
/// this user (no impersonation by a pipe someone else serves). All instances busy → waits up to 2 s per try.
pub fn open(name: &str) -> io::Result<Handle> {
    let wide_name = wide(std::ffi::OsStr::new(name));
    for _ in 0..5 {
        // SAFETY: `wide_name` is NUL-terminated; no security attributes, no template.
        let handle = unsafe {
            CreateFileW(
                wide_name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            return Ok(Handle(handle));
        }
        match last_error() {
            // SAFETY: `wide_name` is NUL-terminated.
            ERROR_PIPE_BUSY => unsafe {
                WaitNamedPipeW(wide_name.as_ptr(), 2000);
            },
            code => return Err(os_error(code)),
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "the pipe stayed busy"))
}

/// Reads up to `buffer.len()` bytes; Ok(0) = the other side closed. `timeout` elapsed → `TimedOut`.
pub fn read(handle: &Handle, buffer: &mut [u8], timeout: Option<Duration>) -> io::Result<usize> {
    if buffer.is_empty() {
        return Ok(0);
    }
    let length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    let event = Event::new()?;
    let mut overlapped = event.overlapped();
    let mut read = 0u32;
    // SAFETY: `buffer` and `overlapped` stay valid until the call finished (`finish` waits, also after a cancel).
    let done = unsafe {
        ReadFile(
            handle.0,
            buffer.as_mut_ptr(),
            length,
            &raw mut read,
            &raw mut overlapped,
        )
    };
    let result = if done != 0 {
        Ok(read)
    } else {
        match last_error() {
            ERROR_IO_PENDING => finish(handle, &event, &mut overlapped, timeout),
            code => Err(os_error(code)),
        }
    };
    match result {
        Ok(n) => Ok(usize::try_from(n).unwrap_or(0)),
        Err(e)
            if e.raw_os_error()
                .and_then(|c| u32::try_from(c).ok())
                .is_some_and(is_closed) =>
        {
            Ok(0)
        }
        // a read cancelled by `cancel` (shutdown from another thread) reads as the end of the stream
        Err(e) if e.raw_os_error() == i32::try_from(ERROR_OPERATION_ABORTED).ok() => Ok(0),
        Err(e) => Err(e),
    }
}

/// Writes up to `data.len()` bytes; a closed pipe is `BrokenPipe`.
pub fn write(handle: &Handle, data: &[u8]) -> io::Result<usize> {
    let length = u32::try_from(data.len()).unwrap_or(u32::MAX);
    let event = Event::new()?;
    let mut overlapped = event.overlapped();
    let mut written = 0u32;
    // SAFETY: `data` and `overlapped` stay valid until the call finished.
    let done = unsafe { WriteFile(handle.0, data.as_ptr(), length, &raw mut written, &raw mut overlapped) };
    let result = if done != 0 {
        Ok(written)
    } else {
        match last_error() {
            ERROR_IO_PENDING => finish(handle, &event, &mut overlapped, None),
            code => Err(os_error(code)),
        }
    };
    match result {
        Ok(n) => Ok(usize::try_from(n).unwrap_or(0)),
        Err(e)
            if e.raw_os_error()
                .and_then(|c| u32::try_from(c).ok())
                .is_some_and(is_closed) =>
        {
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the other side closed the pipe",
            ))
        }
        Err(e) => Err(e),
    }
}

/// Cancels every pending call on the handle (any thread) – a waiting read returns Ok(0).
pub fn cancel(handle: &Handle) {
    // SAFETY: a null OVERLAPPED cancels all calls of this process on the handle; no memory is touched.
    unsafe {
        CancelIoEx(handle.0, std::ptr::null());
    }
}

/// Server side: drops the client (its reads end, its writes fail).
pub fn disconnect(handle: &Handle) {
    // SAFETY: only the handle is passed.
    unsafe {
        DisconnectNamedPipe(handle.0);
    }
}

/// Process id of the client of a server instance.
pub fn client_pid(handle: &Handle) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out-parameter.
    (unsafe { GetNamedPipeClientProcessId(handle.0, &raw mut pid) } != 0 && pid != 0).then_some(pid)
}

/// Process id of the server of a client handle.
pub fn server_pid(handle: &Handle) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out-parameter.
    (unsafe { GetNamedPipeServerProcessId(handle.0, &raw mut pid) } != 0 && pid != 0).then_some(pid)
}

/// The user SID of the process `pid` (None if it cannot be read – another user's process usually).
pub fn pid_user(pid: u32) -> Option<String> {
    process_user_sid(pid)
}
