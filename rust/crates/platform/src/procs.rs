//! Process helpers: parent pid, executable path, argv, process list, descendants, signals.
//!
//! Covers the askpass process tree, the asking ssh's argv (`KERN_PROCARGS2`, login context), the descendant search
//! of a forced unmount and what ending orphaned tunnels needs (pid, ppid, exact argv).
//! The askpass peer check (`peer.rs`, ADR 0022) builds on [`parent_pid`], [`executable_path`] and [`arguments`].
//!
//! - macOS: `proc_pidinfo(PROC_PIDT_SHORTBSDINFO)` (parent, zombie state), `proc_pidpath`, `proc_name`,
//!   `sysctl(KERN_PROCARGS2)` (argv), `proc_listallpids` (list). `ps -axww -o pid=,ppid=,args=` is not used:
//!   it splits argv at spaces – the sysctl gives the exact argv.
//! - Linux: `/proc/<pid>/stat` (parent, state), `/proc/<pid>/exe`, `/proc/<pid>/cmdline`, `/proc/<pid>/comm`.
//!
//! Processes of other users usually give no argv/exe (permission) – they show up with an empty argv.

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A process id (`pid_t`).
pub type Pid = i32;

/// One row of the process table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: Pid,
    pub ppid: Pid,
    /// Exact argv (empty when not readable, e.g. a process of another user).
    pub argv: Vec<String>,
}

impl ProcessEntry {
    /// File name of `argv[0]` (`/opt/homebrew/bin/ssh` → `ssh`). Windows (ADR 0064): `\` separates too and a
    /// trailing `.exe` is dropped (`C:\Program Files\OpenSSH\ssh.exe` → `ssh`), so callers compare one name on
    /// every OS.
    pub fn program_name(&self) -> Option<&str> {
        self.argv.first().map(|a| {
            #[cfg(windows)]
            {
                let name = a.rsplit(['/', '\\']).next().unwrap_or(a);
                let cut = name.len().saturating_sub(4);
                match name.get(cut..) {
                    Some(ext) if ext.eq_ignore_ascii_case(".exe") => name.get(..cut).unwrap_or(name),
                    _ => name,
                }
            }
            #[cfg(not(windows))]
            a.rsplit('/').next().unwrap_or(a)
        })
    }
}

/// Signals the app sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Term,
    Kill,
}

#[derive(Debug)]
pub enum ProcError {
    /// pid ≤ 1 or the app's own pid: `kill(0, …)` / `kill(-1, …)` would hit a process group or every process.
    RefusedPid(Pid),
    Io(std::io::Error),
    Unsupported,
}

impl fmt::Display for ProcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RefusedPid(pid) => write!(f, "refusing to signal pid {pid}"),
            Self::Io(e) => write!(f, "process operation failed: {e}"),
            Self::Unsupported => f.write_str("process operations are not supported on this OS yet"),
        }
    }
}

impl std::error::Error for ProcError {}

