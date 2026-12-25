//! One running app per user (ADR 0064 addendum 2026-12-24): a second start asks the running app to show its window and
//! ends. Without it a second app opened that shared the settings file but had no askpass and MCP sockets (Windows
//! test 2026-12-23, Linux 2026-12-07). macOS does not need it – `LaunchServices` never starts a bundle twice.
//!
//! - Whoever serves the endpoint `instance` ([`endpoint`]) is the running app. On Windows the first pipe instance is
//!   taken atomically and vanishes with the process; on Unix a lock file next to the socket decides (released by the
//!   kernel when the process ends, also after a crash), because replacing a stale socket file is not atomic – two apps
//!   started at the same moment would both win.
//! - Only a server that runs as this user is asked (`peer::connect_own`) and only clients of this user are answered.
//! - A second start never gives up silently: an app that ends meanwhile is waited for (its connection closes with the
//!   process) and replaced; one that does not answer is reported ([`Start::NotAnswering`]) so the user can decide.
//!   Whenever the check itself cannot work (no runtime folder, endpoint held by someone else) the app just starts.

use crate::peer::{self, BindError, LocalListener, LocalStream};
use crate::procs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Longest request / answer line.
const MAX_LINE: usize = 64;
/// Pause and number of tries while the running app is just appearing or going away.
const PAUSE: Duration = Duration::from_millis(50);
const TRIES: u32 = 100;

/// Why the app was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// By the user: the window of the running app comes to the front.
    Show,
    /// By "Open at login": the running app stays as it is – never a window nobody asked for.
    Background,
}

impl Request {
    fn line(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Background => "background",
        }
    }

    fn parse(line: &str) -> Option<Self> {
        [Self::Show, Self::Background].into_iter().find(|r| r.line() == line)
    }
}

/// What this start is.
#[derive(Debug)]
pub enum Start {
    /// The only app: keep the value until the process ends.
    First(Instance),
    /// Another app runs and took the request – end now.
    HandedOver,
    /// Another app runs but did not answer in time (its process, if known).
    NotAnswering(Option<procs::Pid>),
    /// The check does not work here – start without it.
    Unchecked(String),
}

type Handler = Arc<dyn Fn(Request) + Send + Sync>;

