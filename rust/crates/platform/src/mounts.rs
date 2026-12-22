//! Mount table and unmount helpers.
//!
//! **Never touch a mount point** – no `stat`, `canonicalize`, `exists()`, `read_dir` on it: on a mount with a dead
//! connection every file system call blocks (FUSE-T = NFS, hard). That froze the app after LAN ↔ WLAN (3.2: a hidden
//! `lstat` on the mount point) and deadlocked sshfs' reconnect. Mount state comes from the mount table only:
//! - macOS: `getfsstat(MNT_NOWAIT)` (what `getmntinfo(MNT_NOWAIT)` uses inside, but without its shared static buffer,
//!   so it is safe from any thread),
//! - Linux: `/proc/self/mountinfo` (a kernel text file, never blocks on a dead FUSE mount).
//!
//! - Windows (SSHFS-Win on `WinFsp`, ADR 0064 addendum 2026-12-14): no mount table – `WinFsp` mounts on a folder by
//!   creating it as a directory reparse point and removes it when sshfs ends; its attributes are read from the parent
//!   volume (`GetFileAttributesW` returns the link's own attributes), never from the mounted file system. Unmount =
//!   end sshfs (there is no unmount tool).
//!
//! Only the **parent** folder of a mount path is resolved (`realpath` keeps `/private` on macOS – the mount table
//! lists `/private/tmp/…`). Unmount tools run as child processes with a timeout (a tool stuck on a dead mount may
//! never end); the caller decides when to escalate (normal unmount → on timeout end sshfs + force).

use std::fmt;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// One mounted file system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    /// Where it is mounted (as the kernel lists it).
    pub mount_point: String,
    /// File system type (`macfuse`, `nfs` for FUSE-T, `fuse.sshfs` on Linux, …).
    pub fs_type: String,
    /// Mounted from (`user@host:/path` for sshfs).
    pub source: String,
}

#[derive(Debug)]
pub enum MountError {
    Io(std::io::Error),
    Unsupported,
}

impl fmt::Display for MountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "could not read the mount table: {e}"),
            Self::Unsupported => f.write_str("mount table not supported on this OS yet"),
        }
    }
}

impl std::error::Error for MountError {}

/// All mounted file systems.
pub fn mounts() -> Result<Vec<MountEntry>, MountError> {
    imp::mounts()
}

/// The path as the mount table would list it: parent folder resolved with `realpath`, last component appended as
/// text. The path itself is never touched (see module docs).
pub fn mount_table_path(path: &Path) -> PathBuf {
    let Some(name) = path.file_name() else {
        return path.to_owned();
    };
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // canonicalize = realpath(3): keeps /private on macOS; only the parent is resolved
    std::fs::canonicalize(parent)
        .unwrap_or_else(|_| parent.to_owned())
        .join(name)
}

/// Something is mounted at `path` (mount table only). An unreadable mount table counts as "not mounted";
/// callers that must be sure use [`mounts`] and handle the error.
pub fn is_mounted(path: &Path) -> bool {
    #[cfg(windows)]
    return crate::ffi::windows::is_directory_reparse_point(path);
    #[allow(unreachable_code)]
    let target = mount_table_path(path);
    let Some(target) = target.to_str() else { return false };
    mounts().is_ok_and(|list| list.iter().any(|m| m.mount_point == target))
}

