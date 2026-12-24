//! Log modules (ADR 0062): the log sources of the connections, sessions over the app's file sessions (shared session
//! master – no own login), the server mode per access, runs with limits, and the catalog files
//! (`catalog/logs-<connection id>@<module>.json`, structure only).
//!
//! Modes, chosen by a probe when a source is accessed:
//! - **full** – the server has jq ≥ 1.6: the fixed jq program (`molecp_logs::jq`) evaluates on the server, only the
//!   result travels;
//! - **reduced** – no jq: `grep -F` words that every match must contain, compressed with `gzip -1`; the exact check runs
//!   here (`molecp_logs::eval`);
//! - **minimal** – no shell (SFTP-only account): the newest part of the current file is read over SFTP and evaluated
//!   here; no complete evaluation.
//!
//! `table` logs are SQL on a database module (the Data tab / MCP query path), not this runner.
//! Nothing here writes a log line or value to disk; the catalog keeps field names, kinds and file times.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use molecp_catalog::ai_access::{Reach, Resource, Target, TargetKind};
use molecp_core::connections::{LogModule, ModuleKind};
use molecp_core::log_format::{LogFormat, is_pattern, name_matches};
use molecp_core::models::AiAccess;
use molecp_engine::settings::Settings;
use molecp_logs::catalog::{FileInfo, LogCatalog};
use molecp_logs::eval::{Evaluator, Mode as EvalMode, Outcome, Request};
use molecp_logs::parse::LineParser;
use molecp_logs::query::prefilter;
use molecp_ssh::log_cmd::{self, GrepStep, LogFile, Probe, RunLimits};

use std::sync::Arc;

use molecp_logs::tools as log_tools;
use serde::Serialize;
use serde_json::Value;

use crate::access::{RemoteFiles, TunnelInfo};
use crate::ai_requests::Asker;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lines a sample reads from the start / end of the current file.
const SAMPLE_HEAD: u32 = 20;
const SAMPLE_TAIL: u32 = 300;
const SAMPLE_BYTES: u64 = 512 * 1024;
/// Rotated files one run reads at most.
const MAX_FILES: usize = 60;
/// Output of the small commands (probe, list).
const SMALL_OUTPUT: u64 = 256 * 1024;
/// Time of the small commands.
const SMALL_TIME: Duration = Duration::from_secs(60);

/// One log source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSource {
    /// `log:<connection>/<module>`.
    pub id: String,
    pub connection: String,
    pub connection_id: String,
    /// Server id of the connection (`None`: a connection without SSH – only `table` logs).
    pub server: Option<String>,
    pub module: LogModule,
    pub ai: AiAccess,
    /// Ticked for Connect.
    pub connect: bool,
}

impl LogSource {
    pub fn title(&self) -> String {
        format!("{} · {}", self.connection, self.module.name)
    }

    /// The file session key (one per source – the connection's own login; the editor's preview has an id of its own,
    /// so a preview never counts as access for AI assistants).
    pub fn session_key(&self) -> String {
        format!("session-{}", self.id)
    }

    fn target(&self, open: bool) -> Target {
        Target {
            key: self.id.clone(),
            connection: self.connection.clone(),
            kind: TargetKind::Logs,
            title: self.title(),
            detail: "Server log, evaluated on the server".into(),
            reach: if open { Reach::Open } else { Reach::Closed },
            resource: Some(Resource::Logs(self.id.clone())),
            warning: (!self.connect).then(|| crate::files::NOT_IN_CONNECT.to_owned()),
            note: self
                .module
                .mask_ips
                .then(|| "IP addresses are masked in the answers.".to_owned()),
        }
    }
}

/// Every `logs` module (also `ai: off` ones – the Data tab reads them; MCP filters by `ai`).
pub fn sources(app: &dyn TunnelInfo) -> Vec<LogSource> {
    let catalog = app.servers();
    let settings = app.settings();
    let mut list = Vec::new();
    for c in &catalog.file.connections {
        let server = catalog.server(c.name());
        for m in &c.modules {
            let ModuleKind::Logs(module) = &m.kind else { continue };
            if server.is_some_and(|s| settings.module_off(&s.id, &m.kind.device_key())) {
                continue;
            }
            list.push(LogSource {
                id: format!("log:{}/{}", c.name(), module.name),
                connection: c.name().to_owned(),
                connection_id: c.id.clone(),
                server: server.map(|s| s.id.clone()),
                module: module.clone(),
                ai: module.ai,
                connect: server.is_some_and(|s| settings.connect_servers.contains(&s.id)),
            });
        }
    }
    list
}

pub fn find(app: &dyn TunnelInfo, id: &str) -> Option<LogSource> {
    sources(app).into_iter().find(|s| s.id == id)
}

/// The limits of one source: the general settings, the module's overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub transfer_bytes: u64,
    pub seconds: u32,
    pub rows: usize,
    pub answer_bytes: usize,
    pub grid_rows: usize,
}

pub fn limits(settings: &Settings, module: &LogModule) -> Limits {
    let mb = u64::from(module.max_transfer_mb.unwrap_or(settings.log_max_transfer_mb).max(1));
    Limits {
        transfer_bytes: mb * 1024 * 1024,
        seconds: module.max_seconds.unwrap_or(settings.log_max_seconds).clamp(5, 3600),
        rows: usize::try_from(module.max_rows.unwrap_or(settings.log_max_rows).clamp(1, 10_000)).unwrap_or(200),
        answer_bytes: usize::try_from(settings.log_max_answer_kb.clamp(16, 4096)).unwrap_or(256) * 1024,
        grid_rows: usize::try_from(settings.log_max_grid_rows.clamp(100, 50_000)).unwrap_or(50_000),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Full,
    Reduced,
    Minimal,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Reduced => "reduced",
            Self::Minimal => "minimal",
        }
    }

    /// For answers and the UI badge.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Full => "evaluated on the server (jq)",
            Self::Reduced => "no jq on the server – prefiltered there, evaluated on this computer",
            Self::Minimal => "SFTP only – the newest part of the current file, evaluated on this computer",
        }
    }
}

#[derive(Debug)]
struct Session {
    mode: Mode,
    probe: Probe,
    parser: Option<LineParser>,
}

