//! Files for AI assistants (ADR 0037): file sources (SFTP / SCP folders of the connections' `files` and `mount`
//! modules, local folders of the settings), access sessions, the metadata walk, reading with SHA-256, search,
//! summaries with the user's consent and clearing the file catalog.
//!
//! Nothing is listed or read before the source is **accessed** – by the user (AI Assistants → Sources) or by an assistant after the
//! approval dialog. Remote sources log in through the app's engine ([`RemoteFiles`]: SFTP over the session master,
//! never through a mount); local folders are read here with `std::fs` – a root on a network / FUSE mount is refused
//! (a dead mount blocks every file system call, `25-rust.md`) and the walk never enters a mount point.
//! The catalog (`catalog/filecat-<source>.json`, 0600) keeps metadata, hashes and summaries – never file content.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use molecp_catalog::ai_access::{Reach, Resource, Target, TargetKind};
use molecp_catalog::files::{
    self as pure, ContentHash, EntryKind, FileCatalog, FileEntry, below_mount, join, relative_path,
};
use molecp_core::connections::{FileProtocol, ModuleKind, SummaryPolicy};
use molecp_core::models::{AiAccess, FileModuleEntry};
use molecp_engine::servers::View;
use molecp_engine::settings::{FileModuleSettings, SummaryConsent};
use serde_json::Value;

use crate::access::{Listed, ListedKind, RemoteFiles, SummaryAnswer, TunnelInfo};
use crate::ai_requests::Asker;

/// Entries one walk stores at most.
const MAX_ENTRIES: usize = 20_000;
/// Folder depth of a walk.
const MAX_DEPTH: usize = 16;
/// Time one walk may take.
const WALK_TIME: Duration = Duration::from_secs(90);
/// Files larger than this get no checksum (`read_file` then returns the start of the text only).
pub const HASH_LIMIT: u64 = 64 * 1024 * 1024;
/// Time and bytes an "index with checksums" may spend.
const INDEX_TIME: Duration = Duration::from_secs(300);
const INDEX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// File system types that are network / FUSE mounts – never a local root, never entered by the walk.
const REMOTE_FS: &[&str] = &[
    "fuse", "osxfuse", "macfuse", "sshfs", "nfs", "smbfs", "afpfs", "webdav", "cifs",
];

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> i64 {
    molecp_platform::time::unix_now()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Sftp,
    Scp,
    Local,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sftp => "sftp",
            Self::Scp => "scp",
            Self::Local => "local",
        }
    }
}

/// One file source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSource {
    /// `files:<connection>`, `files:<connection>/mount`, `local:<name>`.
    pub id: String,
    pub title: String,
    pub kind: SourceKind,
    /// Connection (server id) of a remote source.
    pub server: Option<String>,
    /// Key of the files module (`files` = the unnamed one, else its name – ADR 0048); `mount` for the mount.
    pub module: String,
    /// The mount module's endpoint (else the connection's own login).
    pub mount: bool,
    /// Remote start folder ("" = login folder) or the local folder.
    pub start: String,
    /// Local sshfs mount point of a mount source – local paths below it are mapped to the source.
    pub mount_point: Option<String>,
    pub ai: AiAccess,
    /// Ticked for Connect (local folders: always).
    pub connect: bool,
    /// `hidden-files: yes` – names starting with “.” are listed and readable.
    pub hidden: bool,
    /// The module's summaries policy (`None` = the general setting).
    pub summaries: Option<SummaryPolicy>,
    /// The module's metadata age (`None` = the general setting).
    pub max_age_hours: Option<u32>,
    /// The module's `read_file` size limit in MB (`None` = the general setting).
    pub max_file_size_mb: Option<u32>,
}

impl FileSource {
    /// Name of its connection – also of a local folder's (no SSH, so no `server`).
    pub fn connection(&self) -> &str {
        let rest = self.id.split_once(':').map_or(self.id.as_str(), |(_, rest)| rest);
        rest.split('/').next().unwrap_or(rest)
    }

    fn target(&self, accessed: bool) -> Target {
        Target {
            key: self.id.clone(),
            connection: self.connection().to_owned(),
            kind: TargetKind::Files,
            title: self.title.clone(),
            detail: if self.kind == SourceKind::Local {
                "Folder on this computer, read-only".into()
            } else {
                "Files on the server, read-only".into()
            },
            reach: if accessed { Reach::Open } else { Reach::Closed },
            resource: Some(Resource::Files(self.id.clone())),
            warning: (!self.connect).then(|| NOT_IN_CONNECT.to_owned()),
            note: None,
        }
    }
}

/// The dialog's warning for a connection the user did not select (ADR 0025).
pub const NOT_IN_CONNECT: &str = "Not selected in Connect – you may not have access.";

/// Start of the answer for a source id that is no file source (the control socket adds log pointers to it).
pub const UNKNOWN_SOURCE: &str = "Unknown file source";

/// Answer of a file tool: its text and, for `read_file` of an image or binary file, the file as MCP content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAnswer {
    pub text: String,
    pub attachment: Option<pure::Attachment>,
}

impl From<String> for FileAnswer {
    fn from(text: String) -> Self {
        Self { text, attachment: None }
    }
}

