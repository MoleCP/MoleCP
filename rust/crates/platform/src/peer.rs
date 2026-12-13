//! Local IPC sockets and process lookups for the askpass peer check (ADR 0022) and `LoginContext`.
//!
//! Peer pid: macOS `LOCAL_PEERPID`, Linux `SO_PEERCRED`; process lookups (exe, parent, argv, signals) come from
//! [`crate::procs`]. Windows (ADR 0064): named pipes behind the same names (`pipe.rs`; peer pid
//! `GetNamedPipeClientProcessId`, same user = same token SID).
//!
//! The auth crate only uses [`LocalListener`] / [`LocalStream`] and the functions here – no Unix API outside this
//! crate.

#[cfg(unix)]
use crate::ffi::auth as ffi;
use crate::procs;
use std::io;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

/// Listening IPC endpoint (unix socket).
#[cfg(unix)]
pub type LocalListener = std::os::unix::net::UnixListener;
/// Connected IPC stream (unix socket).
#[cfg(unix)]
pub type LocalStream = std::os::unix::net::UnixStream;
#[cfg(windows)]
pub use crate::pipe::{
    LocalListener, LocalStream, bind_private, connect_own, is_same_user, is_served, peer_pid, peer_uid,
    remove_own_socket, socket_identity,
};

/// macOS `sockaddr_un.sun_path` holds 104 bytes incl. NUL, Linux 108 – stay at the smaller limit everywhere.
pub const MAX_SOCKET_PATH: usize = 103;

/// Default askpass socket: macOS `NSTemporaryDirectory()/molecp-askpass-<uid>.sock` (one app
/// instance per socket), Linux `$XDG_RUNTIME_DIR/molecp-askpass.sock` (fallback `/tmp/molecp-<uid>/`, 0700).
pub fn askpass_socket_path() -> PathBuf {
    socket_path("askpass")
}

/// `<runtime dir>/molecp-<name>[-<uid>].sock` – shared by the askpass and control sockets.
pub fn socket_path(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        crate::pipe::pipe_path(name)
    }
    #[cfg(unix)]
    let uid = crate::ffi::uid();
    #[cfg(target_os = "macos")]
    {
        let dir = ffi::user_temp_dir().unwrap_or_else(std::env::temp_dir);
        dir.join(format!("molecp-{name}-{uid}.sock"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = runtime_dir(std::env::var_os("XDG_RUNTIME_DIR"), uid, &|dir| {
            owned_private_dir(dir, uid)
        });
        if dir.starts_with("/tmp") {
            // bind fails visibly if this did not work – or when another user created the folder (`trusted_dir`)
            let _ = crate::fs::create_private_dir(&dir);
        }
        dir.join(format!("molecp-{name}.sock"))
    }
}

/// Linux runtime folder of the sockets: `$XDG_RUNTIME_DIR`, else `/run/user/<uid>` when it is the user's own folder
/// (systemd-logind creates it 0700), else `/tmp/molecp-<uid>`. Claude Desktop starts MCP servers with an almost empty
/// environment (no `XDG_RUNTIME_DIR`, 2026-11-29): the MCP process looked in `/tmp/molecp-<uid>/` while the app served
/// `/run/user/<uid>/` and every tool answered "MoleCP is not running". App and helpers must find the same folder.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn runtime_dir(xdg: Option<std::ffi::OsString>, uid: u32, usable: &dyn Fn(&Path) -> bool) -> PathBuf {
    if let Some(dir) = xdg.filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let run_user = PathBuf::from(format!("/run/user/{uid}"));
    if usable(&run_user) {
        return run_user;
    }
    PathBuf::from(format!("/tmp/molecp-{uid}"))
}

/// The runtime folder of this user (see [`runtime_dir`]).
#[cfg(all(unix, not(target_os = "macos")))]
pub fn user_runtime_dir() -> PathBuf {
    let uid = crate::ffi::uid();
    runtime_dir(std::env::var_os("XDG_RUNTIME_DIR"), uid, &|dir| {
        owned_private_dir(dir, uid)
    })
}

/// A folder owned by `uid` that nobody else may enter (the user's runtime folder).
#[cfg(all(unix, not(target_os = "macos")))]
fn owned_private_dir(dir: &Path, uid: u32) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    // no group/other bits (mode & 0o077 == 0)
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode().trailing_zeros() >= 6)
}