/// What one run did besides its outcome.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunReport {
    pub outcome: Outcome,
    pub mode: Option<Mode>,
    pub files: Vec<String>,
    /// Bytes that came to this computer.
    pub transferred: u64,
    /// Limits that were reached ("time limit of 300 s", "transfer limit of 200 MB", …) – always named in answers.
    pub limits_reached: Vec<String>,
    /// Only the newest part was read (minimal mode).
    pub partial: bool,
}

/// The log runner: sessions per source, catalog files.
pub struct Logs {
    cache_dir: PathBuf,
    sessions: Mutex<HashMap<String, Session>>,
}

impl std::fmt::Debug for Logs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Logs")
            .field("cache_dir", &self.cache_dir)
            .finish_non_exhaustive()
    }
}

fn file_part(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '@'
            }
        })
        .collect()
}

/// A stderr text of a run as an error for the user (permission problems named with the next step).
fn explain(stderr: &str) -> Option<String> {
    let line = stderr
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with(log_cmd::NOTE))?;
    if line.contains("Permission denied") {
        return Some(format!(
            "{line} – the login needs read access to the log (e.g. the group adm); MoleCP never uses sudo"
        ));
    }
    Some(line.to_owned())
}

impl Logs {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            cache_dir,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    fn catalog_path(&self, source: &LogSource) -> PathBuf {
        self.cache_dir.join(format!(
            "logs-{}@{}.json",
            file_part(&source.connection_id),
            file_part(&source.module.name)
        ))
    }

    /// The stored structure (`None` = never read).
    pub fn catalog(&self, source: &LogSource) -> Option<LogCatalog> {
        std::fs::read_to_string(self.catalog_path(source))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
    }

    fn save_catalog(&self, source: &LogSource, catalog: &LogCatalog) -> Result<(), String> {
        let text = serde_json::to_string_pretty(catalog).map_err(|e| e.to_string())?;
        molecp_platform::fs::write_private(&self.catalog_path(source), text.as_bytes())
            .map_err(|e| format!("Could not save the catalog: {e}"))
    }

    pub fn remove_catalog(&self, source: &LogSource) {
        let _ = std::fs::remove_file(self.catalog_path(source));
    }

    pub fn is_open(&self, files: &dyn RemoteFiles, source: &LogSource) -> bool {
        locked(&self.sessions).contains_key(&source.id) && files.is_open(&source.session_key())
    }

    pub fn mode(&self, source: &LogSource) -> Option<Mode> {
        locked(&self.sessions).get(&source.id).map(|s| s.mode)
    }

    /// Ends the access (the file session; the master stays while others use it).
    pub fn close(&self, files: &dyn RemoteFiles, source: &LogSource) {
        locked(&self.sessions).remove(&source.id);
        files.close(&source.session_key());
    }

    /// Logs in (only after the user's click or approval) and probes the server; returns the mode.
    pub fn open(&self, files: &dyn RemoteFiles, source: &LogSource) -> Result<Mode, String> {
        if let Some(mode) = self.mode(source)
            && files.is_open(&source.session_key())
        {
            return Ok(mode);
        }
        let server = source
            .server
            .as_deref()
            .ok_or("This log is a database table – it is read with SQL")?;
        if source.module.format == LogFormat::Table {
            return Err("This log is a database table – it is read with SQL".into());
        }
        let key = source.session_key();
        files.open(&key, server, "", false, true)?;
        let probe = log_cmd::probe().and_then(|s| Self::small(files, &key, &s));
        let (mode, probe) = match probe {
            Ok(out) if log_cmd::parse_probe(&out).shell => {
                let probe = log_cmd::parse_probe(&out);
                let full = probe.jq.as_deref().is_some_and(molecp_logs::jq::version_ok);
                (if full { Mode::Full } else { Mode::Reduced }, probe)
            }
            Err(e) if !molecp_ssh::ssh_output::shell_refused(&e) => {
                files.close(&key);
                return Err(e);
            }
            // no shell: refused with a message, or an SFTP-only login that ran no command at all
            _ => {
                files.close(&key);
                files.open(&key, server, "", false, false)?;
                (Mode::Minimal, Probe::default())
            }
        };
        locked(&self.sessions).insert(
            source.id.clone(),
            Session {
                mode,
                probe,
                parser: None,
            },
        );
        Ok(mode)
    }