enum State {
    /// The app is still starting: requests wait.
    Starting,
    Ready(Handler),
    /// The app is quitting: a new start waits for the end of this process.
    Quitting,
    Ended,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn set(&self, state: State) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
        self.changed.notify_all();
    }

    /// The handler once the app is ready; `None` = the app ends.
    fn handler(&self) -> Option<Handler> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            match &*state {
                State::Ready(handler) => return Some(handler.clone()),
                State::Quitting | State::Ended => return None,
                State::Starting => state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner),
            }
        }
    }

    fn ended(&self) -> bool {
        matches!(*self.state.lock().unwrap_or_else(PoisonError::into_inner), State::Ended)
    }

    fn wait_for_end(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while !matches!(*state, State::Ended) {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// This process is the running app. Requests of later starts wait until [`Instance::ready`].
pub struct Instance {
    shared: Arc<Shared>,
    path: PathBuf,
    server: Option<std::thread::JoinHandle<()>>,
    /// Unix: held (locked) as long as this is the running app; the file itself stays.
    _lock: Option<std::fs::File>,
}

impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Instance")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl Instance {
    /// The app is up: `handler` runs (on a thread of its own) for each later start, which ends when it returns.
    pub fn ready(&self, handler: impl Fn(Request) + Send + Sync + 'static) {
        self.shared.set(State::Ready(Arc::new(handler)));
    }

    /// The app is quitting: a start from now on waits until this process is gone, then runs itself.
    pub fn quitting(&self) {
        self.shared.set(State::Quitting);
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.shared.set(State::Ended);
        // wakes the server out of `accept`; joined, so the endpoint is free when this returns
        if LocalStream::connect(&self.path).is_ok()
            && let Some(server) = self.server.take()
        {
            let _ = server.join();
        }
    }
}

/// The endpoint of this user's running app.
pub fn endpoint() -> PathBuf {
    peer::socket_path("instance")
}

/// Becomes the running app or hands `request` to the one that runs. `patience`: how long that one may take to answer
/// (it may still be starting). Blocks; call it before anything of the app touches files, sockets or the tray.
pub fn claim(path: &Path, request: Request, patience: Duration) -> Start {
    for _ in 0..TRIES {
        match serve(path) {
            Ok(Some(instance)) => return Start::First(instance),
            Ok(None) => {}
            Err(error) => return Start::Unchecked(error),
        }
        match hand_over(path, request, patience) {
            Handover::Done => return Start::HandedOver,
            Handover::NoAnswer(pid) => return Start::NotAnswering(pid),
            Handover::Refused(error) => return Start::Unchecked(error),
            Handover::Gone => std::thread::sleep(PAUSE),
        }
    }
    Start::Unchecked(format!("{} is held, but nobody answers on it", path.display()))
}

/// Ends an app that does not answer – only a process of the same program (`path` is served by this user, checked by
/// [`claim`]). `false` = left alone.
pub fn end_unresponsive(pid: procs::Pid) -> bool {
    // Linux marks the program of a running app whose file was replaced by an update
    let name = |path: PathBuf| {
        let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
        Some(name.trim_end_matches(" (deleted)").to_owned())
    };
    let own = std::env::current_exe().ok().and_then(name);
    if own.is_none() || procs::executable_path(pid).and_then(name) != own {
        return false;
    }
    procs::terminate(&std::iter::once(pid).collect(), Duration::from_secs(5));
    true
}

/// Serves the endpoint; `None` = another app holds it.
fn serve(path: &Path) -> Result<Option<Instance>, String> {
    #[cfg(unix)]
    let lock = {
        let Some(lock) = lock_file(path).map_err(|e| format!("{}: {e}", path.display()))? else {
            return Ok(None);
        };
        Some(lock)
    };
    #[cfg(not(unix))]
    let lock = None;
    let (listener, identity) = match peer::bind_private(path) {
        Ok(bound) => bound,
        Err(BindError::AlreadyServed(_)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let shared = Arc::new(Shared {
        state: Mutex::new(State::Starting),
        changed: Condvar::new(),
    });
    let (state, socket) = (shared.clone(), path.to_owned());
    let server = std::thread::spawn(move || {
        accept_all(&listener, &state);
        peer::remove_own_socket(&socket, identity);
    });
    Ok(Some(Instance {
        shared,
        path: path.to_owned(),
        server: Some(server),
        _lock: lock,
    }))
}

/// `<socket>.lock`, locked for this process; `None` = locked by another one. The file is never removed: a start that
/// opened it before the removal and one that creates it anew would both hold "the" lock.
#[cfg(unix)]
fn lock_file(path: &Path) -> io::Result<Option<std::fs::File>> {
    use std::os::unix::fs::OpenOptionsExt as _;
    if !path.parent().is_some_and(peer::trusted_dir) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the folder does not belong to this user",
        ));
    }
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(name)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

fn accept_all(listener: &LocalListener, shared: &Arc<Shared>) {
    loop {
        let accepted = listener.accept();
        if shared.ended() {
            return;
        }
        match accepted {
            Ok(connection) => {
                let shared = shared.clone();
                std::thread::spawn(move || answer(connection.0, &shared));
            }
            // out of handles: try again instead of spinning
            Err(_) => std::thread::sleep(PAUSE),
        }
    }
}

/// One later start: its request, then `done` once the handler returned, or `quitting` and an open connection until this
/// process ends. Anything else gets no answer.
fn answer(mut stream: LocalStream, shared: &Shared) {
    if !peer::is_same_user(&stream) {
        return;
    }
    let Ok(Some(line)) = read_line(&mut stream, Duration::from_secs(5)) else {
        return;
    };
    let Some(request) = Request::parse(&line) else {
        return;
    };
    if let Some(handler) = shared.handler() {
        handler(request);
        let _ = stream.write_all(b"done\n");
    } else if stream.write_all(b"quitting\n").is_ok() {
        shared.wait_for_end();
    }
}

enum Handover {
    Done,
    /// Nobody there (any more).
    Gone,
    NoAnswer(Option<procs::Pid>),
    /// Served by another user.
    Refused(String),
}

fn hand_over(path: &Path, request: Request, patience: Duration) -> Handover {
    let end = Instant::now() + patience;
    let mut stream = loop {
        match peer::connect_own(path) {
            Ok(stream) => break stream,
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Handover::Refused(e.to_string()),
            // Windows: the pipe is busy while other starts take their turn – several at the same moment used up the
            // tries of one connect within milliseconds (CI 2026-12-24). Only a pipe that stays busy is no answer.
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                if Instant::now() >= end {
                    return Handover::NoAnswer(None);
                }
                std::thread::sleep(PAUSE);
            }
            Err(_) => return Handover::Gone,
        }
    };
    let pid = peer::peer_pid(&stream);
    if let Some(pid) = pid {
        let_take_focus(pid);
    }
    if stream.write_all(format!("{}\n", request.line()).as_bytes()).is_err() {
        return Handover::Gone;
    }
    match read_line(&mut stream, patience) {
        Ok(Some(line)) if line == "done" => Handover::Done,
        // it quits: the connection ends with its process
        Ok(Some(line)) if line == "quitting" => match read_line(&mut stream, patience) {
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Handover::NoAnswer(pid),
            _ => Handover::Gone,
        },
        Err(e) if e.kind() == io::ErrorKind::TimedOut => Handover::NoAnswer(pid),
        // ended before it answered (quit, crash), or not our protocol
        _ => Handover::Gone,
    }
}