/// Errors of [`bind_private`].
#[derive(Debug)]
pub enum BindError {
    /// The path is longer than [`MAX_SOCKET_PATH`] bytes.
    PathTooLong(PathBuf),
    /// Another process answers on the socket – it is not taken over.
    AlreadyServed(PathBuf),
    Io(PathBuf, io::Error),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PathTooLong(path) => write!(
                f,
                "socket path {} is longer than {MAX_SOCKET_PATH} bytes",
                path.display()
            ),
            Self::AlreadyServed(path) => write!(f, "another process already serves {}", path.display()),
            Self::Io(path, error) => write!(f, "cannot listen on {}: {error}", path.display()),
        }
    }
}

impl std::error::Error for BindError {}

/// Identity of a socket file – `stop()` only unlinks the file it created itself.
///
/// Device + inode alone are not unique over time: a file system hands a freed inode number to the next new file
/// (seen 2026-11-29 on the GitHub Linux runner – a taken-over stale socket got the old inode back), so an instance
/// would have removed the socket of the instance that replaced it. The birth time (status change time where the
/// file system has none) tells the two files apart. A later `chmod` of the file changes the status change time –
/// then the file just counts as foreign and stays (never deleted on a guess).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketIdentity {
    dev: u64,
    ino: u64,
    born: std::time::SystemTime,
}

#[cfg(windows)]
impl SocketIdentity {
    /// Pipes have no file to identify (`pipe::bind_private`); nothing is ever removed by it.
    pub(crate) fn none() -> Self {
        Self {
            dev: 0,
            ino: 0,
            born: std::time::UNIX_EPOCH,
        }
    }
}

/// Identity of the file at `path` (no symlink following), None if missing.
#[cfg(unix)]
pub fn socket_identity(path: &Path) -> Option<SocketIdentity> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    let born = meta.created().ok().or_else(|| {
        let secs = u64::try_from(meta.ctime()).ok()?;
        let nanos = u32::try_from(meta.ctime_nsec()).ok()?;
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::new(secs, nanos))
    })?;
    Some(SocketIdentity {
        dev: meta.dev(),
        ino: meta.ino(),
        born,
    })
}

/// A folder that may hold the app's sockets: owned by this user or by root, **and** nobody else can remove or replace
/// our file there – not writable by group/others, or sticky like `/tmp` (`1777`). Another user's folder (e.g. a
/// `/tmp/molecp-<uid>` created before the app by someone else, or a link to one) or a world-writable folder without
/// the sticky bit could swap the socket under helpers and the MCP process (audit 2026-11-30, ADR 0046). Root counts
/// as trusted owner: root can do anything anyway – what makes its folders safe is the sticky bit, checked here.
#[cfg(unix)]
pub fn trusted_dir(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let trusted_owner = |m: &std::fs::Metadata| m.uid() == crate::ffi::uid() || m.uid() == 0;
    // A link is followed (macOS `/tmp` → `/private/tmp`, seen on CI 2026-12-01) only when the link itself belongs to
    // this user or root – another user's link could be pointed elsewhere later. Then the target must be trusted too.
    let Ok(link) = std::fs::symlink_metadata(dir) else {
        return false;
    };
    if link.file_type().is_symlink() && !trusted_owner(&link) {
        return false;
    }
    std::fs::metadata(dir).is_ok_and(|m| m.is_dir() && trusted_owner(&m) && only_owner_replaces(m.mode()))
}

/// Folder mode: only the owner can remove or rename entries – no group/other write bit, or the sticky bit set.
#[cfg(unix)]
pub fn only_owner_replaces(mode: u32) -> bool {
    mode & 0o022 == 0 || mode & 0o1000 != 0
}

/// Connects to one of the app's sockets and checks that the **server** runs as this user (`getpeereid` /
/// `SO_PEERCRED`) – a socket another user serves is never talked to (ADR 0046).
#[cfg(unix)]
pub fn connect_own(path: &Path) -> io::Result<LocalStream> {
    let stream = LocalStream::connect(path)?;
    if is_same_user(&stream) {
        Ok(stream)
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is served by another user", path.display()),
        ))
    }
}

/// Another process answers on this socket (a stale file of a crashed app refuses the connection).
#[cfg(unix)]
pub fn is_served(path: &Path) -> bool {
    LocalStream::connect(path).is_ok()
}