    /// A small command's stdout (probe, list, sample) or its error.
    fn small(files: &dyn RemoteFiles, key: &str, script: &log_cmd::Script) -> Result<String, String> {
        let mut out = Vec::new();
        let end = files.run_stream(key, &script.command, &script.stdin, SMALL_TIME, &mut |chunk| {
            out.extend_from_slice(chunk);
            u64::try_from(out.len()).unwrap_or(u64::MAX) < SMALL_OUTPUT && !crate::cancel::requested()
        })?;
        stopped()?;
        if end.code != 0 && out.is_empty() {
            return Err(explain(&end.stderr).unwrap_or_else(|| format!("The command ended with code {}", end.code)));
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    pub(crate) fn path(source: &LogSource) -> Result<&str, String> {
        source
            .module
            .path
            .as_deref()
            .ok_or_else(|| "The log module has no file".to_owned())
    }

    /// The log file – every file a wildcard name matches – and its rotated siblings, oldest first.
    pub fn list(&self, files: &dyn RemoteFiles, source: &LogSource) -> Result<Vec<LogFile>, String> {
        let path = Self::path(source)?;
        let key = source.session_key();
        if self.mode(source) == Some(Mode::Minimal) {
            let (dir, base) = path.rsplit_once('/').ok_or("The log path needs a folder")?;
            let siblings = format!("{base}*");
            let wanted = if source.module.rotated { &siblings } else { base };
            let mut list: Vec<LogFile> = files
                .list(&key, if dir.is_empty() { "/" } else { dir })?
                .into_iter()
                .filter(|l| name_matches(wanted, &l.name))
                .map(|l| LogFile {
                    path: format!("{dir}/{}", l.name),
                    size: l.size.unwrap_or(0),
                    modified: l.modified.unwrap_or(0),
                })
                .collect();
            log_cmd::sort_newest_last(&mut list);
            return Ok(list);
        }
        let out = Self::small(files, &key, &log_cmd::list_files(path, source.module.rotated)?)?;
        let (list, unreadable) = log_cmd::parse_files(&out, path);
        if unreadable {
            return Err(format!(
                "{path}: Permission denied – the login needs read access to the log (e.g. the group adm); MoleCP never \
                 uses sudo"
            ));
        }
        if list.is_empty() {
            return Err(if is_pattern(path) {
                format!("No file matches {path}")
            } else {
                format!("{path} was not found")
            });
        }
        Ok(list)
    }

    /// The one file a sample, the editor's preview and the live view read: the module's file, for a wildcard name
    /// the newest file it matches itself (not a rotated copy, not `.gz`).
    pub fn current(&self, files: &dyn RemoteFiles, source: &LogSource) -> Result<String, String> {
        let path = Self::path(source)?;
        if !is_pattern(path) {
            return Ok(path.to_owned());
        }
        let base = path.rsplit('/').next().unwrap_or(path);
        let list = self.list(files, source)?;
        list.iter()
            .rev()
            .find(|f| !f.compressed() && name_matches(base, f.path.rsplit('/').next().unwrap_or_default()))
            .or_else(|| list.last())
            .map(|f| f.path.clone())
            .ok_or_else(|| format!("No file matches {path}"))
    }

    /// Head and tail lines of the current file.
    pub fn sample(&self, files: &dyn RemoteFiles, source: &LogSource) -> Result<(Vec<String>, Vec<String>), String> {
        let current = self.current(files, source)?;
        let path = current.as_str();
        let key = source.session_key();
        if self.mode(source) == Some(Mode::Minimal) {
            let mut head = Vec::new();
            files.read_from(&key, path, 0, &mut |chunk| {
                head.extend_from_slice(chunk);
                head.len() < 64 * 1024
            })?;
            let size = files.stat(&key, path)?.size.unwrap_or(0);
            let mut tail = Vec::new();
            files.read_from(&key, path, size.saturating_sub(SAMPLE_BYTES / 2), &mut |chunk| {
                tail.extend_from_slice(chunk);
                true
            })?;
            let head = whole_lines(&head, false, true);
            let tail = whole_lines(&tail, size > SAMPLE_BYTES / 2, false);
            return Ok((head.into_iter().take(SAMPLE_HEAD as usize).collect(), tail));
        }
        let out = Self::small(
            files,
            &key,
            &log_cmd::sample(path, SAMPLE_HEAD, SAMPLE_TAIL, SAMPLE_BYTES)?,
        )?;
        Ok(log_cmd::split_sample(
            &out,
            u64::try_from(out.len()).unwrap_or(u64::MAX) >= SAMPLE_BYTES,
        ))
    }

    /// The parser of a source (csv header and time layout from a sample, kept for the session).
    pub(crate) fn parser(&self, files: &dyn RemoteFiles, source: &LogSource) -> Result<LineParser, String> {
        if let Some(p) = locked(&self.sessions).get(&source.id).and_then(|s| s.parser.clone()) {
            return Ok(p);
        }
        let (head, tail) = self.sample(files, source)?;
        let parser = parser_of(&source.module, &head, &tail)?;
        if let Some(s) = locked(&self.sessions).get_mut(&source.id) {
            s.parser = Some(parser.clone());
        }
        Ok(parser)
    }

    /// Reads the structure (sample + file list) and stores it in the Data Catalog.
    pub fn refresh_catalog(&self, files: &dyn RemoteFiles, source: &LogSource) -> Result<LogCatalog, String> {
        let mode = self.open(files, source)?;
        if let Some(s) = locked(&self.sessions).get_mut(&source.id) {
            s.parser = None;
        }
        let (head, tail) = self.sample(files, source)?;
        let parser = parser_of(&source.module, &head, &tail)?;
        let lines: Vec<&str> = head.iter().chain(&tail).map(String::as_str).collect();
        let mut catalog = molecp_logs::catalog::of_sample(&parser, &lines);
        let first = head.iter().find_map(|l| time_of(&parser, l));
        let last = tail.iter().rev().find_map(|l| time_of(&parser, l));
        catalog.files = self
            .list(files, source)?
            .into_iter()
            .map(|f| FileInfo {
                compressed: f.compressed(),
                first: None,
                last: None,
                size: f.size,
                path: f.path,
            })
            .collect();
        if let Some(current) = catalog.files.last_mut() {
            current.first = first;
            current.last = last;
        }
        mode.as_str().clone_into(&mut catalog.mode);
        catalog.updated = u64::try_from(molecp_platform::time::unix_now()).unwrap_or(0);
        if let Some(s) = locked(&self.sessions).get_mut(&source.id) {
            s.parser = Some(parser);
        }
        self.save_catalog(source, &catalog)?;
        Ok(catalog)
    }

    /// One evaluation (rows or groups) over the files the time window needs.
    pub fn run(
        &self,
        files: &dyn RemoteFiles,
        source: &LogSource,
        request: &Request,
        limits: &Limits,
    ) -> Result<RunReport, String> {
        let mode = self.open(files, source)?;
        let parser = self.parser(files, source)?;
        let list = self.list(files, source)?;
        // several logs one after another: the newest rows are chosen by time
        let merged;
        let request = match &request.mode {
            EvalMode::Rows { limit, fields, .. } if Self::path(source).is_ok_and(is_pattern) => {
                merged = Request {
                    query: request.query.clone(),
                    mode: EvalMode::Rows {
                        limit: *limit,
                        fields: fields.clone(),
                        by_time: true,
                    },
                };
                &merged
            }
            _ => request,
        };
        let from = request.query.from.map(|ms| ms.div_euclid(1000));
        let chosen = log_cmd::choose_files(&list, from, MAX_FILES);
        let mut report = RunReport {
            mode: Some(mode),
            files: chosen.iter().map(|f| f.path.clone()).collect(),
            ..RunReport::default()
        };
        if list.len() > chosen.len() && from.is_none() {
            report
                .limits_reached
                .push(format!("only the newest {MAX_FILES} files were read"));
        }
        let key = source.session_key();
        let run_limits = RunLimits {
            seconds: limits.seconds,
            max_bytes: limits.transfer_bytes,
        };
        let local_time = Duration::from_secs(u64::from(limits.seconds) + 30);
        match mode {
            Mode::Full => {
                let params = molecp_logs::jq::params(&parser, request).to_string();
                let script = log_cmd::jq_run(&report.files, &params, molecp_logs::jq::PROGRAM, run_limits)?;
                let mut out = Vec::new();
                let end = files.run_stream(&key, &script.command, &script.stdin, local_time, &mut |chunk| {
                    out.extend_from_slice(chunk);
                    !crate::cancel::requested()
                })?;
                stopped()?;
                report.transferred = out.len() as u64;
                let text = String::from_utf8_lossy(&out);
                note_end(&mut report, &end.stderr, end.timed_out, limits);
                if text.trim().is_empty() {
                    return Err(explain(&end.stderr).unwrap_or_else(|| "jq returned nothing".into()));
                }
                report.outcome = serde_json::from_str(text.trim()).map_err(|_| {
                    if out.len() as u64 >= limits.transfer_bytes {
                        format!(
                            "The answer is larger than the transfer limit of {} MB",
                            limits.transfer_bytes >> 20
                        )
                    } else {
                        explain(&end.stderr).unwrap_or_else(|| "jq returned an unreadable answer".into())
                    }
                })?;
            }
            Mode::Reduced => {
                let gzip = locked(&self.sessions).get(&source.id).is_some_and(|s| s.probe.gzip);
                let steps: Vec<GrepStep> = prefilter(&request.query)
                    .into_iter()
                    .map(|s| GrepStep {
                        words: s.words,
                        ignore_case: s.ignore_case,
                    })
                    .collect();
                let script = log_cmd::grep_run(&report.files, &steps, gzip, run_limits)?;
                let mut raw = Vec::new();
                let end = files.run_stream(&key, &script.command, &script.stdin, local_time, &mut |chunk| {
                    raw.extend_from_slice(chunk);
                    (raw.len() as u64) < limits.transfer_bytes && !crate::cancel::requested()
                })?;
                stopped()?;
                report.transferred = raw.len() as u64;
                note_end(&mut report, &end.stderr, end.timed_out, limits);
                if raw.len() as u64 >= limits.transfer_bytes {
                    report
                        .limits_reached
                        .push(format!("transfer limit of {} MB", limits.transfer_bytes >> 20));
                }
                let text = if gzip { gunzip(&raw) } else { raw };
                if text.is_empty()
                    && end.code != 0
                    && let Some(e) = explain(&end.stderr)
                {
                    return Err(e);
                }
                let cut = !text.ends_with(b"\n");
                report.outcome = evaluate(&parser, request, &whole_lines(&text, false, !cut));
            }
            Mode::Minimal => {
                // never a `.gz` (read as text) – it can carry the newest time when it was copied or touched
                let current = list
                    .iter()
                    .rev()
                    .find(|f| !f.compressed())
                    .ok_or("The log file was not found")?;
                let start = current.size.saturating_sub(limits.transfer_bytes);
                let mut raw = Vec::new();
                files.read_from(&key, &current.path, start, &mut |chunk| {
                    raw.extend_from_slice(chunk);
                    (raw.len() as u64) < limits.transfer_bytes && !crate::cancel::requested()
                })?;
                stopped()?;
                report.transferred = raw.len() as u64;
                report.files = vec![current.path.clone()];
                report.partial = start > 0 || list.len() > 1;
                if start > 0 {
                    report.limits_reached.push(format!(
                        "transfer limit of {} MB (newest part only)",
                        limits.transfer_bytes >> 20
                    ));
                }
                report.outcome = evaluate(&parser, request, &whole_lines(&raw, start > 0, true));
            }
        }
        Ok(report)
    }
}

/// Files "Detect Logs…" samples at most.
const DETECT_FILES: usize = 24;

/// `access.log.1`, `syslog.2.gz`: a rotated copy of a file the module reads with `rotated` anyway. Case-sensitive like
/// the reader's `case "$f" in *.gz)`.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn is_rotated_copy(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.strip_suffix(".gz").unwrap_or(name);
    name.rsplit_once('.')
        .is_some_and(|(_, last)| !last.is_empty() && last.chars().all(|c| c.is_ascii_digit()))
        || path.ends_with(".gz")
}

/// Rotated copies of `path` among `copies` (`<path>.1`, `<path>.2.gz`, … – as `is_rotated_copy` sees them).
fn rotated_copies(path: &str, copies: &[String]) -> u32 {
    let prefix = format!("{path}.");
    u32::try_from(copies.iter().filter(|c| c.starts_with(&prefix)).count()).unwrap_or(u32::MAX)
}

/// One file "Detect Logs…" found: size and time when listed, the best preset when a few lines fit one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    pub path: String,
    pub size: Option<u64>,
    /// Unix seconds.
    pub modified: Option<i64>,
    pub preset: Option<&'static str>,
    pub label: Option<&'static str>,
    pub percent: u8,
    /// Not readable with this login (and why).
    pub error: Option<String>,
    /// Rotated copies next to it (`access.log.1`, `access.log.2.gz`, …) – read too when the module keeps `rotated`.
    pub rotated: u32,
}