/// Windows (ADR 0064): every child the app starts from now on ends with the app, also after a crash (a Job Object
/// with `KILL_ON_JOB_CLOSE` that the app joins – children inherit it). There are no `ControlMaster`s or sshfs that
/// should outlive the app on Windows, and `end_orphaned_tunnels` has nothing left to find. Elsewhere a no-op: tunnels
/// end on a normal quit, orphans are ended at the next launch.
pub fn end_children_with_app() -> std::io::Result<()> {
    #[cfg(windows)]
    {
        crate::ffi::windows::join_kill_on_close_job()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// The app's own pid.
pub fn current_pid() -> Pid {
    Pid::try_from(std::process::id()).unwrap_or(Pid::MAX)
}

/// Parent pid of `pid`, `None` when the process does not exist (or is not visible).
pub fn parent_pid(pid: Pid) -> Option<Pid> {
    imp::parent_pid(pid)
}

/// Absolute path of the executable of `pid` (macOS `proc_pidpath`, Linux `/proc/<pid>/exe`).
/// On Linux a binary replaced while running reads as `<path> (deleted)` – returned verbatim, the caller decides.
pub fn executable_path(pid: Pid) -> Option<PathBuf> {
    imp::executable_path(pid)
}

/// Exact argv of `pid` (macOS `KERN_PROCARGS2`, Linux `/proc/<pid>/cmdline`). Used by `LoginContext` to tell
/// the `ProxyJump` child (`-W host:port jump`) from the server login.
pub fn arguments(pid: Pid) -> Option<Vec<String>> {
    imp::arguments(pid)
}

/// Short process name (macOS `proc_name`, Linux `/proc/<pid>/comm`; both truncated by the kernel).
pub fn process_name(pid: Pid) -> Option<String> {
    imp::process_name(pid)
}

/// All visible processes with pid, parent and argv.
pub fn list_processes() -> Result<Vec<ProcessEntry>, ProcError> {
    imp::list_processes()
}

/// `roots` plus all their descendants in `table` (the processes a forced unmount ends: sshfs, its ssh, askpass helpers).
pub fn with_descendants(table: &[ProcessEntry], roots: &[Pid]) -> BTreeSet<Pid> {
    let mut targets: BTreeSet<Pid> = roots.iter().copied().collect();
    loop {
        let children: Vec<Pid> = table
            .iter()
            .filter(|e| targets.contains(&e.ppid) && !targets.contains(&e.pid))
            .map(|e| e.pid)
            .collect();
        if children.is_empty() {
            return targets;
        }
        targets.extend(children);
    }
}

/// Replaces this process with `program` (`exec`), keeping stdin/stdout/stderr – the app binary hands `--mcp` to its
/// `molecp-cli` this way (MCP clients register the AppImage itself, whose mount path changes with every start).
/// Returns only on failure. The child gets no AppImage library paths (`command::command`).
pub fn exec(program: &std::path::Path, args: &[std::ffi::OsString]) -> std::io::Error {
    let mut command = crate::command::command(program);
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.exec()
    }
    #[cfg(not(unix))]
    {
        let _ = command;
        std::io::Error::new(std::io::ErrorKind::Unsupported, "exec is not available on this OS")
    }
}

/// Process is alive: exists (also when owned by another user) and is not a zombie.
pub fn alive(pid: Pid) -> bool {
    pid > 0 && imp::alive(pid)
}

/// Sends `signal` to one process. Refuses pid ≤ 1 and the app itself.
pub fn send_signal(pid: Pid, signal: Signal) -> Result<(), ProcError> {
    if pid <= 1 || pid == current_pid() {
        return Err(ProcError::RefusedPid(pid));
    }
    imp::send_signal(pid, signal)
}

/// SIGTERM to all `pids`, wait up to `grace` (polling), then SIGKILL the ones still alive (as the forced unmount and
/// ending orphaned tunnels do with 2 s). Returns the pids that needed SIGKILL. Refused pids (≤ 1, own) are skipped.
/// Blocking – call off the UI thread. Children of this process must still be reaped by their `Child` owner
/// (an unreaped child counts as gone here: zombies are not alive).
pub fn terminate(pids: &BTreeSet<Pid>, grace: Duration) -> Vec<Pid> {
    let targets: Vec<Pid> = pids
        .iter()
        .copied()
        .filter(|&p| send_signal(p, Signal::Term).is_ok())
        .collect();
    let end = Instant::now() + grace;
    while Instant::now() < end && targets.iter().any(|&p| alive(p)) {
        std::thread::sleep(Duration::from_millis(50));
    }
    targets
        .into_iter()
        .filter(|&p| alive(p) && send_signal(p, Signal::Kill).is_ok())
        .collect()
}

/// Parses the `KERN_PROCARGS2` buffer: `argc` (i32), executable path, NUL padding, argv strings, environment.
/// Only argv is returned – the environment can hold secrets and is never read.
pub fn parse_procargs2(buffer: &[u8]) -> Option<Vec<String>> {
    let argc_bytes: [u8; 4] = buffer.get(..4)?.try_into().ok()?;
    let argc = usize::try_from(i32::from_ne_bytes(argc_bytes)).ok()?;
    let mut index = 4;
    while index < buffer.len() && buffer[index] != 0 {
        index += 1; // executable path
    }
    while index < buffer.len() && buffer[index] == 0 {
        index += 1; // padding
    }
    let mut args = Vec::with_capacity(argc.min(256));
    while args.len() < argc && index < buffer.len() {
        let start = index;
        while index < buffer.len() && buffer[index] != 0 {
            index += 1;
        }
        args.push(String::from_utf8_lossy(&buffer[start..index]).into_owned());
        index += 1;
    }
    Some(args)
}

/// Parses `/proc/<pid>/cmdline` (NUL separated, trailing NUL).
pub fn parse_cmdline(data: &[u8]) -> Vec<String> {
    let data = data.strip_suffix(&[0]).unwrap_or(data);
    if data.is_empty() {
        return Vec::new();
    }
    data.split(|&b| b == 0)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// Fields of `/proc/<pid>/stat` the app needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcStat {
    pub comm: String,
    pub state: char,
    pub ppid: Pid,
}

/// Parses `/proc/<pid>/stat`: `pid (comm) state ppid …`. `comm` may contain spaces and parentheses, so the
/// last `)` ends it.
pub fn parse_proc_stat(text: &str) -> Option<ProcStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_owned();
    let mut rest = text.get(close + 1..)?.split_whitespace();
    let state = rest.next()?.chars().next()?;
    let ppid = rest.next()?.parse().ok()?;
    Some(ProcStat { comm, state, ppid })
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Pid, ProcError, ProcessEntry, Signal, parse_procargs2};
    use std::path::PathBuf;

    pub fn parent_pid(pid: Pid) -> Option<Pid> {
        sys::bsd_info(pid).map(|i| i.ppid)
    }

    pub fn executable_path(pid: Pid) -> Option<PathBuf> {
        sys::pid_path(pid)
    }

    pub fn arguments(pid: Pid) -> Option<Vec<String>> {
        parse_procargs2(&sys::procargs2(pid)?)
    }

    pub fn process_name(pid: Pid) -> Option<String> {
        sys::pid_name(pid)
    }

    pub fn list_processes() -> Result<Vec<ProcessEntry>, ProcError> {
        let pids = sys::all_pids().map_err(ProcError::Io)?;
        Ok(pids
            .into_iter()
            .filter(|&pid| pid > 0)
            .filter_map(|pid| {
                let ppid = parent_pid(pid)?;
                Some(ProcessEntry {
                    pid,
                    ppid,
                    argv: arguments(pid).unwrap_or_default(),
                })
            })
            .collect())
    }

    pub fn alive(pid: Pid) -> bool {
        // proc_pidinfo fails for zombies (seen while testing): existing but without info = zombie or just ended
        sys::pid_exists(pid) && sys::bsd_info(pid).is_some_and(|i| !i.zombie)
    }

    pub fn send_signal(pid: Pid, signal: Signal) -> Result<(), ProcError> {
        let number = match signal {
            Signal::Term => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        };
        sys::kill(pid, number).map_err(ProcError::Io)
    }

    mod sys {
        #![allow(unsafe_code)]
        use super::Pid;
        use std::ffi::{CStr, c_int, c_void};
        use std::path::PathBuf;

        pub struct BsdInfo {
            pub ppid: Pid,
            pub zombie: bool,
        }

        /// `SZOMB` from `<sys/proc.h>`.
        const SZOMB: u32 = 5;

        fn c_size<T>() -> c_int {
            c_int::try_from(std::mem::size_of::<T>()).unwrap_or(c_int::MAX)
        }

        /// `PROC_PIDT_SHORTBSDINFO`: unlike `PROC_PIDTBSDINFO` it also works for processes of other users (root
        /// daemons), tested on macOS 26.
        pub fn bsd_info(pid: Pid) -> Option<BsdInfo> {
            // SAFETY: proc_bsdshortinfo is plain data (zeroed is valid); proc_pidinfo writes at most `size` bytes
            // into it and returns the number written.
            unsafe {
                let mut info: libc::proc_bsdshortinfo = std::mem::zeroed();
                let size = c_size::<libc::proc_bsdshortinfo>();
                let written = libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDT_SHORTBSDINFO,
                    0,
                    (&raw mut info).cast::<c_void>(),
                    size,
                );
                if written != size {
                    return None;
                }
                Some(BsdInfo {
                    ppid: Pid::try_from(info.pbsi_ppid).ok()?,
                    zombie: info.pbsi_status == SZOMB,
                })
            }
        }

        pub fn pid_path(pid: Pid) -> Option<PathBuf> {
            let mut buffer = vec![0u8; 4 * 1024];
            let len = u32::try_from(buffer.len()).ok()?;
            // SAFETY: the buffer is valid for `len` bytes; proc_pidpath writes a NUL terminated path into it.
            let n = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast::<c_void>(), len) };
            if n <= 0 {
                return None;
            }
            let text = CStr::from_bytes_until_nul(&buffer).ok()?;
            Some(PathBuf::from(text.to_string_lossy().into_owned()))
        }

        pub fn pid_name(pid: Pid) -> Option<String> {
            let mut buffer = [0u8; 256];
            let len = u32::try_from(buffer.len()).ok()?;
            // SAFETY: the buffer is valid for `len` bytes; proc_name writes a NUL terminated name.
            let n = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast::<c_void>(), len) };
            if n <= 0 {
                return None;
            }
            Some(CStr::from_bytes_until_nul(&buffer).ok()?.to_string_lossy().into_owned())
        }

        pub fn all_pids() -> std::io::Result<Vec<Pid>> {
            // SAFETY: a null buffer asks for the number of pids.
            let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
            if count <= 0 {
                return Err(std::io::Error::last_os_error());
            }
            let mut pids: Vec<c_int> = vec![0; usize::try_from(count).unwrap_or(0) + 64];
            let bytes = c_int::try_from(pids.len() * std::mem::size_of::<c_int>()).unwrap_or(c_int::MAX);
            // SAFETY: the buffer is valid for `bytes` bytes; the call returns the number of pids written.
            let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
            if n < 0 {
                return Err(std::io::Error::last_os_error());
            }
            pids.truncate(usize::try_from(n).unwrap_or(0).min(pids.len()));
            Ok(pids)
        }

        /// Raw `KERN_PROCARGS2` buffer (parsed by `parse_procargs2`).
        pub fn procargs2(pid: Pid) -> Option<Vec<u8>> {
            let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
            let mut size: libc::size_t = 0;
            // SAFETY: size query with a null buffer; mib is valid for 3 entries.
            let ok = unsafe {
                libc::sysctl(
                    mib.as_mut_ptr(),
                    3,
                    std::ptr::null_mut(),
                    &raw mut size,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ok != 0 || size <= 4 {
                return None;
            }
            let mut buffer = vec![0u8; size];
            // SAFETY: buffer is valid for `size` bytes; sysctl updates `size` to the bytes written.
            let ok = unsafe {
                libc::sysctl(
                    mib.as_mut_ptr(),
                    3,
                    buffer.as_mut_ptr().cast::<c_void>(),
                    &raw mut size,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ok != 0 || size <= 4 {
                return None;
            }
            buffer.truncate(size);
            Some(buffer)
        }

        pub fn pid_exists(pid: Pid) -> bool {
            // SAFETY: signal 0 only checks existence/permission; callers pass pid > 0.
            let r = unsafe { libc::kill(pid, 0) };
            r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
        }

        pub fn kill(pid: Pid, signal: c_int) -> std::io::Result<()> {
            // SAFETY: plain syscall; the caller refused pid ≤ 1 and the own pid.
            if unsafe { libc::kill(pid, signal) } == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Pid, ProcError, ProcessEntry, Signal, parse_cmdline, parse_proc_stat};
    use std::path::PathBuf;

    fn stat(pid: Pid) -> Option<super::ProcStat> {
        parse_proc_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
    }

    pub fn parent_pid(pid: Pid) -> Option<Pid> {
        stat(pid).map(|s| s.ppid)
    }

    pub fn executable_path(pid: Pid) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok()
    }

    pub fn arguments(pid: Pid) -> Option<Vec<String>> {
        std::fs::read(format!("/proc/{pid}/cmdline"))
            .ok()
            .map(|d| parse_cmdline(&d))
    }

    pub fn process_name(pid: Pid) -> Option<String> {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|s| s.trim_end_matches('\n').to_owned())
    }

    pub fn list_processes() -> Result<Vec<ProcessEntry>, ProcError> {
        let entries = std::fs::read_dir("/proc").map_err(ProcError::Io)?;
        Ok(entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str()?.parse::<Pid>().ok())
            .filter_map(|pid| {
                let ppid = parent_pid(pid)?;
                Some(ProcessEntry {
                    pid,
                    ppid,
                    argv: arguments(pid).unwrap_or_default(),
                })
            })
            .collect())
    }

    pub fn alive(pid: Pid) -> bool {
        match stat(pid) {
            Some(s) => s.state != 'Z' && s.state != 'X',
            None => sys::pid_exists(pid), // /proc hidden (hidepid) – fall back to kill(0)
        }
    }

    pub fn send_signal(pid: Pid, signal: Signal) -> Result<(), ProcError> {
        let number = match signal {
            Signal::Term => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        };
        sys::kill(pid, number).map_err(ProcError::Io)
    }

    mod sys {
        #![allow(unsafe_code)]
        use super::Pid;

        pub fn pid_exists(pid: Pid) -> bool {
            // SAFETY: signal 0 only checks existence/permission; callers pass pid > 0.
            let r = unsafe { libc::kill(pid, 0) };
            r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
        }

        pub fn kill(pid: Pid, signal: libc::c_int) -> std::io::Result<()> {
            // SAFETY: plain syscall; the caller refused pid ≤ 1 and the own pid.
            if unsafe { libc::kill(pid, signal) } == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        }
    }
}

