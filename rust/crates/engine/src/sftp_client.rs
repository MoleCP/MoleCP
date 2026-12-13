//! SFTP v3 client over `ssh -s <alias> sftp` (process/pipe part; the codec is
//! `molecp_ssh::sftp`). ADR 0026: no FUSE, no `sftp` batch parsing. The ssh process is started by the app (askpass
//! peer check, ADR 0022) and ends with the app, so pipes are fine here; stderr (`ssh -v`) goes to a log file.
//!
//! Blocking API: requests may come from several threads; responses are matched by request id. A closed connection
//! wakes every waiter with the first error.

use std::collections::{HashMap, HashSet};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::process::{ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use molecp_ssh::sftp::{self, Attributes, PacketBuffer, RemoteFile, Request, Response, SftpError, codes};

use crate::process::{self, Proc, lock};

/// Bytes moved and the cancel flag of a running transfer – written by the transfer, read by the progress ticker.
#[derive(Debug, Default)]
pub struct TransferCounter {
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

impl TransferCounter {
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    pub fn add(&self, count: u64) {
        self.bytes.fetch_add(count, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// A directory listing without `.`/`..`; `skipped` = names that are not UTF-8.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    pub entries: Vec<RemoteFile>,
    pub skipped: usize,
}

#[derive(Default)]
struct ClientState {
    next_id: u32,
    responses: HashMap<u32, Response>,
    /// responses nobody waits for any more (aborted transfer)
    ignored: HashSet<u32>,
    closed: Option<SftpError>,
    version: Option<Result<HashMap<String, Vec<u8>>, SftpError>>,
}

/// One `ssh -s … sftp` process.
pub struct SftpClient {
    proc: Arc<Proc>,
    stdin: Mutex<Option<ChildStdin>>,
    state: Mutex<ClientState>,
    cond: Condvar,
}

impl std::fmt::Debug for SftpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SftpClient")
            .field("pid", &self.proc.pid())
            .finish_non_exhaustive()
    }
}

impl SftpClient {
    /// Starts ssh; `on_close(exit code)` is called once when it ended.
    pub fn start(
        program: &Path,
        args: &[String],
        env: &[(String, String)],
        log: &Path,
        on_close: impl FnOnce(i32) + Send + 'static,
    ) -> std::io::Result<Arc<Self>> {
        let mut cmd = process::command(program, args, env);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        match molecp_platform::fs::open_append(log) {
            Ok(file) => cmd.stderr(Stdio::from(file)),
            Err(_) => cmd.stderr(Stdio::null()),
        };
        let proc = Proc::spawn(&mut cmd)?;
        let client = Arc::new(Self {
            stdin: Mutex::new(proc.take_stdin()),
            state: Mutex::new(ClientState {
                next_id: 1,
                ..ClientState::default()
            }),
            cond: Condvar::new(),
            proc: Arc::clone(&proc),
        });
        if let Some(mut stdout) = proc.take_stdout() {
            let reader = Arc::clone(&client);
            process::spawn_thread("molecp-sftp-read", move || {
                let mut buffer = PacketBuffer::default();
                let mut chunk = vec![0u8; 64 * 1024];
                loop {
                    match stdout.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let (packets, problem) = buffer.push(&chunk[..n]);
                            for packet in packets {
                                reader.handle(&packet);
                            }
                            if let Some(problem) = problem {
                                reader.fail(problem);
                                reader.terminate();
                                return;
                            }
                        }
                    }
                }
                reader.fail(SftpError::Closed("Connection closed".into()));
            });
        }
        let watcher = Arc::clone(&client);
        proc.watch(move |code| {
            watcher.fail(SftpError::Closed(format!(
                "Connection closed (ssh exited with code {code})"
            )));
            on_close(code);
        });
        Ok(client)
    }

    pub fn pid(&self) -> u32 {
        self.proc.pid()
    }

    /// INIT → VERSION. Waits until the server answers or the connection closes.
    pub fn initialize(&self) -> Result<HashMap<String, Vec<u8>>, SftpError> {
        self.write(&Request::Init.encode(0))?;
        let mut state = lock(&self.state);
        loop {
            if let Some(result) = &state.version {
                return result.clone();
            }
            state = self.cond.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    pub fn terminate(&self) {
        drop(lock(&self.stdin).take());
        self.proc.terminate();
        self.fail(SftpError::Closed("Connection closed".into()));
    }

    pub fn is_closed(&self) -> bool {
        lock(&self.state).closed.is_some()
    }

    // MARK: Operations

    pub fn realpath(&self, path: &str) -> Result<String, SftpError> {
        match self.request(&Request::Realpath(path))? {
            Response::Name(names) => names
                .into_iter()
                .next()
                .and_then(|n| n.name)
                .ok_or_else(|| SftpError::Protocol("unexpected response".into())),
            other => Err(SftpError::unexpected(&other, Some(path))),
        }
    }

    pub fn stat(&self, path: &str) -> Result<Attributes, SftpError> {
        self.attributes(&Request::Stat(path), path)
    }

    pub fn lstat(&self, path: &str) -> Result<Attributes, SftpError> {
        self.attributes(&Request::Lstat(path), path)
    }

    /// `None` = does not exist.
    pub fn lstat_if_exists(&self, path: &str) -> Result<Option<Attributes>, SftpError> {
        match self.lstat(path) {
            Ok(a) => Ok(Some(a)),
            Err(e) if e.is_no_such_file() => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn attributes(&self, request: &Request<'_>, path: &str) -> Result<Attributes, SftpError> {
        match self.request(request)? {
            Response::Attrs(a) => Ok(a),
            other => Err(SftpError::unexpected(&other, Some(path))),
        }
    }

    pub fn list(&self, path: &str) -> Result<Listing, SftpError> {
        let handle = self.open_handle(&Request::Opendir(path), path)?;
        let mut listing = Listing::default();
        let result = loop {
            match self.request(&Request::Readdir { handle: &handle }) {
                Ok(Response::Status { code: codes::EOF, .. }) => break Ok(()),
                Ok(Response::Name(names)) => {
                    for item in names {
                        match item.name {
                            None => listing.skipped += 1,
                            Some(name) if name == "." || name == ".." => {}
                            Some(name) => listing.entries.push(RemoteFile {
                                name,
                                attributes: item.attributes,
                            }),
                        }
                    }
                }
                Ok(other) => break Err(SftpError::unexpected(&other, Some(path))),
                Err(e) => break Err(e),
            }
        };
        match result {
            Ok(()) => {
                self.close_handle(&handle)?;
                Ok(listing)
            }
            Err(e) => {
                let _ = self.close_handle(&handle);
                Err(e)
            }
        }
    }

    pub fn mkdir(&self, path: &str) -> Result<(), SftpError> {
        self.expect_ok(&Request::Mkdir(path), Some(path))
    }

    pub fn rmdir(&self, path: &str) -> Result<(), SftpError> {
        self.expect_ok(&Request::Rmdir(path), Some(path))
    }

    pub fn remove(&self, path: &str) -> Result<(), SftpError> {
        self.expect_ok(&Request::Remove(path), Some(path))
    }

    /// Plain SFTP v3 rename (fails if the target exists).
    pub fn rename(&self, from: &str, to: &str) -> Result<(), SftpError> {
        self.expect_ok(&Request::Rename { from, to }, Some(from))
    }

    /// Downloads `remote` into `local` (created/truncated). Several reads in flight (32 KB × 32).
    pub fn download(&self, remote: &str, local: &Path, counter: &TransferCounter) -> Result<(), SftpError> {
        let mut file = std::fs::File::create(local)
            .map_err(|e| SftpError::Closed(format!("Cannot write {}: {e}", local.display())))?;
        let handle = self.open_handle(&Request::OpenRead(remote), remote)?;
        let mut inflight: std::collections::VecDeque<(u32, u64, u32)> = std::collections::VecDeque::new();
        let mut next: u64 = 0;
        let mut eof = false;
        let chunk = u32::try_from(sftp::CHUNK).unwrap_or(32 * 1024);
        let result = (|| -> Result<(), SftpError> {
            loop {
                if counter.is_cancelled() {
                    return Err(SftpError::Cancelled);
                }
                while !eof && inflight.len() < sftp::DEPTH {
                    let id = self.send(&Request::Read {
                        handle: &handle,
                        offset: next,
                        length: chunk,
                    })?;
                    inflight.push_back((id, next, chunk));
                    next += u64::from(chunk);
                }
                let Some((id, offset, length)) = inflight.pop_front() else {
                    return Ok(());
                };
                match self.response(id)? {
                    Response::Data(data) => {
                        let count = u32::try_from(data.len()).unwrap_or(u32::MAX);
                        if count > length {
                            return Err(SftpError::Protocol("too much data".into()));
                        }
                        file.seek(SeekFrom::Start(offset))
                            .and_then(|_| file.write_all(&data))
                            .map_err(|e| SftpError::Closed(format!("Cannot write {}: {e}", local.display())))?;
                        counter.add(u64::from(count));
                        if count < length && count > 0 {
                            // short read: ask for the rest
                            let id = self.send(&Request::Read {
                                handle: &handle,
                                offset: offset + u64::from(count),
                                length: length - count,
                            })?;
                            inflight.push_back((id, offset + u64::from(count), length - count));
                        }
                    }
                    Response::Status { code: codes::EOF, .. } => eof = true,
                    other => return Err(SftpError::unexpected(&other, Some(remote))),
                }
            }
        })();
        match result {
            Ok(()) => self.close_handle(&handle),
            Err(e) => {
                self.discard(inflight.iter().map(|(id, _, _)| *id));
                let _ = self.close_handle(&handle);
                Err(e)
            }
        }
    }

    /// Reads `remote` from the start and hands the chunks to `sink` in order, until EOF or `sink` returns `false`
    /// (AI file access, ADR 0037: hashing and text windows without a temp file). One request at a time – these files
    /// are capped (text windows, checksum size limit).
    pub fn read_stream(&self, remote: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), SftpError> {
        self.read_stream_from(remote, 0, sink)
    }

    /// [`Self::read_stream`] from byte `start` (log modules in the SFTP-only mode read the newest part, ADR 0062).
    pub fn read_stream_from(
        &self,
        remote: &str,
        start: u64,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), SftpError> {
        let handle = self.open_handle(&Request::OpenRead(remote), remote)?;
        let chunk = u32::try_from(sftp::CHUNK).unwrap_or(32 * 1024);
        let mut offset: u64 = start;
        let result = loop {
            match self.request(&Request::Read {
                handle: &handle,
                offset,
                length: chunk,
            }) {
                Ok(Response::Data(data)) => {
                    if data.is_empty() {
                        break Ok(());
                    }
                    offset += u64::try_from(data.len()).unwrap_or(u64::MAX);
                    if !sink(&data) {
                        break Ok(());
                    }
                }
                Ok(Response::Status { code: codes::EOF, .. }) => break Ok(()),
                Ok(other) => break Err(SftpError::unexpected(&other, Some(remote))),
                Err(e) => break Err(e),
            }
        };
        let _ = self.close_handle(&handle);
        result
    }

    /// Uploads `local` to `remote` (created/truncated). `permissions`: mode of a new file.
    pub fn upload(
        &self,
        local: &Path,
        remote: &str,
        permissions: Option<u32>,
        counter: &TransferCounter,
    ) -> Result<(), SftpError> {
        let mut file = std::fs::File::open(local)
            .map_err(|e| SftpError::Closed(format!("Cannot read {}: {e}", local.display())))?;
        let handle = self.open_handle(
            &Request::OpenWrite {
                path: remote,
                permissions,
            },
            remote,
        )?;
        let mut inflight: std::collections::VecDeque<(u32, u64)> = std::collections::VecDeque::new();
        let mut offset: u64 = 0;
        let mut eof = false;
        let mut chunk = vec![0u8; sftp::CHUNK];
        let result = (|| -> Result<(), SftpError> {
            loop {
                if counter.is_cancelled() {
                    return Err(SftpError::Cancelled);
                }
                while !eof && inflight.len() < sftp::DEPTH {
                    let count = file
                        .read(&mut chunk)
                        .map_err(|e| SftpError::Closed(format!("Cannot read {}: {e}", local.display())))?;
                    if count == 0 {
                        eof = true;
                        break;
                    }
                    let id = self.send(&Request::Write {
                        handle: &handle,
                        offset,
                        data: &chunk[..count],
                    })?;
                    let count = count as u64;
                    inflight.push_back((id, count));
                    offset += count;
                }
                let Some((id, length)) = inflight.pop_front() else {
                    return Ok(());
                };
                match self.response(id)? {
                    Response::Status { code: codes::OK, .. } => counter.add(length),
                    other => return Err(SftpError::unexpected(&other, Some(remote))),
                }
            }
        })();
        match result {
            // CLOSE reports write errors (disk full) on some servers
            Ok(()) => self.close_handle(&handle),
            Err(e) => {
                self.discard(inflight.iter().map(|(id, _)| *id));
                let _ = self.close_handle(&handle);
                Err(e)
            }
        }
    }

    // MARK: Requests

    fn open_handle(&self, request: &Request<'_>, path: &str) -> Result<Vec<u8>, SftpError> {
        match self.request(request)? {
            Response::Handle(h) => Ok(h),
            other => Err(SftpError::unexpected(&other, Some(path))),
        }
    }

    fn close_handle(&self, handle: &[u8]) -> Result<(), SftpError> {
        self.expect_ok(&Request::Close { handle }, None)
    }

    fn expect_ok(&self, request: &Request<'_>, path: Option<&str>) -> Result<(), SftpError> {
        match self.request(request)? {
            Response::Status { code: codes::OK, .. } => Ok(()),
            other => Err(SftpError::unexpected(&other, path)),
        }
    }

    fn request(&self, request: &Request<'_>) -> Result<Response, SftpError> {
        let id = self.send(request)?;
        self.response(id)
    }

    fn send(&self, request: &Request<'_>) -> Result<u32, SftpError> {
        let id = {
            let mut state = lock(&self.state);
            if let Some(e) = &state.closed {
                return Err(e.clone());
            }
            let id = state.next_id;
            state.next_id = state.next_id.wrapping_add(1);
            id
        };
        self.write(&request.encode(id))?;
        Ok(id)
    }

    /// Throwing write: EPIPE (Rust ignores SIGPIPE) is a closed connection, never a crash.
    fn write(&self, packet: &[u8]) -> Result<(), SftpError> {
        let written = match lock(&self.stdin).as_mut() {
            Some(stdin) => stdin.write_all(packet).and_then(|()| stdin.flush()).is_ok(),
            None => false,
        };
        if written {
            Ok(())
        } else {
            Err(lock(&self.state)
                .closed
                .clone()
                .unwrap_or_else(|| SftpError::Closed("Connection closed".into())))
        }
    }

    fn response(&self, id: u32) -> Result<Response, SftpError> {
        let mut state = lock(&self.state);
        loop {
            if let Some(r) = state.responses.remove(&id) {
                return Ok(r);
            }
            if let Some(e) = &state.closed {
                return Err(e.clone());
            }
            state = self.cond.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn discard(&self, ids: impl Iterator<Item = u32>) {
        let mut state = lock(&self.state);
        for id in ids {
            if state.responses.remove(&id).is_none() {
                state.ignored.insert(id);
            }
        }
    }

    // MARK: Incoming

    fn handle(&self, packet: &[u8]) {
        if sftp::is_version_packet(packet) {
            let result = sftp::parse_version(packet);
            let mut state = lock(&self.state);
            if state.version.is_none() {
                state.version = Some(result);
            }
            self.cond.notify_all();
            return;
        }
        match Response::parse(packet) {
            Ok((id, response)) => {
                let mut state = lock(&self.state);
                if !state.ignored.remove(&id) {
                    state.responses.insert(id, response);
                    self.cond.notify_all();
                }
            }
            Err(e) => {
                self.fail(e);
                self.terminate();
            }
        }
    }

    /// Ends every waiting request with `error` (first error wins).
    fn fail(&self, error: SftpError) {
        let mut state = lock(&self.state);
        if state.closed.is_none() {
            state.closed = Some(error.clone());
        }
        if state.version.is_none() {
            state.version = Some(Err(state.closed.clone().unwrap_or(error)));
        }
        self.cond.notify_all();
    }
}