/// Every file source: `files` / `mount` modules with AI file access on (`ai: auto | named` – off by default, not
/// every server is a source) and `folder` modules of connections without SSH (ADR 0037).
pub fn sources(app: &dyn TunnelInfo) -> Vec<FileSource> {
    let catalog = app.servers();
    let settings = app.settings();
    let view = View::new(&catalog, &settings);
    let mut list = Vec::new();
    for c in &catalog.file.connections {
        let server = catalog.server(c.name());
        let connect = server.is_some_and(|s| settings.connect_servers.contains(&s.id));
        for m in &c.modules {
            let Some(ai) = m.kind.file_ai() else { continue };
            // a module switched off on this device is no source (ADR 0053) – also a local folder (addendum)
            if settings.module_off(c.name(), &m.kind.device_key()) {
                continue;
            }
            // your settings of the module (ADR 0048): AI access and path on this device
            let module_key = match &m.kind {
                ModuleKind::Files { name, .. } => name.clone().unwrap_or_else(|| FileModuleEntry::UNNAMED.to_owned()),
                ModuleKind::Mount { .. } => FileModuleSettings::MOUNT.to_owned(),
                _ => String::new(),
            };
            let mine = server
                .filter(|_| !module_key.is_empty())
                .map(|s| settings.file_module(&s.id, &module_key))
                .unwrap_or_default();
            let access = match mine.ai.as_deref().and_then(AiAccess::parse) {
                Some(AiAccess::Off) => None,
                Some(own) => Some(own),
                None => ai.access,
            };
            let Some(access) = access else { continue };
            let base = |id: String, title: String, kind: SourceKind, start: String| FileSource {
                id,
                title,
                kind,
                server: server.map(|s| s.id.clone()),
                module: module_key.clone(),
                mount: false,
                start,
                mount_point: None,
                ai: access,
                connect,
                hidden: ai.hidden,
                summaries: ai.summaries,
                max_age_hours: ai.max_age_hours,
                max_file_size_mb: ai.max_file_size_mb,
            };
            match &m.kind {
                ModuleKind::Files {
                    name, path, protocol, ..
                } if server.is_some() => list.push(base(
                    match name {
                        Some(n) => format!("files:{}/{n}", c.name()),
                        None => format!("files:{}", c.name()),
                    },
                    format!("{} · {module_key}", c.name()),
                    if *protocol == FileProtocol::Scp {
                        SourceKind::Scp
                    } else {
                        SourceKind::Sftp
                    },
                    mine.path
                        .as_deref()
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map_or_else(|| path.clone().unwrap_or_default(), str::to_owned),
                )),
                ModuleKind::Mount { path, .. } if server.is_some() => list.push(FileSource {
                    mount: true,
                    mount_point: server
                        .and_then(|s| view.mount_path(s))
                        .map(|p| p.to_string_lossy().into_owned()),
                    ..base(
                        format!("files:{}/mount", c.name()),
                        format!("{} · mount", c.name()),
                        SourceKind::Sftp,
                        server
                            .and_then(|s| view.mount_remote_path(s))
                            .unwrap_or_else(|| path.clone()),
                    )
                }),
                ModuleKind::Folder(folder) => list.push(FileSource {
                    // a connection without SSH: nothing to tick for Connect
                    connect: true,
                    ..base(
                        format!("local:{}/{}", c.name(), folder.name),
                        format!("{} · {}", c.name(), folder.name),
                        SourceKind::Local,
                        molecp_platform::paths::expand_tilde(folder.path.trim())
                            .to_string_lossy()
                            .into_owned(),
                    )
                }),
                _ => {}
            }
        }
    }
    list
}

/// Refuses a local path that passes a symbolic link below the source's root. `relative_path` only checks the text
/// (`..`); `File::open` follows links – a link inside a shared folder (e.g. from a cloned repository: `docs ->
/// /Users/u`) let an assistant read files outside the folder (audit 2026-11-30, ADR 0046). The walk never lists or
/// follows links either. The root itself is the user's choice and may be a link.
fn no_symlink_below(root: &str, relative: &str) -> Result<(), String> {
    let mut current = std::path::PathBuf::from(root);
    for part in relative.split('/').filter(|p| !p.is_empty()) {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "{relative}: symbolic links are not followed (“{}” is a link)",
                    current.display()
                ));
            }
            Ok(_) => {}
            Err(_) => return Ok(()), // missing: the read reports it
        }
    }
    Ok(())
}

/// A path component an assistant may not see: hidden names (“.env”, “.ssh”) unless the module shares them.
fn hidden_component(relative: &str) -> bool {
    relative.split('/').any(|c| c.starts_with('.'))
}

/// Is `path` on a network / FUSE mount (or the mount folder of MoleCP)? Decided from the mount table and the
/// path text only – no file system call on the path (a dead mount would block it).
pub fn on_remote_mount(path: &str, mount_base: &str) -> Option<String> {
    let base = molecp_platform::paths::expand_tilde(mount_base.trim());
    let base = base.to_string_lossy();
    if !base.is_empty() && (path == base || path.starts_with(&format!("{}/", base.trim_end_matches('/')))) {
        return Some(format!("{path} is inside the MoleCP mount folder"));
    }
    let table = molecp_platform::mounts::mounts().unwrap_or_default();
    table
        .iter()
        .filter(|m| m.mount_point != "/" && REMOTE_FS.iter().any(|t| m.fs_type.contains(t)))
        .find(|m| path == m.mount_point || path.starts_with(&format!("{}/", m.mount_point.trim_end_matches('/'))))
        .map(|m| format!("{path} is on a network mount ({}, {})", m.mount_point, m.fs_type))
}

/// Access state of one source.
#[derive(Debug, Clone)]
struct Access {
    /// Absolute root (remote: resolved at access).
    root: String,
    since: i64,
    /// "Yes, ask once per session" was answered for this session.
    summaries_allowed: bool,
}

/// What AI Assistants → Sources shows of a source.
#[derive(Debug, Clone)]
pub struct SourceState {
    pub source: FileSource,
    pub accessed: bool,
    /// Unix seconds of the access.
    pub since: Option<i64>,
    pub busy: Option<String>,
    pub catalog: Option<FileCatalog>,
}

type ChangeHook = Box<dyn Fn() + Send + Sync>;