/// The mount point as sshfs gets it – and as its argv shows it later (`force_unmount` finds sshfs by it). Windows:
/// `/` separators – SSHFS-Win's sshfs is a Cygwin program, and `/` keeps Cygwin's argument parsing away from `\`.
pub fn mount_point_arg(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// A program path inside sshfs' `ssh_command` (split at blanks, `\` an escape): Windows gets `/` separators and,
/// when the path has a blank (`C:\Program Files\OpenSSH\ssh.exe` of `OpenSSH.Preview`), its 8.3 short form.
pub fn ssh_command_program(program: &Path) -> String {
    #[cfg(windows)]
    if program.to_string_lossy().contains(' ')
        && let Some(short) = crate::ffi::windows::short_path(program)
    {
        return mount_point_arg(&short);
    }
    mount_point_arg(program)
}

/// sshfs `-o` options of this OS (before the user's own from Settings): macFUSE / FUSE-T show `volname` in Finder;
/// Linux FUSE rejects it. Windows (`WinFsp`'s FUSE layer): files belong to the user who mounted (`uid=-1`, `gid=-1`,
/// `idmap=user`), nobody else gets access (`umask=0077`), Explorer shows `volname`.
///
/// The name joins the comma separated `-o` list, in which `\` escapes: a `,` in it would start an option of its own –
/// `volname=x,ssh_command=sh -c …` replaced the app's `ssh_command` (sshfs runs the last one; a mount name from a
/// shared connections file ran a command at the first mount – security re-check 2026-12-22, ADR 0073 addendum). The
/// name is only the label Finder / Explorer shows, so `,` and `\` become `_` here, whatever the path's origin (the
/// connections check refuses a `,` in a mount point already).
pub fn sshfs_options(mount_path: &Path) -> Vec<String> {
    let name: String = mount_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| if matches!(c, ',' | '\\') { '_' } else { c })
        .collect();
    if cfg!(target_os = "macos") {
        vec![format!("volname={name}")]
    } else if cfg!(windows) {
        vec![
            "idmap=user".into(),
            "uid=-1".into(),
            "gid=-1".into(),
            "umask=0077".into(),
            format!("volname={name}"),
        ]
    } else {
        Vec::new()
    }
}

/// Before sshfs starts (only when nothing is mounted there): macOS / Linux mount on an existing folder – it is
/// created. `WinFsp` creates the folder itself and refuses an existing one: only the parent is created, and an empty
/// folder left there (a plain one – a mount would be a reparse point) is removed; a folder with files stays and is
/// reported.
pub fn prepare_mount_point(path: &Path) -> std::io::Result<()> {
    if !cfg!(windows) {
        return std::fs::create_dir_all(path);
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir(path),
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "a file is in the way of the mount folder",
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Unmount strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnmountMode {
    /// macOS `diskutil unmount`, then `umount` (diskutil refuses some FUSE mounts); Linux `fusermount3 -u`, then
    /// `fusermount -u`. A refusal ("Resource busy" – a file is open) is reported, never forced.
    Normal,
    /// After a network change / dead connection: macOS `umount -f`, then `diskutil unmount force`; Linux
    /// `fusermount3 -u`, `fusermount -u`, then lazy `fusermount3 -uz`.
    Force,
}

/// One program with arguments (never through a shell).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl fmt::Display for ToolCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.program.display())?;
        for a in &self.args {
            write!(f, " {a}")?;
        }
        Ok(())
    }
}

/// Result of one tool run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRun {
    pub command: ToolCommand,
    pub outcome: ToolOutcome,
    /// stdout + stderr (for the mount log).
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    Exited(i32),
    /// Ended by a signal (no exit code).
    Signaled,
    /// Did not end within the timeout and was killed – the mount most likely does not respond.
    TimedOut,
    /// Could not be started (missing tool …).
    NotStarted(String),
}

/// What an unmount attempt did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmountReport {
    pub runs: Vec<ToolRun>,
    /// Still in the mount table afterwards.
    pub still_mounted: bool,
    /// A tool hung (normal mode stops there – the caller ends sshfs and forces).
    pub timed_out: bool,
}