/// Lines the editor's preview shows (the newest ones) and their length.
const PREVIEW_LINES: usize = 12;
const PREVIEW_CHARS: usize = 600;

/// One line of the editor's preview: the text and what the draft's settings read from it (`None` = not read).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLine {
    pub line: String,
    pub fields: Option<serde_json::Map<String, Value>>,
    /// RFC 3339 time of the line.
    pub time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub mode: &'static str,
    pub time_field: Option<String>,
    pub parsed_percent: u8,
    pub fields: Vec<molecp_logs::catalog::FieldInfo>,
    pub lines: Vec<PreviewLine>,
}

/// The log tools of the control socket (ADR 0062): access with the user's approval, then runs through [`Logs`].
pub struct LogAccess {
    app: Arc<dyn TunnelInfo>,
    remote: Arc<dyn RemoteFiles>,
    pub logs: Arc<Logs>,
    /// Live views of the Data tab.
    live: crate::log_live::LiveTails,
    /// The editor's sessions for "Detect Logs…" / "Add Logs from Server…" / "Preview" per connection (user
    /// 2026-12-15: each click logged in again – a security key asked for a touch every time). Kept while the user
    /// sets up logs, ended after [`SETUP_IDLE`] without a click or when the editor closes ([`LogAccess::setup_end`]).
    setup: Arc<Mutex<HashMap<String, (LogSource, Instant)>>>,
    /// One editor run at a time – detection and preview of one connection share its session.
    setup_run: Mutex<()>,
    /// Called when an access starts or ends (Connect and the menu bar show it – ADR 0066).
    on_change: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// How long the editor's log session stays open without a click.
const SETUP_IDLE: Duration = Duration::from_secs(5 * 60);

impl std::fmt::Debug for LogAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogAccess").finish_non_exhaustive()
    }
}