/// File access of the app (one per app run).
pub struct FileAccess {
    app: Arc<dyn TunnelInfo>,
    remote: Arc<dyn RemoteFiles>,
    dir: PathBuf,
    access: Mutex<HashMap<String, Access>>,
    /// Sources with a walk / index running and what it does ("Reading folders…").
    busy: Mutex<HashMap<String, String>>,
    /// One walk / catalog write per source at a time.
    writing: Mutex<HashSet<String>>,
    on_change: Mutex<Option<ChangeHook>>,
}

impl std::fmt::Debug for FileAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileAccess")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

fn arg<'a>(arguments: &'a Value, key: &str) -> Option<&'a str> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn arg_usize(arguments: &Value, key: &str) -> Option<usize> {
    arguments
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
}

impl FileAccess {
    /// `dir`: the catalog folder (the file catalogs live next to the database catalogs).
    pub fn new(app: Arc<dyn TunnelInfo>, remote: Arc<dyn RemoteFiles>, dir: PathBuf) -> Self {
        Self {
            app,
            remote,
            dir,
            access: Mutex::new(HashMap::new()),
            busy: Mutex::new(HashMap::new()),
            writing: Mutex::new(HashSet::new()),
            on_change: Mutex::new(None),
        }
    }

    pub fn set_on_change(&self, hook: ChangeHook) {
        *locked(&self.on_change) = Some(hook);
    }

    fn changed(&self) {
        if let Some(hook) = locked(&self.on_change).as_ref() {
            hook();
        }
    }

    // MARK: Catalog files