/// Listens on `path` with mode 0600. A socket another process answers on is **not** taken over (a second
/// instance once broke the running app's askpass that way); a stale/broken socket file is replaced.
#[cfg(unix)]
pub fn bind_private(path: &Path) -> Result<(LocalListener, SocketIdentity), BindError> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    if path.as_os_str().as_bytes().len() > MAX_SOCKET_PATH {
        return Err(BindError::PathTooLong(path.to_owned()));
    }
    if let Some(dir) = path.parent()
        && !trusted_dir(dir)
    {
        return Err(BindError::Io(
            path.to_owned(),
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "{} is not a folder of this user (or root) – not used for the socket",
                    dir.display()
                ),
            ),
        ));
    }
    if is_served(path) {
        return Err(BindError::AlreadyServed(path.to_owned()));
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(BindError::Io(path.to_owned(), e)),
    }
    let listener = LocalListener::bind(path).map_err(|e| BindError::Io(path.to_owned(), e))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| BindError::Io(path.to_owned(), e))?;
    let identity = socket_identity(path).ok_or_else(|| {
        BindError::Io(
            path.to_owned(),
            io::Error::new(io::ErrorKind::NotFound, "socket file vanished"),
        )
    })?;
    Ok((listener, identity))
}

/// Removes the socket file only if it is still the one identified by `identity` (another instance may own it now).
#[cfg(unix)]
pub fn remove_own_socket(path: &Path, identity: SocketIdentity) {
    if socket_identity(path) == Some(identity) {
        let _ = std::fs::remove_file(path);
    }
}

/// Process id of the peer of a connected stream.
#[cfg(unix)]
pub fn peer_pid(stream: &LocalStream) -> Option<i32> {
    use std::os::fd::AsRawFd;
    ffi::peer_pid(stream.as_raw_fd())
}

/// User id of the peer of a connected stream (`getpeereid` / `SO_PEERCRED`); `None` = unknown.
#[cfg(unix)]
pub fn peer_uid(stream: &LocalStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    ffi::peer_uid(stream.as_raw_fd())
}

/// The peer runs as this user. An unknown peer uid counts as another user – a socket server that relies on it
/// refuses the connection (control socket, backlog 2026-11-29: not only the 0600 file mode).
#[cfg(unix)]
pub fn is_same_user(stream: &LocalStream) -> bool {
    same_user(peer_uid(stream), crate::ffi::uid())
}

/// [`is_same_user`] without the socket.
pub fn same_user(peer: Option<u32>, own: u32) -> bool {
    peer == Some(own)
}

/// Executable path of a process (`procs::executable_path`).
pub fn executable_path(pid: i32) -> Option<PathBuf> {
    procs::executable_path(pid)
}

/// Parent process id (`procs::parent_pid`).
pub fn parent_pid(pid: i32) -> Option<i32> {
    procs::parent_pid(pid)
}

/// argv of a process (argv\[0\] included) – for `LoginContext` (which login asks).
pub fn process_args(pid: i32) -> Option<Vec<String>> {
    procs::arguments(pid)
}

/// Whether the asking ssh still exists – requests and touch notices of ended processes are dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    Alive,
    /// Gone (or a zombie nobody reaped yet – it cannot ask or log in anymore)
    Ended,
}

pub fn process_state(pid: i32) -> ProcessState {
    if procs::alive(pid) {
        ProcessState::Alive
    } else {
        ProcessState::Ended
    }
}

