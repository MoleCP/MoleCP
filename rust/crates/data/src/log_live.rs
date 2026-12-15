//! Live view of a log in the Data tab (ADR 0062 addendum 2026-12-12): one thread per watched log asks the server
//! every few seconds for what was appended to the current file (`log_cmd::follow` over the Data tab's own session; an
//! SFTP-only login: `stat` + `read_from`) and feeds it to a [`LiveFeed`]; the window reads the rows with
//! [`LiveTails::poll`]. The thread ends on Stop, Disconnect, a failed request, the transfer limit, or when no window
//! asked for a minute (a closed or hidden Data window) – nothing keeps reading a log nobody looks at.
//! Rows stay in memory only; AI assistants never see this view.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use molecp_logs::live::{LiveFeed, LiveRow, Position, step};
use molecp_logs::parse::LineParser;
use molecp_logs::query::Query;
use molecp_ssh::log_cmd::{self, Followed};
use serde::Serialize;

use crate::access::RemoteFiles;
use crate::logs::{LogSource, Mode};

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Rows kept per live view.
pub const BUFFER_ROWS: usize = 5000;
/// Rows one poll of the window returns at most.
pub const POLL_ROWS: usize = 1000;
/// Bytes one request reads at most – more written in between is skipped (newest part kept, named in the view).
const MAX_READ: u64 = 4 * 1024 * 1024;
/// The first request shows the end of the file.
const BACK: u64 = 64 * 1024;
/// No window asked for this long: the view stops.
const IDLE: Duration = Duration::from_secs(60);
/// Time of one request.
const REQUEST_TIME: Duration = Duration::from_secs(30);

/// What a window shows of a live view.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePoll {
    pub running: bool,
    pub error: Option<String>,
    /// Why it stopped, or a passing remark ("file missing – waiting").
    pub note: Option<String>,
    pub rows: Vec<LiveRow>,
    /// The newest sequence number – the next poll's `after`.
    pub last: u64,
    /// Rows between `after` and the returned ones left the buffer.
    pub gap: bool,
    pub lines: u64,
    pub matched: u64,
    pub unparsed: u64,
    pub transferred: u64,
    pub skipped: u64,
    pub rotations: u32,
    pub mode: &'static str,
    pub interval: u64,
    /// The file followed – for a wildcard path the newest file it matched at the start.
    pub file: String,
}

struct State {
    feed: LiveFeed,
    running: bool,
    error: Option<String>,
    note: Option<String>,
    transferred: u64,
    skipped: u64,
    rotations: u32,
    position: Position,
    cut_next: bool,
}

struct Tail {
    stop: AtomicBool,
    asked: Mutex<Instant>,
    state: Mutex<State>,
    mode: Mode,
    interval: Duration,
    file: String,
}

/// What one live view reads.
#[derive(Debug, Clone)]
pub struct LiveRequest {
    pub source: LogSource,
    pub path: String,
    pub mode: Mode,
    pub parser: LineParser,
    pub query: Query,
    pub interval: Duration,
    pub transfer_cap: u64,
}

/// The running live views, by Data tab source id.
#[derive(Default)]
pub struct LiveTails {
    tails: Mutex<HashMap<String, Arc<Tail>>>,
}

impl std::fmt::Debug for LiveTails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveTails").finish_non_exhaustive()
    }
}

impl LiveTails {
    /// Starts (or restarts with new conditions) the live view `id`.
    pub fn start(&self, id: &str, remote: Arc<dyn RemoteFiles>, request: LiveRequest) -> Result<(), String> {
        self.stop(id);
        let tail = Arc::new(Tail {
            stop: AtomicBool::new(false),
            asked: Mutex::new(Instant::now()),
            state: Mutex::new(State {
                feed: LiveFeed::new(request.parser.clone(), request.query.clone(), BUFFER_ROWS),
                running: true,
                error: None,
                note: None,
                transferred: 0,
                skipped: 0,
                rotations: 0,
                position: Position::default(),
                cut_next: false,
            }),
            mode: request.mode,
            interval: request.interval,
            file: request.path.clone(),
        });
        locked(&self.tails).insert(id.to_owned(), tail.clone());
        std::thread::Builder::new()
            .name("log-live".into())
            .spawn(move || run(&tail, remote.as_ref(), &request))
            .map(|_| ())
            .map_err(|e| format!("The live view could not start: {e}"))
    }

    pub fn stop(&self, id: &str) {
        if let Some(tail) = locked(&self.tails).remove(id) {
            tail.stop.store(true, Ordering::SeqCst);
            let mut s = locked(&tail.state);
            if s.running {
                s.running = false;
                s.note.get_or_insert_with(|| "Stopped".into());
            }
        }
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = locked(&self.tails).keys().cloned().collect();
        for id in ids {
            self.stop(&id);
        }
    }