    fn path(&self, id: &str) -> PathBuf {
        let name: String = id
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || "-_.".contains(c) {
                    c
                } else {
                    '@'
                }
            })
            .collect();
        self.dir.join(format!("{}{name}.json", pure::FILE_PREFIX))
    }

    pub fn load(&self, id: &str) -> Option<FileCatalog> {
        let text = std::fs::read_to_string(self.path(id)).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn save(&self, catalog: &FileCatalog) -> Result<(), String> {
        molecp_platform::fs::create_private_dir(&self.dir).map_err(|e| format!("Catalog folder: {e}"))?;
        let text = serde_json::to_string(catalog).map_err(|e| e.to_string())?;
        molecp_platform::fs::write_private(&self.path(&catalog.source), text.as_bytes())
            .map_err(|e| format!("Could not save the file catalog: {e}"))
    }

    /// "Clear" in AI Assistants → Sources: deletes the catalog file (metadata, hashes, summaries).
    pub fn clear(&self, id: &str) {
        let _ = std::fs::remove_file(self.path(id));
        self.changed();
    }

    /// "Clear summaries": keeps metadata and hashes. Returns how many were removed.
    pub fn clear_summaries(&self, id: &str) -> Result<usize, String> {
        let _writing = self.write_guard(id)?;
        let Some(mut catalog) = self.load(id) else { return Ok(0) };
        let count = catalog.clear_summaries();
        self.save(&catalog)?;
        self.changed();
        Ok(count)
    }

    /// Every file catalog file (also of sources that no longer exist – "Clear all").
    pub fn clear_all(&self) {
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for e in entries.filter_map(Result::ok) {
                if e.file_name().to_string_lossy().starts_with(pure::FILE_PREFIX) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.changed();
    }

    // MARK: Sources and access

    pub fn source(&self, id: &str) -> Result<FileSource, String> {
        sources(self.app.as_ref())
            .into_iter()
            .find(|s| s.id.eq_ignore_ascii_case(id.trim()))
            .ok_or_else(|| format!("{UNKNOWN_SOURCE} “{id}” – call list_file_sources"))
    }

    /// Accessed now (a remote session may have ended on its own – network change, key removed).
    pub fn is_accessed(&self, source: &FileSource) -> bool {
        let known = locked(&self.access).contains_key(&source.id);
        if known && source.kind != SourceKind::Local && !self.remote.is_open(&source.id) {
            locked(&self.access).remove(&source.id);
            return false;
        }
        known
    }

    pub fn states(&self) -> Vec<SourceState> {
        let busy = locked(&self.busy).clone();
        sources(self.app.as_ref())
            .into_iter()
            .map(|source| SourceState {
                accessed: self.is_accessed(&source),
                since: locked(&self.access).get(&source.id).map(|a| a.since),
                busy: busy.get(&source.id).cloned(),
                catalog: self.load(&source.id),
                source,
            })
            .collect()
    }

    /// [`Self::states`] without the stored metadata – no catalog file is read (Connect and the menu bar refresh it
    /// on every engine event, ADR 0066).
    pub fn access_states(&self) -> Vec<SourceState> {
        let busy = locked(&self.busy).clone();
        sources(self.app.as_ref())
            .into_iter()
            .map(|source| SourceState {
                accessed: self.is_accessed(&source),
                since: locked(&self.access).get(&source.id).map(|a| a.since),
                busy: busy.get(&source.id).cloned(),
                catalog: None,
                source,
            })
            .collect()
    }

    fn root(&self, source: &FileSource) -> Option<String> {
        locked(&self.access).get(&source.id).map(|a| a.root.clone())
    }

    fn require_access(&self, source: &FileSource) -> Result<String, String> {
        if !self.is_accessed(source) {
            return Err(format!(
                "{} is not accessed – call access_files first (the user has to allow it).",
                source.id
            ));
        }
        self.root(source)
            .ok_or_else(|| format!("{} is not accessed", source.id))
    }

    /// [`Self::require_access`] for an assistant: also its own permission (ADR 0076) – the source may be open because
    /// the user or another assistant opened it.
    fn require_grant(&self, source: &FileSource, asker: &Asker<'_>) -> Result<String, String> {
        if self.is_accessed(source) {
            asker.allow(&source.target(true))?;
        }
        self.require_access(source)
    }

    /// Opens the source without asking (the user clicked "Access" in the app) and refreshes stale metadata.
    pub fn access_by_user(&self, id: &str) -> Result<String, String> {
        let source = self.source(id)?;
        self.open(&source)?;
        self.refresh_if_stale(&source)
    }

    /// "End access".
    pub fn end_access(&self, id: &str) {
        locked(&self.access).remove(id);
        if !id.starts_with("local:") {
            self.remote.close(id);
        }
        self.changed();
    }

    /// Ends every access (app quits).
    pub fn end_all(&self) {
        let ids: Vec<String> = locked(&self.access).keys().cloned().collect();
        for id in ids {
            self.end_access(&id);
        }
    }

    fn open(&self, source: &FileSource) -> Result<String, String> {
        if self.is_accessed(source) {
            return self.root(source).ok_or_else(|| "not accessed".into());
        }
        if source.ai == AiAccess::Off {
            return Err(format!("{} is not shared with AI assistants (ai: off)", source.title));
        }
        let root = match source.kind {
            SourceKind::Local => {
                let settings = self.app.settings();
                if let Some(problem) = on_remote_mount(&source.start, &settings.mount_base) {
                    return Err(format!(
                        "{problem} – local folders must not be on a mount (it could hang)"
                    ));
                }
                let path = Path::new(&source.start);
                if !path.is_absolute() {
                    return Err(format!("{}: the folder must be an absolute path", source.title));
                }
                match std::fs::metadata(path) {
                    Ok(m) if m.is_dir() => source.start.trim_end_matches('/').to_owned(),
                    Ok(_) => return Err(format!("{} is not a folder", source.start)),
                    Err(e) => return Err(format!("{}: {e}", source.start)),
                }
            }
            SourceKind::Sftp | SourceKind::Scp => {
                let server = source.server.clone().unwrap_or_default();
                let home = self.remote.open(
                    &source.id,
                    &server,
                    &source.module,
                    source.mount,
                    source.kind == SourceKind::Scp,
                )?;
                let start = source.start.trim();
                if start.is_empty() || start == "~" {
                    home
                } else if let Some(rest) = start.strip_prefix("~/") {
                    join(&home, rest)
                } else if start.starts_with('/') {
                    start.trim_end_matches('/').to_owned()
                } else {
                    join(&home, start)
                }
            }
        };
        let root = if root.is_empty() { "/".to_owned() } else { root };
        locked(&self.access).insert(
            source.id.clone(),
            Access {
                root: root.clone(),
                since: now(),
                summaries_allowed: false,
            },
        );
        self.changed();
        Ok(root)
    }

    fn refresh_if_stale(&self, source: &FileSource) -> Result<String, String> {
        let root = self.require_access(source)?;
        let max_age = source
            .max_age_hours
            .unwrap_or_else(|| self.app.settings().file_catalog_max_age_hours);
        let catalog = self.load(&source.id).filter(|c| c.root == root);
        match catalog {
            Some(c) if !c.is_stale(now(), max_age) => Ok(format!(
                "Access to {} granted. Metadata from {} ({} entries) – not older than {max_age} h, so it was kept \
                 (refresh_files reads it again).",
                source.title,
                pure::date(c.updated),
                c.entries.len()
            )),
            _ => {
                let c = self.walk(source, "", false)?;
                Ok(format!(
                    "Access to {} granted. Metadata read now: {} entries{}.",
                    source.title,
                    c.entries.len(),
                    c.limit
                        .as_ref()
                        .map(|l| format!(" (stopped early: {l})"))
                        .unwrap_or_default()
                ))
            }
        }
    }

    // MARK: Walk

    fn write_guard(&self, id: &str) -> Result<WriteGuard<'_>, String> {
        if !locked(&self.writing).insert(id.to_owned()) {
            return Err(format!("{id} is being read right now – try again in a moment"));
        }
        Ok(WriteGuard {
            access: self,
            id: id.to_owned(),
        })
    }

    fn set_busy(&self, id: &str, text: Option<&str>) {
        match text {
            Some(t) => locked(&self.busy).insert(id.to_owned(), t.to_owned()),
            None => locked(&self.busy).remove(id),
        };
        self.changed();
    }

    fn list_dir(&self, source: &FileSource, abs: &str, mounts: &[String]) -> Result<Vec<Listed>, String> {
        if source.kind != SourceKind::Local {
            return self.remote.list(&source.id, abs);
        }
        if mounts.iter().any(|m| m == abs) {
            return Ok(Vec::new()); // a mount point inside the folder – never entered
        }
        let entries = std::fs::read_dir(abs).map_err(|e| format!("{abs}: {e}"))?;
        let mut list = Vec::new();
        for e in entries.filter_map(Result::ok) {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !molecp_ssh::sftp::path::is_safe_name(&name) {
                continue;
            }
            // DirEntry::metadata does not follow symbolic links
            let Ok(meta) = e.metadata() else { continue };
            let kind = if meta.file_type().is_symlink() {
                ListedKind::Link
            } else if meta.is_dir() {
                ListedKind::Dir
            } else if meta.is_file() {
                ListedKind::File
            } else {
                ListedKind::Other
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_secs()).ok());
            list.push(Listed {
                name,
                kind,
                size: (kind == ListedKind::File).then_some(meta.len()),
                modified,
            });
        }
        Ok(list)
    }

    /// Reads the metadata below `prefix` (breadth first, limits) and merges it into the catalog; `checksums` also
    /// hashes files without a current hash afterwards.
    pub fn walk(&self, source: &FileSource, prefix: &str, checksums: bool) -> Result<FileCatalog, String> {
        let root = self.require_access(source)?;
        let _writing = self.write_guard(&source.id)?;
        self.set_busy(&source.id, Some("Reading folders…"));
        let result = self.walk_now(source, &root, prefix, checksums);
        self.set_busy(&source.id, None);
        result
    }

    fn walk_now(&self, source: &FileSource, root: &str, prefix: &str, checksums: bool) -> Result<FileCatalog, String> {
        let mounts: Vec<String> = if source.kind == SourceKind::Local {
            molecp_platform::mounts::mounts()
                .unwrap_or_default()
                .into_iter()
                .filter(|m| m.mount_point != "/")
                .map(|m| m.mount_point)
                .collect()
        } else {
            Vec::new()
        };
        let started = Instant::now();
        let mut fresh = Vec::new();
        let mut limit = None;
        let mut queue = std::collections::VecDeque::from([(prefix.to_owned(), 0usize)]);
        let mut first = true;
        while let Some((dir, depth)) = queue.pop_front() {
            if started.elapsed() > WALK_TIME {
                limit = Some("time limit".to_owned());
                break;
            }
            let children = match self.list_dir(source, &join(root, &dir), &mounts) {
                Ok(c) => c,
                Err(e) if first => return Err(e),
                Err(e) => {
                    limit.get_or_insert(format!("not readable: {dir} ({e})"));
                    continue;
                }
            };
            first = false;
            for child in children {
                // hidden files and folders (“.env”, “.ssh”) stay out unless the module shares them
                if !source.hidden && child.name.starts_with('.') {
                    continue;
                }
                let path = if dir.is_empty() {
                    child.name.clone()
                } else {
                    format!("{dir}/{}", child.name)
                };
                let kind = match child.kind {
                    ListedKind::File => EntryKind::File,
                    ListedKind::Dir => EntryKind::Dir,
                    ListedKind::Link => EntryKind::Link,
                    ListedKind::Other => EntryKind::Other,
                };
                if kind == EntryKind::Dir {
                    if depth + 1 < MAX_DEPTH {
                        queue.push_back((path.clone(), depth + 1));
                    } else {
                        limit.get_or_insert(format!("folder depth {MAX_DEPTH}"));
                    }
                }
                fresh.push(FileEntry::new(path, kind, child.size, child.modified));
                if fresh.len() >= MAX_ENTRIES {
                    limit = Some(format!("{MAX_ENTRIES} entries"));
                    queue.clear();
                    break;
                }
            }
        }
        let mut catalog = self
            .load(&source.id)
            .filter(|c| c.root == root)
            .unwrap_or_else(|| FileCatalog::new(&source.id, &source.title, root));
        catalog.title.clone_from(&source.title);
        catalog.merge(prefix, fresh, now(), limit);
        self.save(&catalog)?;
        self.changed();
        if checksums {
            self.set_busy(&source.id, Some("Computing checksums…"));
            self.index(source, root, &mut catalog, prefix);
            self.save(&catalog)?;
            self.changed();
        }
        Ok(catalog)
    }

    /// SHA-256 of the files below `prefix` that have none (or an outdated one), up to the size / time / byte limits.
    fn index(&self, source: &FileSource, root: &str, catalog: &mut FileCatalog, prefix: &str) {
        let started = Instant::now();
        let mut spent: u64 = 0;
        let todo: Vec<(String, Option<u64>, Option<i64>)> = catalog
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::File && e.current_hash().is_none())
            .filter(|e| prefix.is_empty() || e.path.starts_with(&format!("{prefix}/")))
            .filter(|e| e.size.is_some_and(|s| s <= HASH_LIMIT))
            .map(|e| (e.path.clone(), e.size, e.modified))
            .collect();
        for (path, size, modified) in todo {
            if started.elapsed() > INDEX_TIME || spent > INDEX_BYTES {
                catalog.limit = Some("checksum limit reached (time or size) – run it again for the rest".into());
                break;
            }
            let mut hash = ContentHash::default();
            let mut count: u64 = 0;
            let read = self.read_raw(source, &join(root, &path), &mut |chunk| {
                hash.update(chunk);
                count += u64::try_from(chunk.len()).unwrap_or(u64::MAX);
                count <= HASH_LIMIT
            });
            if read.is_ok() && count <= HASH_LIMIT {
                catalog.set_hash(&path, size, modified, hash.finish());
            }
            spent += count;
        }
    }

    fn read_raw(&self, source: &FileSource, abs: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        if source.kind != SourceKind::Local {
            // stops with the AI assistant's call (`crate::cancel`) – a large SCP / SFTP read
            let mut sink = |chunk: &[u8]| !crate::cancel::requested() && sink(chunk);
            return self.remote.read(&source.id, abs, &mut sink);
        }
        let mut file = std::fs::File::open(abs).map_err(|e| format!("{abs}: {e}"))?;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buffer).map_err(|e| format!("{abs}: {e}"))?;
            if n == 0 || !sink(&buffer[..n]) {
                return Ok(());
            }
        }
    }

    fn stat(&self, source: &FileSource, abs: &str) -> Result<Listed, String> {
        if source.kind != SourceKind::Local {
            return self.remote.stat(&source.id, abs);
        }
        let meta = std::fs::metadata(abs).map_err(|e| format!("{abs}: {e}"))?;
        Ok(Listed {
            name: String::new(),
            kind: if meta.is_dir() {
                ListedKind::Dir
            } else if meta.is_file() {
                ListedKind::File
            } else {
                ListedKind::Other
            },
            size: Some(meta.len()),
            modified: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_secs()).ok()),
        })
    }

    /// A path of the assistant → relative to the source's root: `~` (local), a local mount path (mount sources),
    /// absolute paths below the root, relative paths.
    fn resolve(source: &FileSource, root: &str, path: &str) -> Result<String, String> {
        let path = path.trim();
        let expanded = if path == "~" || path.starts_with("~/") {
            molecp_platform::paths::expand_tilde(path)
                .to_string_lossy()
                .into_owned()
        } else {
            path.to_owned()
        };
        if let Some(mount) = &source.mount_point
            && let Some(rel) = below_mount(&expanded, mount)
        {
            return Self::visible(source, rel);
        }
        let path = if source.kind == SourceKind::Local {
            &expanded
        } else {
            path
        };
        let rel = relative_path(root, path)?;
        if source.kind == SourceKind::Local {
            no_symlink_below(root, &rel)?;
        }
        Self::visible(source, rel)
    }

    /// Hidden names are refused unless the module shares them (`hidden-files: yes`).
    fn visible(source: &FileSource, rel: String) -> Result<String, String> {
        if !source.hidden && hidden_component(&rel) {
            return Err(format!(
                "{rel}: hidden files and folders are not shared by {} (module option “hidden files”)",
                source.title
            ));
        }
        Ok(rel)
    }

    // MARK: Tools

    /// One file tool of the MCP server (`isError` answers are `Err`).
    pub fn call(&self, name: &str, arguments: &Value, asker: &Asker<'_>) -> Result<FileAnswer, String> {
        let answer = match name {
            "list_file_sources" => Ok(self.sources_text()),
            "find_files" => self.find_text(arg(arguments, "keywords").unwrap_or_default(), arg(arguments, "source")),
            "file_info" => {
                let source = self.source(arg(arguments, "source").unwrap_or_default())?;
                self.info_text(&source, arg(arguments, "path").unwrap_or_default())
            }
            "access_files" => {
                let source = self.source(arg(arguments, "source").unwrap_or_default())?;
                self.access_for_assistant(&source, asker)
            }
            "list_files" => {
                let source = self.source(arg(arguments, "source").unwrap_or_default())?;
                let recursive = arguments.get("recursive").and_then(Value::as_bool) == Some(true);
                self.list_text(&source, arg(arguments, "path").unwrap_or_default(), recursive, asker)
            }
            "read_file" => {
                let source = self.source(arg(arguments, "source").unwrap_or_default())?;
                return self.read(
                    &source,
                    arg(arguments, "path").unwrap_or_default(),
                    arg_usize(arguments, "offset").unwrap_or(0),
                    arg_usize(arguments, "length").unwrap_or(pure::DEFAULT_READ_CHARS),
                    asker,
                );
            }
            "refresh_files" => {
                let source = self.source(arg(arguments, "source").unwrap_or_default())?;
                let checksums = arguments.get("checksums").and_then(Value::as_bool) == Some(true);
                self.refresh_text(&source, arg(arguments, "path").unwrap_or_default(), checksums, asker)
            }
            "save_file_summary" => {
                let source = self.source(arg(arguments, "source").unwrap_or_default())?;
                self.save_summary(
                    &source,
                    arg(arguments, "path").unwrap_or_default(),
                    arg(arguments, "sha256").unwrap_or_default(),
                    arguments.get("summary").and_then(Value::as_str).unwrap_or_default(),
                    asker,
                )
            }
            _ => Err(format!("Unknown file tool {name}")),
        };
        answer.map(FileAnswer::from)
    }

    fn sources_text(&self) -> String {
        let states = self.states();
        // like list_servers (ADR 0025): connections ticked for Connect, local folders and accessed sources; the others
        // only when the user names them (every converted connection has a files module – jump hosts included)
        let offered = |s: &&SourceState| s.source.ai != AiAccess::Off;
        let shared: Vec<&SourceState> = states
            .iter()
            .filter(offered)
            .filter(|s| s.source.connect || s.accessed)
            .collect();
        let others = states.iter().filter(offered).count() - shared.len();
        if shared.is_empty() && others == 0 {
            return "No file sources. The user shares folders in MoleCP (Connections): “AI assistants” in a Files or \
                    Mount module, or a connection with a Local folder module."
                .into();
        }
        let mut text = String::from("File sources (id – kind – state – stored metadata):\n");
        for s in shared {
            let source = &s.source;
            let mut notes = Vec::new();
            if source.ai == AiAccess::Named {
                notes.push("explicit only – use it only when the user names it");
            }
            if !source.connect {
                notes.push("not ticked for Connect – the user may have no access");
            }
            let catalog = s.catalog.as_ref().map_or_else(
                || "none".to_owned(),
                |c| {
                    format!(
                        "{} entries from {}, {} summaries",
                        c.entries.len(),
                        if c.updated == 0 {
                            "never".to_owned()
                        } else {
                            pure::date(c.updated)
                        },
                        c.summary_count()
                    )
                },
            );
            let _ = writeln!(
                text,
                "- {} – {} – {} – {catalog}{}",
                source.id,
                source.kind.as_str(),
                if s.accessed { "accessed" } else { "not accessed" },
                if notes.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", notes.join("; "))
                }
            );
        }
        if others > 0 {
            let _ = writeln!(
                text,
                "({others} more of connections not ticked for Connect – use one only when the user names it: \
                 files:<connection> or files:<connection>/mount)"
            );
        }
        text.push_str(
            "\nfind_files searches the stored metadata without access; reading needs access_files (the user decides).",
        );
        text
    }

    fn find_text(&self, keywords: &str, only: Option<&str>) -> Result<String, String> {
        if keywords.is_empty() {
            return Err("keywords are required".into());
        }
        let catalogs: Vec<FileCatalog> = sources(self.app.as_ref())
            .into_iter()
            .filter(|s| (s.ai == AiAccess::Auto && s.connect) || only.is_some_and(|o| o.eq_ignore_ascii_case(&s.id)))
            .filter(|s| only.is_none_or(|o| o.eq_ignore_ascii_case(&s.id)))
            .filter_map(|s| self.load(&s.id))
            .collect();
        let hits = pure::search(&catalogs, keywords, 30);
        if hits.is_empty() {
            return Ok(format!(
                "No stored file matches “{keywords}”. The metadata of a source is stored after access_files (or \
                 refresh_files); sources never accessed are not searchable."
            ));
        }
        let mut text = format!("Files matching “{keywords}” (source – entry):\n");
        for (catalog, entry) in hits {
            let _ = writeln!(text, "- {} – {}", catalog.source, pure::entry_line(entry));
            if let Some(summary) = &entry.summary {
                let short: String = summary.text.chars().take(200).collect();
                let _ = writeln!(text, "    summary: {short}");
            }
        }
        Ok(text)
    }

    /// Size and SHA-256 of a file as the catalog stores them after a read – for the MCP activity log (ADR 0040), never
    /// the content.
    pub fn file_version(&self, source_id: &str, path: &str) -> Option<(Option<u64>, Option<String>)> {
        let source = self.source(source_id).ok()?;
        let catalog = self.load(&source.id)?;
        let rel = Self::resolve(&source, &catalog.root, path).ok()?;
        let entry = catalog.entry(&rel)?;
        Some((entry.size, entry.current_hash().map(str::to_owned)))
    }

    fn info_text(&self, source: &FileSource, path: &str) -> Result<String, String> {
        let catalog = self
            .load(&source.id)
            .ok_or_else(|| format!("No stored metadata for {} – call access_files", source.id))?;
        let rel = Self::resolve(source, &catalog.root, path)?;
        let entry = catalog
            .entry(&rel)
            .ok_or_else(|| format!("{rel} is not in the stored metadata of {} (refresh_files?)", source.id))?;
        Ok(pure::info_text(&catalog, entry))
    }

    fn access_for_assistant(&self, source: &FileSource, asker: &Asker<'_>) -> Result<String, String> {
        if source.ai == AiAccess::Off && !self.is_accessed(source) {
            return Err(format!("{} is not shared with AI assistants", source.title));
        }
        let accessed = self.is_accessed(source);
        let target = source.target(accessed);
        asker.allow(&target)?;
        if !accessed {
            self.open(source)?;
            asker.opened(&target);
        }
        self.refresh_if_stale(source)
    }

    fn list_text(&self, source: &FileSource, path: &str, recursive: bool, asker: &Asker<'_>) -> Result<String, String> {
        let root = self.require_grant(source, asker)?;
        let rel = Self::resolve(source, &root, path)?;
        let catalog = self.load(&source.id).filter(|c| c.root == root);
        let known = catalog.as_ref().is_some_and(|c| {
            c.updated > 0 && (rel.is_empty() || c.entries.iter().any(|e| e.path.starts_with(&format!("{rel}/"))))
        });
        let catalog = match catalog {
            Some(c) if known => c,
            _ => self.walk(source, &rel, false)?,
        };
        Ok(pure::listing_text(&catalog, &rel, recursive))
    }

    fn refresh_text(
        &self,
        source: &FileSource,
        path: &str,
        checksums: bool,
        asker: &Asker<'_>,
    ) -> Result<String, String> {
        let root = self.require_grant(source, asker)?;
        let rel = Self::resolve(source, &root, path)?;
        let catalog = self.walk(source, &rel, checksums)?;
        Ok(format!(
            "{} read again{}: {} entries, {} files with a current checksum{}.",
            if rel.is_empty() {
                source.title.clone()
            } else {
                join(&catalog.root, &rel)
            },
            if checksums { " with checksums" } else { "" },
            catalog.entries.len(),
            catalog.hashed_count(),
            catalog
                .limit
                .as_ref()
                .map(|l| format!(" (stopped early: {l})"))
                .unwrap_or_default()
        ))
    }

    /// Reads a file and stores its SHA-256 (the whole file is read for it, up to `HASH_LIMIT`): a text window, or the
    /// whole image / binary file as an attachment – up to the read limit (module `max-file-size`, else Settings →
    /// MCP; ADR 0037, amended 2026-11-29). Above it only the metadata goes back.
    pub fn read(
        &self,
        source: &FileSource,
        path: &str,
        offset: usize,
        length: usize,
        asker: &Asker<'_>,
    ) -> Result<FileAnswer, String> {
        let root = self.require_grant(source, asker)?;
        let rel = Self::resolve(source, &root, path)?;
        if rel.is_empty() {
            return Err("That is the source's root folder – name a file".into());
        }
        let abs = join(&root, &rel);
        let stat = self.stat(source, &abs)?;
        if stat.kind == ListedKind::Dir {
            return Err(format!("{abs} is a folder – use list_files"));
        }
        let limit = pure::read_limit_bytes(source.max_file_size_mb, self.app.settings().file_read_max_mb);
        let limit_mb = limit / (1024 * 1024);
        let mut hash = ContentHash::default();
        let mut data: Vec<u8> = Vec::new();
        let mut total: u64 = 0;
        let hashable = stat.size.is_none_or(|s| s <= HASH_LIMIT);
        self.read_raw(source, &abs, &mut |chunk| {
            total += u64::try_from(chunk.len()).unwrap_or(u64::MAX);
            if hashable {
                hash.update(chunk);
            }
            // one byte more than the limit: tells "exactly the limit" from "larger"
            if data.len() <= limit {
                let room = limit + 1 - data.len();
                data.extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
            (hashable && total <= HASH_LIMIT) || data.len() <= limit
        })?;
        let complete = u64::try_from(data.len()).unwrap_or(u64::MAX) == total && data.len() <= limit;
        data.truncate(limit);
        let sha = (hashable && total <= HASH_LIMIT).then(|| hash.finish());
        if let Some(sha) = &sha
            && let Ok(_writing) = self.write_guard(&source.id)
        {
            let mut catalog = self
                .load(&source.id)
                .filter(|c| c.root == root)
                .unwrap_or_else(|| FileCatalog::new(&source.id, &source.title, &root));
            catalog.set_hash(&rel, stat.size.or(Some(total)), stat.modified, sha.clone());
            let _ = self.save(&catalog);
            self.changed();
        }
        let mut text = format!("{abs} ({}", pure::size_text(stat.size.or(Some(total))));
        if let Some(m) = stat.modified {
            let _ = write!(text, ", modified {}", pure::date(m));
        }
        let _ = writeln!(
            text,
            ")\nsha256: {}",
            sha.as_deref()
                .unwrap_or("not computed (file larger than the checksum limit)")
        );
        let kind = pure::content_kind(&rel, &data);
        if kind != pure::FileContent::Text {
            let mime = match kind {
                pure::FileContent::Image(m) | pure::FileContent::Binary(m) => m,
                pure::FileContent::Text => "",
            };
            if !complete {
                let _ = writeln!(
                    text,
                    "{mime} file larger than the read limit of {limit_mb} MB – metadata only. The user can raise the \
                     limit in MoleCP (AI Assistants → Access, or the module's max file size)."
                );
                return Ok(text.into());
            }
            let attachment = pure::Attachment::of(kind, &source.id, &rel, data);
            let _ = writeln!(
                text,
                "{mime} file – {}",
                if attachment.as_ref().is_some_and(pure::Attachment::is_image) {
                    "attached as an image."
                } else {
                    "attached as an embedded file; open it in your work environment."
                }
            );
            return Ok(FileAnswer { text, attachment });
        }
        let (window, next) = pure::text_window(&data, offset, length);
        let _ = writeln!(
            text,
            "Characters {offset}…{}{}:\n---",
            offset + window.chars().count(),
            match next {
                Some(n) => format!(" (more: read again with offset {n})"),
                None if !complete => format!(" (only the first {limit_mb} MB can be read – the read limit)"),
                None => " (end of file)".to_owned(),
            }
        );
        text.push_str(&window);
        Ok(text.into())
    }

    fn save_summary(
        &self,
        source: &FileSource,
        path: &str,
        sha256: &str,
        summary: &str,
        asker: &Asker<'_>,
    ) -> Result<String, String> {
        let root = self.require_grant(source, asker)?;
        let rel = Self::resolve(source, &root, path)?;
        let text = pure::check_summary(summary)?;
        let allowed_for_session = locked(&self.access)
            .get(&source.id)
            .is_some_and(|a| a.summaries_allowed);
        // the module's policy wins over the general setting (it may differ per connection – customer data)
        let general = self.app.settings().file_summaries;
        let consent = match source.summaries {
            Some(SummaryPolicy::Never) => Some(SummaryConsent::Never),
            Some(SummaryPolicy::Session) => Some(SummaryConsent::Session),
            Some(SummaryPolicy::Always) => Some(SummaryConsent::Always),
            None => general,
        };
        let allowed = match consent {
            Some(SummaryConsent::Never) => false,
            Some(SummaryConsent::Always) => true,
            Some(SummaryConsent::Session) if allowed_for_session => true,
            Some(SummaryConsent::Session) | None => {
                let answer = {
                    let _dialog = locked(asker.dialog);
                    asker
                        .approver
                        .ask_summary_consent(&source.title, consent.is_none(), asker.caller.client)
                };
                let decided = match answer {
                    SummaryAnswer::Always => Some(SummaryConsent::Always),
                    SummaryAnswer::Session => Some(SummaryConsent::Session),
                    SummaryAnswer::Never => Some(SummaryConsent::Never),
                    SummaryAnswer::NotNow => None,
                };
                if consent.is_none()
                    && let Some(choice) = decided
                {
                    self.app.update_settings(&mut |s| s.file_summaries = Some(choice));
                }
                let ok = matches!(answer, SummaryAnswer::Always | SummaryAnswer::Session);
                if ok && let Some(a) = locked(&self.access).get_mut(&source.id) {
                    a.summaries_allowed = true;
                }
                ok
            }
        };
        if !allowed {
            return Err(format!(
                "The user does not allow storing summaries{} ({}).",
                if consent == Some(SummaryConsent::Never) {
                    ""
                } else {
                    " now"
                },
                if source.summaries.is_some() {
                    "set in the module of the connection"
                } else {
                    "MoleCP → AI Assistants → Access"
                }
            ));
        }
        let _writing = self.write_guard(&source.id)?;
        let mut catalog = self
            .load(&source.id)
            .filter(|c| c.root == root)
            .ok_or_else(|| format!("No stored metadata for {} – read the file first", source.id))?;
        catalog.set_summary(&rel, sha256, text, now(), asker.caller.client.map(str::to_owned))?;
        self.save(&catalog)?;
        self.changed();
        Ok(format!(
            "Summary of {} stored (local file catalog of the user; bound to this version).",
            join(&root, &rel)
        ))
    }
}