/// The tools for `mode`, in order (pure; tools that are not installed are skipped).
pub fn unmount_commands(path: &Path, mode: UnmountMode) -> Vec<ToolCommand> {
    let p = path.to_string_lossy().into_owned();
    let tool = |program: Option<PathBuf>, args: &[&str]| {
        program.map(|program| ToolCommand {
            program,
            args: args
                .iter()
                .map(|a| (*a).to_owned())
                .chain(std::iter::once(p.clone()))
                .collect(),
        })
    };
    let list = if cfg!(windows) {
        // no unmount tool: the mount ends with sshfs (`WinFsp`)
        Vec::new()
    } else if cfg!(target_os = "macos") {
        let diskutil = Some(PathBuf::from("/usr/sbin/diskutil"));
        let umount = Some(PathBuf::from("/sbin/umount"));
        match mode {
            UnmountMode::Normal => vec![tool(diskutil, &["unmount"]), tool(umount, &[])],
            UnmountMode::Force => vec![tool(umount, &["-f"]), tool(diskutil, &["unmount", "force"])],
        }
    } else {
        let fuse3 = find_tool("fusermount3");
        let fuse2 = find_tool("fusermount");
        match mode {
            UnmountMode::Normal => vec![tool(fuse3, &["-u"]), tool(fuse2, &["-u"])],
            UnmountMode::Force => {
                vec![
                    tool(fuse3.clone(), &["-u"]),
                    tool(fuse2.clone(), &["-u"]),
                    tool(fuse3.or(fuse2), &["-uz"]),
                ]
            }
        }
    };
    list.into_iter().flatten().collect()
}

/// Runs the unmount tools of `mode` one after another while the mount is still in the mount table, each with
/// `timeout`. Normal mode stops at the first timeout. Blocking – call off the UI thread.
pub fn unmount(path: &Path, mode: UnmountMode, timeout: Duration) -> UnmountReport {
    let mut report = UnmountReport {
        runs: Vec::new(),
        still_mounted: is_mounted(path),
        timed_out: false,
    };
    for command in unmount_commands(path, mode) {
        if !report.still_mounted {
            break;
        }
        let run = run_with_timeout(&command, timeout);
        let hung = run.outcome == ToolOutcome::TimedOut;
        report.runs.push(run);
        report.still_mounted = is_mounted(path);
        if hung {
            report.timed_out = true;
            if mode == UnmountMode::Normal {
                break;
            }
        }
    }
    report
}