    /// Rows after `after` (a window's poll – also keeps the view alive). `None` = no live view for `id`.
    pub fn poll(&self, id: &str, after: u64) -> Option<LivePoll> {
        let tail = locked(&self.tails).get(id).cloned()?;
        *locked(&tail.asked) = Instant::now();
        let s = locked(&tail.state);
        let (rows, gap) = s.feed.after(after, POLL_ROWS);
        Some(LivePoll {
            running: s.running,
            error: s.error.clone(),
            note: s.note.clone(),
            rows,
            last: s.feed.last(),
            gap,
            lines: s.feed.lines,
            matched: s.feed.matched,
            unparsed: s.feed.unparsed,
            transferred: s.transferred,
            skipped: s.skipped,
            rotations: s.rotations,
            mode: tail.mode.as_str(),
            interval: tail.interval.as_secs(),
            file: tail.file.clone(),
        })
    }
}

fn run(tail: &Tail, remote: &dyn RemoteFiles, request: &LiveRequest) {
    loop {
        if tail.stop.load(Ordering::SeqCst) {
            return;
        }
        if locked(&tail.asked).elapsed() > IDLE {
            finish(tail, None, "Stopped – no window showed the live view for a minute");
            return;
        }
        if let Err(e) = round(tail, remote, request) {
            finish(tail, Some(e), "Stopped");
            return;
        }
        let cap_reached = locked(&tail.state).transferred >= request.transfer_cap;
        if cap_reached {
            let mb = request.transfer_cap >> 20;
            finish(
                tail,
                None,
                &format!("Stopped at the transfer limit of {mb} MB – Start again to go on"),
            );
            return;
        }
        let until = Instant::now() + request.interval;
        while Instant::now() < until {
            if tail.stop.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn finish(tail: &Tail, error: Option<String>, note: &str) {
    let mut s = locked(&tail.state);
    s.running = false;
    s.error = error;
    s.note = Some(note.to_owned());
}

/// What the server answered: the file (inode or none), its size and the bytes read from the asked start.
enum Answer {
    At {
        file: Option<String>,
        size: u64,
        data: Vec<u8>,
    },
    Missing,
}

fn fetch(remote: &dyn RemoteFiles, request: &LiveRequest, start: u64, max: u64) -> Result<Answer, String> {
    let key = request.source.session_key();
    if request.mode == Mode::Minimal {
        let size = match remote.stat(&key, &request.path) {
            Ok(listed) => listed.size.unwrap_or(0),
            Err(e) if e.to_ascii_lowercase().contains("no such file") => return Ok(Answer::Missing),
            Err(e) => return Err(e),
        };
        let mut data = Vec::new();
        if max > 0 && start < size {
            remote.read_from(&key, &request.path, start, &mut |chunk| {
                data.extend_from_slice(chunk);
                (data.len() as u64) < max
            })?;
            data.truncate(usize::try_from(max).unwrap_or(usize::MAX));
        }
        return Ok(Answer::At { file: None, size, data });
    }
    let script = log_cmd::follow(&request.path, start, max)?;
    let mut out = Vec::new();
    let limit = max.saturating_add(4096);
    let end = remote.run_stream(&key, &script.command, &script.stdin, REQUEST_TIME, &mut |chunk| {
        out.extend_from_slice(chunk);
        (out.len() as u64) < limit
    })?;
    if out.is_empty() {
        let line = end.stderr.lines().map(str::trim).rfind(|l| !l.is_empty());
        return Err(line.map_or_else(
            || format!("The server answered nothing (code {})", end.code),
            str::to_owned,
        ));
    }
    match log_cmd::parse_follow(&out)? {
        Followed::Missing => Ok(Answer::Missing),
        Followed::Unreadable => Err(format!(
            "{} cannot be read with this login (e.g. the group adm) – MoleCP never uses sudo",
            request.path
        )),
        Followed::At { file, size, data } => Ok(Answer::At {
            file: Some(file),
            size,
            data: data.to_vec(),
        }),
    }
}

/// One request (two when the position must move first: the first view, a replaced file, too much written).
fn round(tail: &Tail, remote: &dyn RemoteFiles, request: &LiveRequest) -> Result<(), String> {
    for _ in 0..2 {
        let (position, cut) = {
            let s = locked(&tail.state);
            (s.position.clone(), s.cut_next)
        };
        let start = position.offset.unwrap_or(0);
        let max = if position.offset.is_some() { MAX_READ } else { 0 };
        let (file, size, data) = match fetch(remote, request, start, max)? {
            Answer::Missing => {
                locked(&tail.state).note = Some("The file is missing (being rotated?) – waiting for it".into());
                return Ok(());
            }
            Answer::At { file, size, data } => (file, size, data),
        };
        let next = step(&position, size, file.as_deref(), MAX_READ, BACK);
        let mut s = locked(&tail.state);
        s.note = None;
        if position.offset.is_some() && !next.rotated && next.skipped == 0 && next.start == start {
            s.feed.feed(&data, cut);
            s.cut_next = false;
            s.transferred += data.len() as u64;
            s.position = Position {
                offset: Some(start + data.len() as u64),
                file,
            };
            return Ok(());
        }
        // the answer was read from the wrong place – move and ask again
        if next.rotated {
            s.feed.reset();
            s.rotations += 1;
        }
        s.skipped += next.skipped;
        s.transferred += data.len() as u64;
        s.cut_next = next.cut_first;
        s.position = Position {
            offset: Some(next.start),
            file,
        };
    }
    Ok(())
}