/// What a tool call did (for the activity log).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallDetail {
    pub source: Option<String>,
    pub mode: Option<String>,
    pub files: usize,
    pub transferred: u64,
}

impl LogAccess {
    pub fn new(app: Arc<dyn TunnelInfo>, remote: Arc<dyn RemoteFiles>, logs: Arc<Logs>) -> Self {
        Self {
            app,
            remote,
            logs,
            live: crate::log_live::LiveTails::default(),
            setup: Arc::new(Mutex::new(HashMap::new())),
            setup_run: Mutex::new(()),
            on_change: Mutex::new(None),
        }
    }

    /// The editor's source of `connection` (one session for detection and every preview); `module` = what it reads.
    fn setup_source(&self, connection: &str, module: LogModule) -> Result<LogSource, String> {
        let catalog = self.app.servers();
        let server = catalog
            .server(connection)
            .ok_or_else(|| format!("Save the connection {connection} first – reading the server logs in with it"))?;
        Ok(LogSource {
            id: format!("log-setup:{connection}"),
            connection: connection.to_owned(),
            connection_id: String::new(),
            server: Some(server.id.clone()),
            ai: AiAccess::Off,
            connect: false,
            module,
        })
    }

    /// Notes a use of the editor's session and starts the janitor that ends it after [`SETUP_IDLE`].
    fn setup_touch(&self, source: &LogSource) {
        let first = {
            let mut setup = locked(&self.setup);
            let first = setup.is_empty();
            setup.insert(source.connection.clone(), (source.clone(), Instant::now()));
            first
        };
        if !first {
            return;
        }
        let (setup, logs, remote) = (self.setup.clone(), self.logs.clone(), self.remote.clone());
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(20));
                let idle: Vec<LogSource> = {
                    let mut list = locked(&setup);
                    let idle: Vec<LogSource> = list
                        .values()
                        .filter(|(_, used)| used.elapsed() >= SETUP_IDLE)
                        .map(|(s, _)| s.clone())
                        .collect();
                    for s in &idle {
                        list.remove(&s.connection);
                    }
                    idle
                };
                for s in &idle {
                    logs.close(remote.as_ref(), s);
                }
                if locked(&setup).is_empty() {
                    return;
                }
            }
        });
    }

    /// The editor closed or moved to another connection: its log session ends now (`None` = all of them).
    pub fn setup_end(&self, connection: Option<&str>) {
        let ended: Vec<LogSource> = {
            let mut setup = locked(&self.setup);
            let keys: Vec<String> = setup
                .keys()
                .filter(|k| connection.is_none_or(|c| c == k.as_str()))
                .cloned()
                .collect();
            keys.iter().filter_map(|k| setup.remove(k)).map(|(s, _)| s).collect()
        };
        for s in &ended {
            self.logs.close(self.remote.as_ref(), s);
        }
    }

    pub fn set_on_change(&self, hook: Box<dyn Fn() + Send + Sync>) {
        *locked(&self.on_change) = Some(hook);
    }

    fn changed(&self) {
        if let Some(hook) = locked(&self.on_change).as_ref() {
            hook();
        }
    }

    /// Every log source (Sources page, Data tab).
    pub fn sources(&self) -> Vec<LogSource> {
        sources(self.app.as_ref())
    }

    pub fn source_by_id(&self, id: &str) -> Result<LogSource, String> {
        find(self.app.as_ref(), id).ok_or_else(|| format!("Unknown log source {id}"))
    }

    pub fn is_open(&self, source: &LogSource) -> bool {
        self.logs.is_open(self.remote.as_ref(), source)
    }

    /// The user's click "Access" / "Refresh": logs in, probes and stores the structure.
    pub fn refresh(&self, source: &LogSource) -> Result<LogCatalog, String> {
        let result = self.logs.refresh_catalog(self.remote.as_ref(), source);
        self.changed();
        result
    }

    /// The Data tab's view of a source: a session of its own (`log-data:…`), so reading a log in the Data tab never
    /// counts as access for AI assistants (that needs their own approval).
    fn data_source(&self, id: &str) -> Result<LogSource, String> {
        let mut source = self.source_by_id(id)?;
        source.id = format!("log-data:{}", &source.id["log:".len()..]);
        Ok(source)
    }

    /// The Data tab's session is open.
    pub fn data_is_open(&self, id: &str) -> bool {
        self.data_source(id)
            .is_ok_and(|s| self.logs.is_open(self.remote.as_ref(), &s))
    }

    /// The Data tab's mode while its session is open.
    pub fn data_mode(&self, id: &str) -> Option<Mode> {
        self.data_source(id).ok().and_then(|s| self.logs.mode(&s))
    }

    /// The Data tab's "Connect": logs in and probes the server.
    pub fn data_open(&self, id: &str) -> Result<Mode, String> {
        let source = self.data_source(id)?;
        self.logs.open(self.remote.as_ref(), &source)
    }

    /// The Data tab's Reload of the field list (the user's click, or its Connect): reads the structure over the Data
    /// tab's own session and stores it where the Data Catalog reads it – never counts as access for AI assistants.
    pub fn data_refresh(&self, id: &str) -> Result<LogCatalog, String> {
        let source = self.data_source(id)?;
        if !source.module.format.is_file() {
            return Err("A log table has no field list here – open its database module".into());
        }
        let result = self.logs.refresh_catalog(self.remote.as_ref(), &source);
        self.changed();
        result
    }

    pub fn data_close(&self, id: &str) {
        self.live.stop(id);
        if let Ok(source) = self.data_source(id) {
            self.logs.close(self.remote.as_ref(), &source);
        }
    }

    /// One Data tab request – `search_logs` / `aggregate_logs` arguments (one checked request format for both).
    /// Rows up to the Data tab's row limit; the module's transfer and time limits apply.
    pub fn data_run(&self, id: &str, kind: &str, arguments: &Value) -> Result<(Request, RunReport), String> {
        let source = self.data_source(id)?;
        if source.module.format == LogFormat::Table {
            return Err("This log is a database table – open its database module".into());
        }
        let settings = self.app.settings();
        let lim = limits(&settings, &source.module);
        let now = molecp_platform::time::unix_now() * 1000;
        let request = log_tools::request(kind, arguments, now, lim.grid_rows)?;
        let report = self.logs.run(self.remote.as_ref(), &source, &request, &lim)?;
        Ok((request, report))
    }

    /// The Data tab's "Live" (the user's click; ADR 0062 addendum): follows the current file over the Data tab's
    /// session with the conditions / text of `search_logs` (no time window). `interval` 1–30 s (default 2).
    pub fn live_start(&self, id: &str, arguments: &Value) -> Result<crate::log_live::LivePoll, String> {
        let source = self.data_source(id)?;
        if !source.module.format.is_file() {
            return Err("A log table has no live view – it is read with SQL".into());
        }
        if !self.logs.is_open(self.remote.as_ref(), &source) {
            return Err("Connect first".into());
        }
        let mode = self.logs.mode(&source).ok_or("Connect first")?;
        // a wildcard name: the live view follows the newest matching file (named in the window)
        let path = self.logs.current(self.remote.as_ref(), &source)?;
        let parser = self.logs.parser(self.remote.as_ref(), &source)?;
        let now = molecp_platform::time::unix_now() * 1000;
        let query = log_tools::request(log_tools::SEARCH, arguments, now, 1)?.query;
        let interval = arguments
            .get("interval")
            .and_then(Value::as_u64)
            .unwrap_or(2)
            .clamp(1, 30);
        let settings = self.app.settings();
        let request = crate::log_live::LiveRequest {
            transfer_cap: limits(&settings, &source.module).transfer_bytes,
            source,
            path,
            mode,
            parser,
            query,
            interval: Duration::from_secs(interval),
        };
        self.live.start(id, self.remote.clone(), request)?;
        self.live_poll(id, 0)
            .ok_or_else(|| "The live view ended at once".into())
    }

    /// New rows of a live view after `after` (`None` = no live view).
    pub fn live_poll(&self, id: &str, after: u64) -> Option<crate::log_live::LivePoll> {
        self.live.poll(id, after)
    }

    pub fn live_stop(&self, id: &str) {
        self.live.stop(id);
    }

    /// Network change, lock, quit: every live view ends (their sessions end too).
    pub fn live_stop_all(&self) {
        self.live.stop_all();
    }

    /// "Detect Logs…" (on click, ADR 0055 – the dialog says what is read): log-like files in `/var/log` (depth 2) and
    /// the well-known places of the presets the login can read; for each (newest first, rotated copies left out) a
    /// few lines decide the matching preset. Nothing is stored; the user picks what becomes a module.
    pub fn detect(&self, connection: &str) -> Result<Vec<Detected>, String> {
        let mut source = self.setup_source(
            connection,
            LogModule {
                name: "detect".into(),
                format: LogFormat::Text,
                path: Some("/var/log/syslog".into()),
                rotated: false,
                pattern: None,
                columns: Vec::new(),
                delimiter: molecp_core::log_format::CsvDelimiter::Comma,
                database: None,
                table: None,
                time_field: None,
                ai: AiAccess::Off,
                mask_ips: false,
                max_transfer_mb: None,
                max_seconds: None,
                max_rows: None,
            },
        )?;
        let _run = locked(&self.setup_run);
        self.setup_touch(&source);
        let result = self.detect_on(&mut source);
        if result.is_err() {
            self.setup_end(Some(connection));
        }
        result
    }

    fn detect_on(&self, source: &mut LogSource) -> Result<Vec<Detected>, String> {
        let mode = self.logs.open(self.remote.as_ref(), source)?;
        if mode == Mode::Minimal {
            return Err("This login has no shell (SFTP only) – enter the log file's path yourself".into());
        }
        let known: Vec<&str> = molecp_logs::presets::PRESETS
            .iter()
            .flat_map(|p| p.paths.iter().copied())
            .collect();
        let out = Logs::small(self.remote.as_ref(), &source.session_key(), &log_cmd::detect(&known)?)?;
        let (found, readable) = log_cmd::parse_detect(&out);
        let copies: Vec<String> = found
            .iter()
            .filter(|f| is_rotated_copy(&f.path))
            .map(|f| f.path.clone())
            .collect();
        let mut files: Vec<(String, Option<u64>, Option<i64>)> = found
            .into_iter()
            .filter(|f| !is_rotated_copy(&f.path) && f.size > 0)
            .map(|f| (f.path, Some(f.size), Some(f.modified)))
            .collect();
        files.sort_by(|a, b| b.2.cmp(&a.2));
        for path in readable {
            if !files.iter().any(|f| f.0 == path) {
                files.push((path, None, None));
            }
        }
        let mut list = Vec::new();
        for (path, size, modified) in files.into_iter().take(DETECT_FILES) {
            source.module.path = Some(path.clone());
            let rotated = rotated_copies(&path, &copies);
            let mut entry = Detected {
                path,
                size,
                modified,
                preset: None,
                label: None,
                percent: 0,
                error: None,
                rotated,
            };
            match self.logs.sample(self.remote.as_ref(), source) {
                Ok((head, tail)) => {
                    let lines: Vec<&str> = head.iter().chain(&tail).map(String::as_str).collect();
                    if let Some(fit) = molecp_logs::presets::detect(&lines).first() {
                        entry.preset = Some(fit.preset);
                        entry.label = molecp_logs::presets::find(fit.preset).map(|p| p.label);
                        entry.percent = fit.percent;
                    }
                }
                Err(e) => entry.error = Some(e),
            }
            list.push(entry);
        }
        Ok(list)
    }

    /// The editor's "Preview" (on click): reads the newest lines of the module's file with the connection's login and
    /// shows how the draft's settings read them. The editor's session of the connection (shared with detection, ended
    /// after a few idle minutes or when the editor closes) – never access for AI assistants.
    pub fn preview(&self, connection: &str, module: LogModule) -> Result<Preview, String> {
        let source = self.setup_source(connection, module)?;
        let _run = locked(&self.setup_run);
        self.setup_touch(&source);
        self.preview_of(&source)
    }

    fn preview_of(&self, source: &LogSource) -> Result<Preview, String> {
        let mode = self.logs.open(self.remote.as_ref(), source)?;
        let (head, tail) = self.logs.sample(self.remote.as_ref(), source)?;
        let parser = parser_of(&source.module, &head, &tail)?;
        let lines: Vec<&str> = head.iter().chain(&tail).map(String::as_str).collect();
        let catalog = molecp_logs::catalog::of_sample(&parser, &lines);
        let shown: Vec<&String> = if tail.is_empty() {
            head.iter().collect()
        } else {
            tail.iter().collect()
        };
        let skip = shown.len().saturating_sub(PREVIEW_LINES);
        let lines = shown
            .into_iter()
            .skip(skip)
            .map(|line| {
                let (fields, time) = match parser.parse(line) {
                    molecp_logs::parse::Parsed::Record(r) => (Some(r.fields), r.time),
                    _ => (None, None),
                };
                PreviewLine {
                    line: line.chars().take(PREVIEW_CHARS).collect(),
                    fields,
                    time: time.map(molecp_logs::time::format),
                }
            })
            .collect();
        Ok(Preview {
            mode: mode.as_str(),
            time_field: catalog.time_field,
            parsed_percent: catalog.parsed_percent,
            fields: catalog.fields,
            lines,
        })
    }

    /// "End Access".
    pub fn close(&self, source: &LogSource) {
        self.logs.close(self.remote.as_ref(), source);
        self.changed();
    }

    /// "End AI access" in Connect / the menu bar: every log AI assistants may read now (the Data tab's own sessions
    /// stay – they never count as AI access).
    pub fn end_all(&self) {
        let open: Vec<LogSource> = self.sources().into_iter().filter(|s| self.is_open(s)).collect();
        for source in &open {
            self.logs.close(self.remote.as_ref(), source);
        }
        if !open.is_empty() {
            self.changed();
        }
    }

    pub fn tools(&self) -> Vec<Value> {
        if sources(self.app.as_ref()).iter().any(|s| s.ai != AiAccess::Off) {
            log_tools::tools()
        } else {
            Vec::new()
        }
    }

    fn source(&self, arguments: &Value) -> Result<LogSource, String> {
        let id = arguments
            .get("source")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        let id = if id.starts_with("log:") {
            id.to_owned()
        } else {
            format!("log:{id}")
        };
        find(self.app.as_ref(), &id)
            .filter(|s| s.ai != AiAccess::Off)
            .ok_or_else(|| format!("Unknown log source {id} – list_log_sources shows the shared ones"))
    }

    /// Log sources whose title, path or field names hold a `find_data` keyword (one word is enough – the question's
    /// words rarely all appear in one field) – from the stored structure, no access. `ai: auto` sources only.
    pub fn find(&self, keywords: &str) -> Vec<(String, String)> {
        let words: Vec<String> = keywords
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|w| w.chars().count() >= 3)
            .map(str::to_lowercase)
            .collect();
        if words.is_empty() {
            return Vec::new();
        }
        let hit = |text: &str| {
            let text = text.to_lowercase();
            words.iter().any(|w| text.contains(w.as_str()))
        };
        let mut hits = Vec::new();
        for s in sources(self.app.as_ref())
            .into_iter()
            .filter(|s| s.ai == AiAccess::Auto)
        {
            let fields: Vec<String> = self
                .logs
                .catalog(&s)
                .map(|c| c.fields.into_iter().map(|f| f.name).collect())
                .unwrap_or_default();
            let place = format!(
                "{} {} {}",
                s.id,
                s.module.path.as_deref().unwrap_or_default(),
                s.module.table.as_deref().unwrap_or_default()
            );
            let matching: Vec<&str> = fields.iter().filter(|f| hit(f)).map(String::as_str).take(12).collect();
            if hit(&place) || !matching.is_empty() {
                let shown: Vec<&str> = if matching.is_empty() {
                    fields.iter().map(String::as_str).take(12).collect()
                } else {
                    matching
                };
                hits.push((
                    s.id.clone(),
                    format!("{} log, fields: {}", s.module.format.as_str(), shown.join(", ")),
                ));
            }
        }
        hits
    }

    /// For a file tool's "unknown source" answer: the log sources of the connection the assistant named
    /// (`files:<connection>[/…]`, `log:…` or the bare name) – the user named it, so `ai: named` ones are listed too.
    pub fn connection_pointer(&self, wanted: &str) -> String {
        let wanted = wanted.trim();
        let name = wanted.split_once(':').map_or(wanted, |(_, rest)| rest);
        let connection = name.split('/').next().unwrap_or_default();
        if connection.is_empty() {
            return String::new();
        }
        let shared: Vec<LogSource> = sources(self.app.as_ref())
            .into_iter()
            .filter(|s| s.ai != AiAccess::Off && s.connection.eq_ignore_ascii_case(connection))
            .collect();
        let Some(first) = shared.first() else {
            return String::new();
        };
        let pointers: Vec<log_tools::Pointer> = shared
            .iter()
            .map(|s| log_tools::Pointer {
                id: s.id.clone(),
                format: s.module.format.as_str().to_owned(),
                named: s.ai == AiAccess::Named,
            })
            .collect();
        log_tools::connection_pointer(&first.connection, &pointers)
    }

    /// For `list_servers` / `list_file_sources`: how many log sources `list_log_sources` shows.
    pub fn overview_pointer(&self) -> String {
        let shared = sources(self.app.as_ref()).iter().filter(|s| self.offered(s)).count();
        log_tools::overview_pointer(shared)
    }

    /// Listed by `list_log_sources`: `ai: auto`, or `ai: named` once the user allowed access.
    fn offered(&self, s: &LogSource) -> bool {
        s.ai == AiAccess::Auto || (s.ai == AiAccess::Named && self.logs.is_open(self.remote.as_ref(), s))
    }

    fn require_access(&self, source: &LogSource, asker: &Asker<'_>) -> Result<(), String> {
        let open = self.logs.is_open(self.remote.as_ref(), source);
        let target = source.target(open);
        asker.allow(&target)?;
        if open {
            return Ok(());
        }
        self.logs.open(self.remote.as_ref(), source)?;
        asker.opened(&target);
        self.changed();
        Ok(())
    }

    fn listed(&self, s: &LogSource) -> log_tools::Listed {
        log_tools::Listed {
            id: s.id.clone(),
            format: s.module.format.as_str().to_owned(),
            path: s.module.path.clone(),
            table: match (&s.module.database, &s.module.table) {
                (Some(db), Some(t)) => Some((format!("{}/{db}", s.connection), t.clone())),
                _ => None,
            },
            accessed: self.logs.is_open(self.remote.as_ref(), s),
            mode: self.logs.mode(s).map(|m| m.as_str().to_owned()),
            catalog: self.logs.catalog(s),
        }
    }

    /// One tool call. `Ok` = the answer text, `Err` = an error answer.
    pub fn call(
        &self,
        name: &str,
        arguments: &Value,
        asker: &Asker<'_>,
        detail: &mut CallDetail,
    ) -> Result<String, String> {
        if name == log_tools::LIST {
            let all = sources(self.app.as_ref());
            let shown: Vec<log_tools::Listed> =
                all.iter().filter(|s| self.offered(s)).map(|s| self.listed(s)).collect();
            let others = all
                .iter()
                .filter(|s| s.ai == AiAccess::Named)
                .count()
                .saturating_sub(shown.iter().filter(|l| l.accessed).count());
            return Ok(log_tools::list_text(&shown, others));
        }
        let source = self.source(arguments)?;
        detail.source = Some(source.id.clone());
        if source.module.format == LogFormat::Table {
            return Ok(log_tools::list_text(&[self.listed(&source)], 0));
        }
        self.require_access(&source, asker)?;
        if name == log_tools::ACCESS {
            self.logs.refresh_catalog(self.remote.as_ref(), &source)?;
            detail.mode = self.logs.mode(&source).map(|m| m.as_str().to_owned());
            let mode = self.logs.mode(&source).map_or("", Mode::describe);
            return Ok(format!(
                "Access to {} granted – {mode}.\n{}",
                source.id,
                log_tools::list_text(&[self.listed(&source)], 0)
            ));
        }
        let settings = self.app.settings();
        let lim = limits(&settings, &source.module);
        let now = molecp_platform::time::unix_now() * 1000;
        let request = log_tools::request(name, arguments, now, lim.rows)?;
        let report = self.logs.run(self.remote.as_ref(), &source, &request, &lim)?;
        detail.mode = report.mode.map(|m| m.as_str().to_owned());
        detail.files = report.files.len();
        detail.transferred = report.transferred;
        let info = log_tools::RunInfo {
            source: source.id.clone(),
            mode: report.mode.map_or("", Mode::describe).to_owned(),
            files: report.files.clone(),
            transferred: report.transferred,
            limits_reached: report.limits_reached.clone(),
            partial: report.partial,
            mask: source.module.mask_ips,
        };
        Ok(log_tools::answer(&request, &report.outcome, &info, lim.answer_bytes))
    }
}