/// Releases the per-source write slot.
struct WriteGuard<'a> {
    access: &'a FileAccess,
    id: String,
}

impl Drop for WriteGuard<'_> {
    fn drop(&mut self) {
        locked(&self.access.writing).remove(&self.id);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn mount_folder_is_refused() {
        let base = std::env::temp_dir().join("molecp-mnt-test");
        let base = base.to_string_lossy();
        assert!(on_remote_mount(&format!("{base}/x"), &base).is_some());
        assert!(on_remote_mount(&format!("{base}x/y"), &base).is_none());
    }

    #[test]
    fn links_below_the_root_are_refused() {
        let dir = std::env::temp_dir().join(format!("molecp-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shared/sub")).unwrap();
        std::fs::create_dir_all(dir.join("outside")).unwrap();
        std::fs::write(dir.join("outside/secret.txt"), "x").unwrap();
        std::fs::write(dir.join("shared/sub/ok.txt"), "x").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("outside"), dir.join("shared/docs")).unwrap();
            std::os::unix::fs::symlink(dir.join("outside/secret.txt"), dir.join("shared/s.txt")).unwrap();
            let root = dir.join("shared").to_string_lossy().into_owned();
            assert!(no_symlink_below(&root, "docs/secret.txt").is_err());
            assert!(no_symlink_below(&root, "s.txt").is_err());
            assert!(no_symlink_below(&root, "sub/ok.txt").is_ok());
            assert!(no_symlink_below(&root, "missing/x").is_ok());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
