//! MCP activity log (ADR 0040): the app is the only writer. The control socket reports the start and end of every
//! tool call (`logStart` / `logEnd`) plus what the app executed itself. Running calls and the last entries live in
//! memory for the live view whenever MCP access is on; changed entries are collected for the coalesced `mcp-log`
//! event. Only while "Write log files" is on (addendum 2026-11-30) finished calls are also appended to one JSON Lines
//! file per local day in the log folder (`mcp-YYYY-MM-DD.jsonl`, 0600). The pure part (what is
//! recorded, line format, retention) is `molecp_catalog::mcp_log`.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use molecp_catalog::mcp_log::{self as pure, Entry, Status};
use serde_json::Value;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A day file of the log folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayFile {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub bytes: u64,
}

#[derive(Debug, Default)]
struct State {
    /// Newest last; running calls are updated in place.
    recent: VecDeque<Entry>,
    /// Entries changed since the last [`McpLog::take_changes`].
    changed: Vec<Entry>,
    next: u64,
    /// Day of the last retention pass.
    rotated_on: String,
    /// Day whose file reached the size limit (marker written).
    full_day: Option<String>,
    /// Finished calls go to the day files ("Write log files", set by the latest [`McpLog::start`]). Off: the
    /// entries exist in memory only – the live view still shows them.
    files: bool,
}

type Hook = Box<dyn Fn() + Send + Sync>;

/// The log of one app run.
pub struct McpLog {
    dir: PathBuf,
    state: Mutex<State>,
    on_change: Mutex<Option<Hook>>,
}

impl std::fmt::Debug for McpLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpLog").field("dir", &self.dir).finish_non_exhaustive()
    }
}