/// Windows (ADR 0064): Toolhelp snapshot (parent, name), `QueryFullProcessImageNameW`, `GetExitCodeProcess`,
/// `TerminateProcess`, argv from `NtQueryInformationProcess(ProcessCommandLineInformation)` split like the C runtime
/// (`CommandLineToArgvW`) – processes of another user or protected ones have none (`None` / empty).
#[cfg(windows)]
mod imp {
    use super::{Pid, ProcError, ProcessEntry, Signal};
    use crate::ffi::windows as ffi;
    use std::path::PathBuf;

    fn unsigned(pid: Pid) -> Option<u32> {
        u32::try_from(pid).ok()
    }

    pub fn parent_pid(pid: Pid) -> Option<Pid> {
        let pid = unsigned(pid)?;
        let (_, parent, _) = ffi::processes()?.into_iter().find(|(p, _, _)| *p == pid)?;
        Pid::try_from(parent).ok()
    }
    pub fn executable_path(pid: Pid) -> Option<PathBuf> {
        ffi::image_path(unsigned(pid)?)
    }
    pub fn arguments(pid: Pid) -> Option<Vec<String>> {
        ffi::command_line(unsigned(pid)?)
    }
    pub fn process_name(pid: Pid) -> Option<String> {
        let pid = unsigned(pid)?;
        ffi::processes()?
            .into_iter()
            .find(|(p, _, _)| *p == pid)
            .map(|(_, _, name)| name)
    }
    pub fn list_processes() -> Result<Vec<ProcessEntry>, ProcError> {
        let rows = ffi::processes().ok_or_else(|| ProcError::Io(std::io::Error::last_os_error()))?;
        Ok(rows
            .into_iter()
            .filter_map(|(pid, ppid, _)| {
                Some(ProcessEntry {
                    pid: Pid::try_from(pid).ok()?,
                    ppid: Pid::try_from(ppid).ok()?,
                    argv: ffi::command_line(pid).unwrap_or_default(),
                })
            })
            .collect())
    }
    pub fn alive(pid: Pid) -> bool {
        unsigned(pid).is_some_and(ffi::alive)
    }
    pub fn send_signal(pid: Pid, _signal: Signal) -> Result<(), ProcError> {
        let pid = unsigned(pid).ok_or(ProcError::RefusedPid(pid))?;
        ffi::terminate(pid).map_err(ProcError::Io)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod imp {
    use super::{Pid, ProcError, ProcessEntry, Signal};
    use std::path::PathBuf;

    pub fn parent_pid(_pid: Pid) -> Option<Pid> {
        None
    }
    pub fn executable_path(_pid: Pid) -> Option<PathBuf> {
        None
    }
    pub fn arguments(_pid: Pid) -> Option<Vec<String>> {
        None
    }
    pub fn process_name(_pid: Pid) -> Option<String> {
        None
    }
    pub fn list_processes() -> Result<Vec<ProcessEntry>, ProcError> {
        Err(ProcError::Unsupported)
    }
    pub fn alive(_pid: Pid) -> bool {
        false
    }
    pub fn send_signal(_pid: Pid, _signal: Signal) -> Result<(), ProcError> {
        Err(ProcError::Unsupported)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn entry(pid: Pid, ppid: Pid) -> ProcessEntry {
        ProcessEntry {
            pid,
            ppid,
            argv: vec![],
        }
    }

    /// Windows (ADR 0064): a child is alive, has this process as parent and its image path, and is gone after
    /// `send_signal` (`TerminateProcess`).
    #[cfg(windows)]
    #[test]
    fn windows_child_lookups_and_terminate() {
        let mut child = std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = Pid::try_from(child.id()).unwrap();
        assert!(alive(pid));
        assert_eq!(parent_pid(pid), Some(current_pid()));
        let exe = executable_path(pid).unwrap();
        assert!(
            exe.to_string_lossy().to_lowercase().ends_with("ping.exe"),
            "{}",
            exe.display()
        );
        assert_eq!(process_name(pid).map(|n| n.to_lowercase()).as_deref(), Some("ping.exe"));
        let argv = arguments(pid).unwrap();
        assert_eq!(argv[1..], ["-n", "30", "127.0.0.1"], "{argv:?}");
        assert!(list_processes().unwrap().iter().any(|e| e.pid == pid
            && e.ppid == current_pid()
            && e.argv.last().map(String::as_str) == Some("127.0.0.1")));
        send_signal(pid, Signal::Term).unwrap();
        let _ = child.wait();
        assert!(!alive(pid));
    }

    #[test]
    fn descendants_include_roots_and_all_levels() {
        let table = vec![entry(10, 1), entry(11, 10), entry(12, 11), entry(13, 1), entry(14, 12)];
        assert_eq!(with_descendants(&table, &[10]), BTreeSet::from([10, 11, 12, 14]));
        assert_eq!(with_descendants(&table, &[99]), BTreeSet::from([99]));
    }

    #[test]
    fn procargs2_parsing() {
        let mut buf = 3i32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/opt/homebrew/bin/ssh\0\0\0\0ssh\0-W\0host:22\0SECRET=env\0");
        assert_eq!(parse_procargs2(&buf).unwrap(), vec!["ssh", "-W", "host:22"]);
        assert!(parse_procargs2(&[1, 0]).is_none());
        // argc larger than the strings present: stops at the end
        let mut short = 5i32.to_ne_bytes().to_vec();
        short.extend_from_slice(b"/bin/x\0x\0");
        assert_eq!(parse_procargs2(&short).unwrap(), vec!["x"]);
    }

    #[test]
    fn cmdline_parsing() {
        assert_eq!(parse_cmdline(b"ssh\0-v\0a b\0"), vec!["ssh", "-v", "a b"]);
        assert!(parse_cmdline(b"").is_empty());
    }

    #[test]
    fn stat_parsing_with_odd_comm() {
        let s = parse_proc_stat("4242 (ssh (x) y) S 17 4242 4242 0 -1 4194560").unwrap();
        assert_eq!(
            s,
            ProcStat {
                comm: "ssh (x) y".into(),
                state: 'S',
                ppid: 17
            }
        );
        assert!(parse_proc_stat("garbage").is_none());
    }

    #[test]
    fn refuses_dangerous_pids() {
        assert!(matches!(send_signal(0, Signal::Term), Err(ProcError::RefusedPid(0))));
        assert!(matches!(send_signal(-1, Signal::Kill), Err(ProcError::RefusedPid(-1))));
        assert!(matches!(send_signal(1, Signal::Term), Err(ProcError::RefusedPid(1))));
        assert!(matches!(
            send_signal(current_pid(), Signal::Term),
            Err(ProcError::RefusedPid(_))
        ));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn own_process_is_visible() {
        let me = current_pid();
        assert!(alive(me));
        assert!(parent_pid(me).is_some());
        assert!(executable_path(me).is_some());
        let argv = arguments(me).unwrap();
        assert!(!argv.is_empty());
        assert!(list_processes().unwrap().iter().any(|e| e.pid == me));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn terminates_own_child() {
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let pid = Pid::try_from(child.id()).unwrap();
        let table = list_processes().unwrap();
        assert!(with_descendants(&table, &[current_pid()]).contains(&pid));
        assert_eq!(parent_pid(pid), Some(current_pid()));
        let killed = terminate(&BTreeSet::from([pid]), Duration::from_secs(2));
        child.wait().unwrap();
        assert!(killed.is_empty(), "sleep ends on SIGTERM");
        assert!(!alive(pid));
    }
}