/// `Err` once the user stopped the AI assistant's call ([`crate::cancel`]): a run ends after the command it was in
/// (the stream itself ends at once – `RemoteFiles::run_stream` watches the same flag).
fn stopped() -> Result<(), String> {
    if crate::cancel::requested() {
        Err(crate::cancel::CANCELLED.to_owned())
    } else {
        Ok(())
    }
}

/// Adds the limit notes of a finished run.
fn note_end(report: &mut RunReport, stderr: &str, timed_out: bool, limits: &Limits) {
    if timed_out || stderr.contains("reader ended (124)") || stderr.contains("reader ended (143)") {
        report.limits_reached.push(format!(
            "time limit of {} s – the result covers the lines read until then",
            limits.seconds
        ));
    }
}

/// Lines of a byte buffer: `skip_first` drops a cut first line, `keep_last` keeps a last line without newline.
fn whole_lines(bytes: &[u8], skip_first: bool, keep_last: bool) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    if lines.last().is_some_and(String::is_empty) || (!keep_last && !text.ends_with('\n')) {
        lines.pop();
    }
    if skip_first && !lines.is_empty() {
        lines.remove(0);
    }
    lines
}

/// Everything a (possibly cut) gzip stream holds.
fn gunzip(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = flate2::read::MultiGzDecoder::new(raw).read_to_end(&mut out);
    out
}