impl McpLog {
    /// `dir` = the log folder (`EnginePaths::log_dir`). Today's file seeds the live view, so it survives a restart.
    pub fn new(dir: PathBuf) -> Self {
        // an assistant keeps its session number over an app restart (relay, ADR 0069): counting from 1 again gave new
        // calls the ids of today's older ones, and the Activity page replaced those (2026-12-22)
        let state = State {
            next: u64::try_from(molecp_platform::time::unix_millis()).unwrap_or_default(),
            ..State::default()
        };
        let log = Self {
            dir,
            state: Mutex::new(state),
            on_change: Mutex::new(None),
        };
        let today = Self::today();
        let entries = log.read_day(&today);
        let skip = entries.len().saturating_sub(pure::RECENT_ENTRIES);
        locked(&log.state).recent = entries.into_iter().skip(skip).collect();
        log
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Called (outside the lock) whenever entries changed – the app coalesces it into the `mcp-log` event.
    pub fn set_on_change(&self, hook: Hook) {
        *locked(&self.on_change) = Some(hook);
    }

    fn notify(&self) {
        if let Some(hook) = locked(&self.on_change).as_ref() {
            hook();
        }
    }

    fn today() -> String {
        molecp_platform::time::local_date(molecp_platform::time::unix_now())
    }

    fn path(&self, day: &str) -> PathBuf {
        self.dir.join(pure::day_file_name(day))
    }

    /// A new call (MCP access is on). `files` = "Write log files" with its retention in days (`None` = memory only):
    /// the retention is applied at the first call of a new day – also while files are off, so day files of an earlier
    /// period still expire. Returns the id the MCP process sends with its requests and its end.
    pub fn start(
        &self,
        files: Option<u32>,
        days: u32,
        client: Option<&str>,
        session: u32,
        tool: &str,
        arguments: &Value,
    ) -> String {
        let now = molecp_platform::time::unix_millis();
        let today = Self::today();
        let id = {
            let mut state = locked(&self.state);
            state.files = files.is_some();
            let days = files.unwrap_or(days);
            if state.rotated_on != today {
                state.rotated_on.clone_from(&today);
                self.remove_expired(&today, days);
            }
            self.sweep_unfinished(&mut state, now);
            state.next += 1;
            let id = format!("{session}-{}", state.next);
            let entry = Entry::start(
                id.clone(),
                now,
                client.unwrap_or_default().to_owned(),
                session,
                tool,
                arguments,
            );
            Self::remember(&mut state, entry);
            id
        };
        self.notify();
        id
    }

    /// Changes a running call (details the app saw while executing it). Unknown ids (log turned on mid-call, an old
    /// MCP process) are ignored.
    pub fn update(&self, id: &str, change: impl FnOnce(&mut Entry)) {
        let changed = {
            let mut state = locked(&self.state);
            let found = state.recent.iter_mut().rev().find(|e| e.id == id && e.is_running());
            match found {
                Some(entry) => {
                    change(entry);
                    let copy = entry.clone();
                    state.changed.push(copy);
                    true
                }
                None => false,
            }
        };
        if changed {
            self.notify();
        }
    }

    /// The end reported by the MCP process: the entry is finished and appended to its day file.
    pub fn end(&self, id: &str, error: Option<&str>, ms: u64, bytes: Option<u64>) {
        let finished = {
            let mut state = locked(&self.state);
            let Some(entry) = state.recent.iter_mut().rev().find(|e| e.id == id && e.is_running()) else {
                return;
            };
            entry.finish(error, ms, bytes);
            let copy = entry.clone();
            state.changed.push(copy.clone());
            self.append(&mut state, &copy);
            true
        };
        if finished {
            self.notify();
        }
    }

    /// Running and recent entries, oldest first (the live view).
    pub fn recent(&self) -> Vec<Entry> {
        locked(&self.state).recent.iter().cloned().collect()
    }

    /// A call runs or ended a moment ago – the tray's MCP badge (`molecp_catalog::mcp_log::busy`).
    pub fn busy(&self) -> bool {
        pure::busy(&locked(&self.state).recent, molecp_platform::time::unix_millis())
    }

    /// Entries changed since the last call (one per id, the latest state) – the payload of the live event.
    pub fn take_changes(&self) -> Vec<Entry> {
        let changed = std::mem::take(&mut locked(&self.state).changed);
        let mut latest: Vec<Entry> = Vec::new();
        for entry in changed {
            match latest.iter_mut().find(|e| e.id == entry.id) {
                Some(slot) => *slot = entry,
                None => latest.push(entry),
            }
        }
        latest
    }

    /// The day files, newest first.
    pub fn days(&self) -> Vec<DayFile> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut days: Vec<DayFile> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let day = pure::day_of_file(&name)?.to_owned();
                let bytes = e.metadata().ok().filter(std::fs::Metadata::is_file)?.len();
                Some(DayFile { day, bytes })
            })
            .collect();
        days.sort_by(|a, b| b.day.cmp(&a.day));
        days
    }

    /// Finished entries of a day, newest first: at most `limit` older than `before` (Unix ms; `None` = the newest).
    pub fn day(&self, day: &str, before: Option<i64>, limit: usize) -> Vec<Entry> {
        let mut entries = self.read_day(day);
        entries.reverse();
        entries
            .into_iter()
            .filter(|e| before.is_none_or(|b| e.time < b))
            .take(limit)
            .collect()
    }

    /// The entries of a day a filter shows, newest first (paged like [`Self::day`]) – the whole day is searched.
    pub fn filtered(&self, day: &str, filter: &pure::Filter, before: Option<i64>, limit: usize) -> Vec<Entry> {
        let mut entries = filter.apply(self.read_day(day));
        entries.reverse();
        entries
            .into_iter()
            .filter(|e| before.is_none_or(|b| e.time < b))
            .take(limit)
            .collect()
    }

    /// A day at a glance (ADR 0087).
    pub fn overview(&self, day: &str) -> pure::Overview {
        pure::overview(&self.read_day(day), |ms| {
            molecp_platform::time::local_hour(ms.div_euclid(1000))
        })
    }

    /// One entry: of the live view, else of the day file it was read from.
    pub fn find(&self, id: &str, day: Option<&str>) -> Option<Entry> {
        let live = locked(&self.state).recent.iter().find(|e| e.id == id).cloned();
        live.or_else(|| self.read_day(day?).into_iter().find(|e| e.id == id))
    }

    /// What the user did on the Activity page itself (undo of a change) – an entry of its own, never an edit of the
    /// assistant's.
    pub fn by_user(&self, tool: &str, target: &str, undoes: &str) {
        let now = molecp_platform::time::unix_millis();
        {
            let mut state = locked(&self.state);
            state.next += 1;
            let mut entry = Entry::by_user(format!("0-{}", state.next), now, tool, target);
            entry.detail(pure::UNDOES_DETAIL, undoes);
            Self::remember(&mut state, entry.clone());
            self.append(&mut state, &entry);
        }
        self.notify();
    }

    fn read_day(&self, day: &str) -> Vec<Entry> {
        if pure::civil_days(day).is_none() {
            return Vec::new();
        }
        let mut entries = std::fs::read_to_string(self.path(day))
            .map(|text| pure::decode(&text))
            .unwrap_or_default();
        // files of builds before 2026-12-22 repeat ids after an app restart
        let mut seen = std::collections::HashSet::new();
        for entry in &mut entries {
            if !seen.insert(entry.id.clone()) {
                entry.id = format!("{}@{}", entry.id, entry.time);
                seen.insert(entry.id.clone());
            }
        }
        entries
    }

    /// Deletes every day file and forgets the finished entries (running calls stay until they end).
    pub fn delete_all(&self) {
        {
            let mut state = locked(&self.state);
            for file in self.days() {
                let _ = std::fs::remove_file(self.path(&file.day));
            }
            state.recent.retain(Entry::is_running);
            state.full_day = None;
        }
        self.notify();
    }

    /// Applies the retention now (launch, setting changed).
    pub fn rotate(&self, days: u32) {
        let today = Self::today();
        let _state = locked(&self.state);
        self.remove_expired(&today, days);
    }

    fn remove_expired(&self, today: &str, days: u32) {
        for file in self.days() {
            if pure::expired(&pure::day_file_name(&file.day), today, days) {
                let _ = std::fs::remove_file(self.path(&file.day));
            }
        }
    }

    fn remember(state: &mut State, entry: Entry) {
        state.changed.push(entry.clone());
        state.recent.push_back(entry);
        // never drop a running call to make room
        while state.recent.len() > pure::RECENT_ENTRIES {
            match state.recent.iter().position(|e| !e.is_running()) {
                Some(index) => {
                    state.recent.remove(index);
                }
                None => break,
            }
        }
    }

    /// Calls without an end for [`pure::UNFINISHED_AFTER_MS`] (the MCP process ended) are written as `unfinished`.
    fn sweep_unfinished(&self, state: &mut State, now: i64) {
        let stale: Vec<Entry> = state
            .recent
            .iter_mut()
            .filter(|e| e.is_running() && now - e.time > pure::UNFINISHED_AFTER_MS)
            .map(|e| {
                e.set_status(Status::Unfinished);
                e.clone()
            })
            .collect();
        for entry in stale {
            state.changed.push(entry.clone());
            self.append(state, &entry);
        }
    }

    /// Appends one finished entry to the file of the day it started (only while files are on); stops at the size
    /// limit with one marker line.
    fn append(&self, state: &mut State, entry: &Entry) {
        if !state.files {
            return;
        }
        let day = molecp_platform::time::local_date(entry.time / 1000);
        if state.full_day.as_deref() == Some(day.as_str()) {
            return;
        }
        let path = self.path(&day);
        let line = pure::encode(entry);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        let Ok(mut file) = molecp_platform::fs::open_append(&path) else {
            return;
        };
        if size + u64::try_from(line.len()).unwrap_or(u64::MAX) + 1 > pure::MAX_DAY_BYTES {
            let _ = writeln!(file, "{}", pure::full_marker());
            state.full_day = Some(day);
            return;
        }
        let _ = writeln!(file, "{line}");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("molecp-mcplog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn records_calls_in_the_day_file() {
        let dir = temp("calls");
        let log = McpLog::new(dir.clone());
        let id = log.start(
            Some(7),
            7,
            Some("Claude Code"),
            42,
            "query",
            &json!({"server": "db1", "sql": "SELECT 1"}),
        );
        assert_eq!(log.recent().len(), 1);
        log.update(&id, |e| e.detail("database", "shop"));
        assert!(log.days().is_empty(), "running calls are only in memory");
        log.end(&id, None, 12, Some(30));
        log.end(&id, Some("late"), 99, None); // a second end is ignored
        let today = McpLog::today();
        let entries = log.day(&today, None, 10);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].status, Status::Ok);
        assert_eq!(entries[0].details.get("database").map(String::as_str), Some("shop"));
        assert_eq!(entries[0].request.as_deref(), Some("SELECT 1"));
        let changes = log.take_changes();
        assert_eq!(changes.len(), 1, "one change per id");
        assert_eq!(changes[0].status, Status::Ok);
        assert!(log.take_changes().is_empty());
        // a restart shows today's entries again
        assert_eq!(McpLog::new(dir.clone()).recent().len(), 1);
        log.delete_all();
        assert!(log.days().is_empty() && log.recent().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An assistant's session goes on over an app restart – its new calls must not get the ids of older ones.
    #[test]
    fn ids_stay_unique_over_an_app_restart() {
        let dir = temp("ids");
        let call = |log: &McpLog| log.start(Some(7), 7, Some("Claude"), 42, "query", &json!({}));
        let log = McpLog::new(dir.clone());
        let first = call(&log);
        log.end(&first, None, 1, None);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let log = McpLog::new(dir.clone());
        let second = call(&log);
        assert_ne!(first, second);
        log.end(&second, None, 1, None);
        // a file of a former build with a repeated id
        let path = log.path(&McpLog::today());
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace(&second, &first)).unwrap();
        let entries = log.day(&McpLog::today(), None, 10);
        assert_eq!(entries.len(), 2);
        assert_ne!(entries[0].id, entries[1].id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_log_files_calls_stay_in_memory() {
        let dir = temp("memory");
        let log = McpLog::new(dir.clone());
        let id = log.start(None, 7, Some("Cursor"), 7, "find_data", &json!({"query": "orders"}));
        log.end(&id, None, 3, Some(10));
        assert_eq!(log.recent().len(), 1, "the live view shows the call");
        assert_eq!(log.recent()[0].status, Status::Ok);
        assert!(log.days().is_empty(), "no day file while log files are off");
        // turned on: the next call is written
        let id = log.start(Some(7), 7, Some("Cursor"), 7, "find_data", &json!({"query": "plans"}));
        log.end(&id, None, 3, Some(10));
        assert_eq!(log.day(&McpLog::today(), None, 10).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retention_removes_old_day_files_only() {
        let dir = temp("rotate");
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["mcp-2000-01-01.jsonl", "tunnel-x.log", "mcp-notes.jsonl"] {
            std::fs::write(dir.join(name), "{}\n").unwrap();
        }
        let log = McpLog::new(dir.clone());
        log.rotate(7);
        assert!(!dir.join("mcp-2000-01-01.jsonl").exists());
        assert!(dir.join("tunnel-x.log").exists() && dir.join("mcp-notes.jsonl").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