/// The app started by the user's click may bring its window to the front, the running one may not (Windows'
/// foreground lock would only flash the task bar) – this start passes its right on.
fn let_take_focus(pid: procs::Pid) {
    #[cfg(windows)]
    crate::ffi::windows::allow_foreground(pid);
    #[cfg(not(windows))]
    let _ = pid;
}

/// One line within `limit` (`TimedOut` otherwise); `None` = the other side closed the connection.
fn read_line(stream: &mut LocalStream, limit: Duration) -> io::Result<Option<String>> {
    let timed_out = || io::Error::new(io::ErrorKind::TimedOut, "no answer in time");
    let end = Instant::now() + limit;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(timed_out());
        }
        match stream.set_read_timeout(Some(left)) {
            // macOS refuses options of a socket whose other side closed already – its answer is still in the buffer,
            // and reading it never blocks (macOS CI 2026-12-25: the answer was dropped and asked for again and again)
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {}
            set => set?,
        }
        match stream.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) if byte[0] == b'\n' => return Ok(Some(String::from_utf8_lossy(&line).into_owned())),
            Ok(_) if line.len() >= MAX_LINE => return Err(io::Error::other("line too long")),
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Err(timed_out());
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    const LONG: Duration = Duration::from_secs(20);

    struct Endpoint(PathBuf);

    impl Endpoint {
        /// Never the app's own endpoint.
        fn new(name: &str) -> Self {
            #[cfg(windows)]
            return Self(crate::pipe::pipe_path(&format!("test-{name}-{}", std::process::id())));
            #[cfg(unix)]
            {
                let dir = std::env::temp_dir().join(format!("molecp-one-{name}-{}", std::process::id()));
                crate::fs::create_private_dir(&dir).unwrap();
                Self(dir.join("i.sock"))
            }
        }
        fn claim(&self, request: Request, patience: Duration) -> Start {
            claim(&self.0, request, patience)
        }
        fn first(&self) -> Instance {
            match self.claim(Request::Show, LONG) {
                Start::First(instance) => instance,
                other => panic!("{other:?}"),
            }
        }
    }

    #[cfg(unix)]
    impl Drop for Endpoint {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    #[test]
    fn second_start_is_handed_over_with_its_reason() {
        let at = Endpoint::new("hand");
        let first = at.first();
        let (tx, rx) = mpsc::channel();
        first.ready(move |request| tx.send(request).unwrap());
        assert!(matches!(at.claim(Request::Show, LONG), Start::HandedOver));
        assert!(matches!(at.claim(Request::Background, LONG), Start::HandedOver));
        assert_eq!(
            rx.iter().take(2).collect::<Vec<_>>(),
            [Request::Show, Request::Background]
        );
    }

    #[test]
    fn a_start_during_the_start_waits_until_the_app_is_ready() {
        let at = Endpoint::new("early");
        let first = at.first();
        std::thread::scope(|s| {
            let second = s.spawn(|| at.claim(Request::Show, LONG));
            std::thread::sleep(Duration::from_millis(200));
            assert!(!second.is_finished());
            first.ready(|_| {});
            assert!(matches!(second.join().unwrap(), Start::HandedOver));
        });
    }

    #[test]
    fn simultaneous_starts_have_one_winner() {
        let at = Endpoint::new("race");
        let (winners, handed) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let barrier = std::sync::Barrier::new(8);
        let kept = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    barrier.wait();
                    match at.claim(Request::Show, LONG) {
                        Start::First(instance) => {
                            winners.fetch_add(1, Ordering::SeqCst);
                            instance.ready(|_| {});
                            kept.lock().unwrap().push(instance);
                        }
                        Start::HandedOver => {
                            handed.fetch_add(1, Ordering::SeqCst);
                        }
                        other => panic!("{other:?}"),
                    }
                });
            }
        });
        assert_eq!((winners.into_inner(), handed.into_inner()), (1, 7));
    }

    #[test]
    fn a_start_while_the_app_quits_takes_over_afterwards() {
        let at = Endpoint::new("quit");
        let first = at.first();
        first.ready(|_| panic!("a quitting app shows nothing"));
        first.quitting();
        std::thread::scope(|s| {
            let second = s.spawn(|| at.claim(Request::Show, LONG));
            std::thread::sleep(Duration::from_millis(200));
            assert!(!second.is_finished(), "waits for the end of the first app");
            drop(first);
            assert!(matches!(second.join().unwrap(), Start::First(_)));
        });
        // and nothing is left of either
        assert!(matches!(at.claim(Request::Background, LONG), Start::First(_)));
    }

    #[test]
    fn a_hanging_app_is_reported_not_waited_for() {
        let at = Endpoint::new("hang");
        let first = at.first();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Mutex::new(blocked);
        first.ready(move |_| {
            let _ = blocked.lock().unwrap().recv();
        });
        let started = Instant::now();
        match at.claim(Request::Show, Duration::from_millis(300)) {
            Start::NotAnswering(pid) => assert_eq!(pid, Some(procs::current_pid())),
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        drop(release);
    }

    #[test]
    fn garbage_gets_no_answer() {
        let at = Endpoint::new("garbage");
        let first = at.first();
        first.ready(|_| panic!("not a request"));
        for text in ["quit\n".to_owned(), format!("{}\n", "x".repeat(500))] {
            let mut stream = peer::connect_own(&at.0).unwrap();
            let _ = stream.write_all(text.as_bytes());
            assert!(!matches!(read_line(&mut stream, LONG), Ok(Some(_))));
        }
    }

    /// A crashed app leaves the socket and the lock file behind, but not the lock.
    #[cfg(unix)]
    #[test]
    fn leftovers_of_a_crash_are_replaced() {
        let at = Endpoint::new("stale");
        drop(std::os::unix::net::UnixListener::bind(&at.0).unwrap());
        std::fs::write(at.0.with_extension("sock.lock"), "").unwrap();
        assert!(at.0.exists());
        drop(at.first());
    }

    /// Without a usable folder the app starts – unchecked, never refused.
    #[cfg(unix)]
    #[test]
    fn an_unusable_folder_never_blocks_the_start() {
        let path = std::env::temp_dir().join("molecp-one-missing/i.sock");
        assert!(matches!(claim(&path, Request::Show, LONG), Start::Unchecked(_)));
    }

    #[test]
    fn another_program_is_never_ended() {
        // the parent of the test binary: cargo or a shell, never this program
        let parent = procs::parent_pid(procs::current_pid()).unwrap();
        assert!(!end_unresponsive(parent));
        assert!(procs::alive(parent));
    }
}