fn evaluate(parser: &LineParser, request: &Request, lines: &[String]) -> Outcome {
    let mut e = Evaluator::new(parser, request);
    for l in lines {
        e.feed(l);
    }
    e.finish()
}

fn time_of(parser: &LineParser, line: &str) -> Option<i64> {
    match parser.parse(line) {
        molecp_logs::parse::Parsed::Record(r) => r.time,
        _ => None,
    }
}

/// The parser of a module from sample lines: csv without columns takes the first line as header; the time layout is
/// detected from the lines.
pub fn parser_of(module: &LogModule, head: &[String], tail: &[String]) -> Result<LineParser, String> {
    let header = (module.format == LogFormat::Csv && module.columns.is_empty())
        .then(|| head.first().map(String::as_str))
        .flatten();
    let pattern = module.parsed_pattern();
    let mut parser = LineParser::new(
        module.format,
        pattern.as_ref(),
        &module.columns,
        module.delimiter,
        module.time_field.as_deref(),
        header,
    )?;
    let lines: Vec<&str> = head.iter().chain(tail).map(String::as_str).collect();
    parser.resolve_time(&lines);
    Ok(parser)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_copies() {
        assert!(is_rotated_copy("/var/log/nginx/access.log.1"));
        assert!(is_rotated_copy("/var/log/syslog.2.gz"));
        assert!(is_rotated_copy("/var/log/old.log.gz"));
        assert!(!is_rotated_copy("/var/log/nginx/access.log"));
        assert!(!is_rotated_copy("/var/log/app/events.json"));
    }

    #[test]
    fn lines_and_errors() {
        assert_eq!(whole_lines(b"cut\na\nb\npart", true, false), vec!["a", "b"]);
        assert_eq!(whole_lines(b"a\nb\n", false, true), vec!["a", "b"]);
        assert!(
            explain("cat: /var/log/x: Permission denied\nmolecp-log: reader ended (1)")
                .is_some_and(|e| e.contains("adm"))
        );
        let mut gz = Vec::new();
        {
            use std::io::Write as _;
            let mut w = flate2::write::GzEncoder::new(&mut gz, flate2::Compression::fast());
            w.write_all(b"one\ntwo\n").ok();
        }
        assert_eq!(gunzip(&gz), b"one\ntwo\n");
        assert!(gunzip(&gz[..gz.len() - 4]).len() <= 8);
    }
}