/// Runs a short tool, waits at most `timeout` and kills it afterwards. stdout/stderr are read concurrently.
pub fn run_with_timeout(command: &ToolCommand, timeout: Duration) -> ToolRun {
    let spawned = crate::command::command(&command.program)
        .args(&command.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            return ToolRun {
                command: command.clone(),
                outcome: ToolOutcome::NotStarted(e.to_string()),
                output: String::new(),
            };
        }
    };
    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        child
            .stderr
            .take()
            .map(|e| Box::new(e) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|mut r| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = r.read_to_end(&mut buf);
            buf
        })
    })
    .collect();
    let end = Instant::now() + timeout;
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().map_or(ToolOutcome::Signaled, ToolOutcome::Exited),
            Ok(None) if Instant::now() >= end => {
                let _ = child.kill();
                let _ = child.wait();
                break ToolOutcome::TimedOut;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => break ToolOutcome::NotStarted(e.to_string()),
        }
    };
    // A grandchild could keep the pipe open – only collect output of readers that finished.
    let mut output = String::new();
    for reader in readers {
        let deadline = Instant::now() + Duration::from_millis(200);
        while !reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !reader.is_finished() {
            continue;
        }
        if let Ok(bytes) = reader.join() {
            output.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    ToolRun {
        command: command.clone(),
        outcome,
        output,
    }
}

/// Looks a system tool up in the usual folders (not via `$PATH` of a GUI session, which may be minimal).
fn find_tool(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/bin", "/usr/local/bin", "/usr/sbin", "/sbin"]
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

/// Undoes the octal escapes of `/proc/self/mountinfo` (`\040` space, `\011` tab, `\012` newline, `\134` backslash).
pub fn unescape_mountinfo(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let digits = bytes
            .get(i + 1..i + 4)
            .filter(|d| d.iter().all(|b| (b'0'..=b'7').contains(b)));
        match digits {
            Some(d) if bytes[i] == b'\\' => {
                // three octal digits ≤ 0o377 fit a byte; larger values are kept verbatim
                let code = (u32::from(d[0] - b'0') << 6) | (u32::from(d[1] - b'0') << 3) | u32::from(d[2] - b'0');
                if let Ok(byte) = u8::try_from(code) {
                    out.push(byte);
                    i += 4;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            _ => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses `/proc/self/mountinfo`:
/// `36 35 98:0 /mnt1 /mnt/parent rw,noatime master:1 - ext3 /dev/root rw,errors=continue`
/// (optional fields end at `-`, then fs type, source, super options).
pub fn parse_mountinfo(text: &str) -> Vec<MountEntry> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            let mount_point = fields.get(4)?;
            let dash = fields.iter().skip(6).position(|f| *f == "-")? + 6;
            Some(MountEntry {
                mount_point: unescape_mountinfo(mount_point),
                fs_type: unescape_mountinfo(fields.get(dash + 1)?),
                source: unescape_mountinfo(fields.get(dash + 2).unwrap_or(&"")),
            })
        })
        .collect()
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{MountEntry, MountError};

    pub fn mounts() -> Result<Vec<MountEntry>, MountError> {
        Ok(sys::fs_stat_all()
            .map_err(MountError::Io)?
            .into_iter()
            .map(|(source, mount_point, fs_type)| MountEntry {
                mount_point,
                fs_type,
                source,
            })
            .collect())
    }

    mod sys {
        #![allow(unsafe_code)]
        use std::ffi::{CStr, c_char, c_int};

        fn text(field: &[c_char]) -> String {
            let bytes: Vec<u8> = field.iter().map(|c| c.to_ne_bytes()[0]).collect();
            CStr::from_bytes_until_nul(&bytes).map_or_else(
                |_| String::from_utf8_lossy(&bytes).into_owned(),
                |s| s.to_string_lossy().into_owned(),
            )
        }

        /// (source, mount point, fs type) of every mount, via `getfsstat(MNT_NOWAIT)` – never waits for a file system.
        pub fn fs_stat_all() -> std::io::Result<Vec<(String, String, String)>> {
            // SAFETY: a null buffer asks for the number of mounted file systems.
            let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
            if count < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let capacity = usize::try_from(count).unwrap_or(0) + 16; // mounts may appear in between
            // SAFETY: statfs is plain data; all-zero is a valid value.
            let mut buffer: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; capacity];
            let bytes = c_int::try_from(capacity * std::mem::size_of::<libc::statfs>()).unwrap_or(c_int::MAX);
            // SAFETY: the buffer is valid for `bytes` bytes; getfsstat fills at most that many entries.
            let n = unsafe { libc::getfsstat(buffer.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
            if n < 0 {
                return Err(std::io::Error::last_os_error());
            }
            buffer.truncate(usize::try_from(n).unwrap_or(0).min(capacity));
            Ok(buffer
                .iter()
                .map(|s| (text(&s.f_mntfromname), text(&s.f_mntonname), text(&s.f_fstypename)))
                .collect())
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{MountEntry, MountError, parse_mountinfo};

    pub fn mounts() -> Result<Vec<MountEntry>, MountError> {
        std::fs::read_to_string("/proc/self/mountinfo")
            .map(|t| parse_mountinfo(&t))
            .map_err(MountError::Io)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use super::{MountEntry, MountError};

    pub fn mounts() -> Result<Vec<MountEntry>, MountError> {
        Err(MountError::Unsupported)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn volname_cannot_add_an_option() {
        // a `,` would start an option of its own in sshfs' `-o` list (`ssh_command=` runs a program)
        let options = sshfs_options(Path::new("/m/a,ssh_command=sh -c x\\,y"));
        assert!(
            options.iter().all(|o| !o.contains(',') && !o.contains('\\')),
            "{options:?}"
        );
        if cfg!(target_os = "macos") {
            assert_eq!(options, ["volname=a_ssh_command=sh -c x__y"]);
        }
    }

    #[test]
    fn mountinfo_unescaping() {
        assert_eq!(unescape_mountinfo(r"/home/a\040b/mnt\011x"), "/home/a b/mnt\tx");
        assert_eq!(unescape_mountinfo(r"back\134slash"), "back\\slash");
        assert_eq!(unescape_mountinfo(r"line\012break"), "line\nbreak");
        assert_eq!(unescape_mountinfo(r"trailing\04"), r"trailing\04");
        assert_eq!(unescape_mountinfo(r"not\xyzoctal"), r"not\xyzoctal");
        assert_eq!(unescape_mountinfo("Müller"), "Müller");
    }

    #[test]
    fn mountinfo_parsing() {
        let text = "36 35 98:0 /mnt1 /mnt/parent rw,noatime master:1 - ext3 /dev/root rw,errors=continue\n\
                    90 29 0:52 / /home/me/mnt/my\\040reports rw,nosuid,nodev shared:5 master:3 - fuse.sshfs \
                    me@sftp:/mnt/reports rw,user_id=1000\n\
                    25 1 0:22 / /proc rw - proc proc rw\n\
                    broken line\n";
        let list = parse_mountinfo(text);
        assert_eq!(list.len(), 3);
        assert_eq!(
            list[0],
            MountEntry {
                mount_point: "/mnt/parent".into(),
                fs_type: "ext3".into(),
                source: "/dev/root".into()
            }
        );
        assert_eq!(list[1].mount_point, "/home/me/mnt/my reports");
        assert_eq!(list[1].fs_type, "fuse.sshfs");
        assert_eq!(list[1].source, "me@sftp:/mnt/reports");
        assert_eq!(list[2].mount_point, "/proc");
    }

    #[test]
    fn mount_table_path_resolves_parent_only() {
        let dir = std::env::temp_dir();
        let resolved = mount_table_path(&dir.join("molecp-not-there-mount"));
        assert!(resolved.ends_with("molecp-not-there-mount"));
        assert_eq!(resolved.parent().unwrap(), std::fs::canonicalize(&dir).unwrap());
        // a missing parent stays as given
        let missing = Path::new("/molecp-no-such-dir/x");
        assert_eq!(mount_table_path(missing), missing);
    }

    #[test]
    fn unmount_command_order() {
        let path = Path::new("/Users/me/mnt/reports");
        let force = unmount_commands(path, UnmountMode::Force);
        let normal = unmount_commands(path, UnmountMode::Normal);
        if cfg!(target_os = "macos") {
            assert_eq!(force[0].to_string(), "/sbin/umount -f /Users/me/mnt/reports");
            assert_eq!(
                force[1].to_string(),
                "/usr/sbin/diskutil unmount force /Users/me/mnt/reports"
            );
            assert_eq!(
                normal[0].to_string(),
                "/usr/sbin/diskutil unmount /Users/me/mnt/reports"
            );
            assert_eq!(normal[1].to_string(), "/sbin/umount /Users/me/mnt/reports");
        } else {
            for c in force.iter().chain(&normal) {
                assert!(c.program.ends_with("fusermount3") || c.program.ends_with("fusermount"));
                assert_eq!(c.args.last().map(String::as_str), Some("/Users/me/mnt/reports"));
            }
            if let Some(last) = force.last() {
                assert_eq!(last.args[0], "-uz");
            }
        }
    }

    #[test]
    fn unmount_of_unmounted_path_runs_nothing() {
        let report = unmount(
            Path::new("/molecp-no-such-dir/x"),
            UnmountMode::Force,
            Duration::from_secs(1),
        );
        assert!(report.runs.is_empty());
        assert!(!report.still_mounted);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn root_is_in_mount_table() {
        let list = mounts().unwrap();
        assert!(list.iter().any(|m| m.mount_point == "/"));
    }

    #[cfg(unix)]
    #[test]
    fn tool_timeout_and_exit_codes() {
        let quick = ToolCommand {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "echo hi; exit 3".into()],
        };
        let run = run_with_timeout(&quick, Duration::from_secs(5));
        assert_eq!(run.outcome, ToolOutcome::Exited(3));
        assert_eq!(run.output.trim(), "hi");
        let slow = ToolCommand {
            program: "/bin/sleep".into(),
            args: vec!["5".into()],
        };
        let start = Instant::now();
        assert_eq!(
            run_with_timeout(&slow, Duration::from_millis(200)).outcome,
            ToolOutcome::TimedOut
        );
        assert!(start.elapsed() < Duration::from_secs(3));
        let missing = ToolCommand {
            program: "/molecp-no-such-tool".into(),
            args: vec![],
        };
        assert!(matches!(
            run_with_timeout(&missing, Duration::from_secs(1)).outcome,
            ToolOutcome::NotStarted(_)
        ));
    }
}