/// SIGTERM to one process ("Cancel" in the touch notice ends the waiting ssh). Never pid ≤ 1 or the app itself.
pub fn terminate(pid: i32) -> bool {
    procs::send_signal(pid, procs::Signal::Term).is_ok()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn pipe_names_carry_the_user_sid() {
        let path = socket_path("askpass");
        let text = path.to_string_lossy();
        assert!(text.starts_with(r"\\.\pipe\molecp-askpass-S-1-"), "{text}");
        assert!(
            matches!(bind_private(&path), Err(BindError::Io(..))),
            "no pipe server before phase 1"
        );
        assert!(!is_served(&path));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn runtime_dir_without_xdg_finds_the_systemd_folder() {
        let yes = |_: &Path| true;
        let no = |_: &Path| false;
        assert_eq!(
            runtime_dir(Some("/run/user/7".into()), 7, &no),
            PathBuf::from("/run/user/7")
        );
        assert_eq!(
            runtime_dir(Some("".into()), 7, &yes),
            PathBuf::from("/run/user/7"),
            "empty = unset"
        );
        assert_eq!(
            runtime_dir(None, 7, &yes),
            PathBuf::from("/run/user/7"),
            "Claude Desktop's MCP environment"
        );
        assert_eq!(runtime_dir(None, 7, &no), PathBuf::from("/tmp/molecp-7"));
    }

    #[cfg(unix)]
    #[test]
    fn own_process_lookups() {
        let me = i32::try_from(std::process::id()).unwrap();
        let exe = executable_path(me).unwrap();
        assert_eq!(
            std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap(),
            std::fs::canonicalize(exe).unwrap()
        );
        let parent = parent_pid(me).unwrap();
        assert!(parent > 0);
        assert_eq!(i32::try_from(std::os::unix::process::parent_id()).unwrap(), parent);
        let args = process_args(me).unwrap();
        assert!(!args.is_empty());
    }

    /// macOS `/tmp` is a link to `/private/tmp`: a socket folder behind a trusted link must be accepted (CI
    /// 2026-12-01 – every askpass end-to-end test failed to bind).
    #[cfg(unix)]
    #[test]
    fn trusted_dir_follows_own_links() {
        use std::os::unix::fs::PermissionsExt as _;
        let base = std::env::temp_dir().join(format!("molecp-td-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("real")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
        std::fs::write(base.join("file"), "x").unwrap();
        assert!(trusted_dir(&base.join("real")));
        assert!(trusted_dir(&base.join("link")));
        assert!(!trusted_dir(&base.join("file")), "not a folder");
        assert!(!trusted_dir(&base.join("missing")));
        // writable by others: only with the sticky bit (like /tmp)
        let set = |mode| std::fs::set_permissions(base.join("real"), std::fs::Permissions::from_mode(mode)).unwrap();
        set(0o777);
        assert!(!trusted_dir(&base.join("real")), "0777 without sticky bit");
        assert!(!trusted_dir(&base.join("link")), "link to 0777 without sticky bit");
        set(0o775);
        assert!(!trusted_dir(&base.join("real")), "group-writable");
        set(0o1777);
        assert!(trusted_dir(&base.join("real")), "sticky like /tmp");
        set(0o755);
        assert!(trusted_dir(&base.join("real")));
        assert!(only_owner_replaces(0o40700) && only_owner_replaces(0o41777) && !only_owner_replaces(0o40757));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn socket_peer_and_ownership() {
        let path = PathBuf::from(format!("/tmp/molecp-pt-{}.sock", std::process::id()));
        let (listener, identity) = bind_private(&path).unwrap();
        let client = LocalStream::connect(&path).unwrap();
        let (server, _) = listener.accept().unwrap();
        assert_eq!(peer_pid(&server), Some(i32::try_from(std::process::id()).unwrap()));
        assert_eq!(peer_uid(&server), Some(crate::ffi::uid()));
        assert!(is_same_user(&server));
        assert!(same_user(Some(501), 501) && !same_user(Some(0), 501) && !same_user(None, 501));
        assert!(matches!(bind_private(&path), Err(BindError::AlreadyServed(_))));
        drop((client, server, listener));
        // Other tests spawn processes in parallel; on macOS a child forked before `CLOEXEC` is set inherits the
        // listening socket and keeps it served for a moment – wait until the file is really stale.
        for _ in 0..100 {
            if !is_served(&path) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // File times come from a coarse clock (one tick ≤ 10 ms): a replacement created within the same tick could
        // get the old inode *and* the same birth time. Between two app instances far more time passes.
        std::thread::sleep(std::time::Duration::from_millis(30));
        // stale file (nobody listens) → taken over, with a new identity (the inode number may be reused)
        let (listener, second) = bind_private(&path).unwrap();
        assert_ne!(identity, second);
        remove_own_socket(&path, identity);
        assert!(path.exists(), "not ours anymore – kept");
        remove_own_socket(&path, second);
        assert!(!path.exists());
        drop(listener);
        let long = PathBuf::from(format!("/tmp/{}.sock", "x".repeat(120)));
        assert!(matches!(bind_private(&long), Err(BindError::PathTooLong(_))));
    }
}
