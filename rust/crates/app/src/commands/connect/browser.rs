//! File browser commands (ADR 0026): `{ server, sftp }` from the web view → the engine's browser key, the window
//! state (`BrowserState` in ui/src/lib/api.ts) and input checks. Remote names are untrusted in both directions:
//! every name the UI sends must pass `SFTPPath.isSafeName` before the engine sees it.

use molecp_core::models::{FileModuleEntry, ServerEntry, TUNNEL_SEPARATOR};
use molecp_engine::Snapshot;
use molecp_engine::browser::{BrowserInfo, BrowserState as EngineState, BrowserTarget, BrowserView};
use molecp_engine::servers::Catalog;
use molecp_engine::sessions::SessionStatus;
use molecp_ssh::sftp::path as rpath;
use serde::{Deserialize, Serialize};

use super::overview::browser_state_name;

/// `BrowserRef` of the UI.
#[derive(Debug, Clone, Deserialize)]
pub struct BrowserRef {
    pub server: String,
    #[serde(default)]
    pub sftp: bool,
}

/// The engine's browser key: the `-sftp` endpoint alias when asked for and the server has a mount module,
/// otherwise the server id (same rule as `Engine::open_browser`).
pub fn key_for(catalog: &Catalog, server: &str, sftp: bool) -> Result<String, String> {
    let (entry, target) = target_of(catalog, server, sftp)?;
    Ok(target.key(&entry))
}

/// The server and endpoint a UI reference means: `<server>+<name>` = that named files module (ADR 0048; the
/// separator of module keys – server ids never contain it), `sftp` = the mount endpoint, else the server's own login
/// (its unnamed files module).
pub fn target_of(catalog: &Catalog, server: &str, sftp: bool) -> Result<(ServerEntry, BrowserTarget), String> {
    let (id, module) = match server.split_once(TUNNEL_SEPARATOR) {
        Some((id, module)) => (id, Some(module)),
        None => (server, None),
    };
    let entry = catalog
        .selectable()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("Unknown server “{id}” – reload the connections"))?;
    let target = match module {
        Some(name) if entry.file_module(name).is_some() && name != FileModuleEntry::UNNAMED => {
            BrowserTarget::Files(name.to_owned())
        }
        Some(name) => return Err(format!("{id} has no files module “{name}” – reload the connections")),
        None if sftp => BrowserTarget::Mount,
        None => BrowserTarget::Files(FileModuleEntry::UNNAMED.to_owned()),
    };
    Ok((entry.clone(), target))
}

/// The UI reference (`server`, `sftp`) and a label of an open browser – the reverse of [`target_of`].
pub fn ref_of(info: &BrowserInfo) -> (String, bool, String) {
    let server = &info.server;
    if info.key == format!("{server}-sftp") {
        return (server.clone(), true, format!("{server} (SFTP)"));
    }
    if let Some(name) = info.key.strip_prefix(&format!("{server}-files-")) {
        return (
            format!("{server}{TUNNEL_SEPARATOR}{name}"),
            false,
            format!("{server} · {name}"),
        );
    }
    (server.clone(), false, server.clone())
}

/// Window label of a browser (Tauri labels allow only `a-zA-Z0-9-/:_`; server ids may contain dots).
pub fn window_label(key: &str) -> String {
    let safe: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    format!("browser-{safe}")
}

/// A remote name from the UI (rename, new folder, selection).
pub fn check_name(name: &str) -> Result<&str, String> {
    if rpath::is_safe_name(name) {
        Ok(name)
    } else {
        Err(format!(
            "Invalid name “{}” – no “/”, line breaks, “.” or “..”",
            name.escape_debug()
        ))
    }
}

pub fn check_names(names: &[String]) -> Result<(), String> {
    if names.is_empty() {
        return Err("Nothing selected".to_owned());
    }
    names.iter().try_for_each(|n| check_name(n).map(|_| ()))
}

/// A path typed into the path bar (absolute, `~`, or relative – resolved by the engine on the server).
pub fn check_remote_path(path: &str) -> Result<&str, String> {
    if path.contains('\0') || molecp_core::text::has_control_characters(path) || path.len() > 4096 {
        Err("Invalid path – no line breaks or control characters".to_owned())
    } else {
        Ok(path)
    }
}

/// Target folder of an upload: `None` = the current folder; an absolute remote path, or the name of a folder row
/// in the current folder.
pub fn upload_dir(current: &str, directory: Option<&str>) -> Result<Option<String>, String> {
    match directory.map(str::trim) {
        None | Some("") => Ok(None),
        Some(d) if d.starts_with('/') => check_remote_path(d).map(|d| Some(d.to_owned())),
        Some(d) => check_name(d).map(|d| Some(rpath::join(current, d))),
    }
}

/// Local paths from the OS (drop, open panel): absolute, one line each.
pub fn check_local_paths(paths: &[String]) -> Result<Vec<std::path::PathBuf>, String> {
    if paths.is_empty() {
        return Err("Nothing to upload".to_owned());
    }
    if paths.len() > 10_000 {
        return Err("Too many items – upload a folder instead".to_owned());
    }
    paths
        .iter()
        .map(|p| {
            let path = std::path::PathBuf::from(p);
            if path.is_absolute() && !p.contains('\0') && !molecp_core::text::has_control_characters(p) {
                Ok(path)
            } else {
                Err(format!("Not a local file path: {}", p.escape_debug()))
            }
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFileView {
    pub name: String,
    pub kind: &'static str,
    pub size: Option<u64>,
    pub modified: Option<u32>,
    pub permissions: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TransferView {
    pub title: String,
    pub detail: String,
    pub fraction: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NoticeView {
    pub text: String,
    pub failed: bool,
    pub revealable: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CopyTarget {
    pub server: String,
    pub sftp: bool,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStateView {
    pub state: &'static str,
    pub message: Option<String>,
    pub server_id: String,
    pub user: String,
    pub host_name: String,
    pub start_path: String,
    pub already_logged_in: bool,
    pub path: String,
    pub entries: Vec<RemoteFileView>,
    pub skipped_names: usize,
    pub loading: bool,
    pub can_go_back: bool,
    pub transfer: Option<TransferView>,
    pub notice: Option<NoticeView>,
    pub copy_targets: Vec<CopyTarget>,
}

/// Window state from the engine's view; `snapshot` adds the master state ("opens right away") and the other
/// connected browsers ("Copy to").
pub fn state_view(view: &BrowserView, snapshot: &Snapshot) -> BrowserStateView {
    let info = &view.info;
    let message = match &info.state {
        EngineState::Connecting { phase } => Some(phase.clone()),
        EngineState::Disconnected { message } => Some(message.clone()),
        EngineState::Idle | EngineState::Ready => None,
    };
    let already_logged_in = snapshot
        .sessions
        .iter()
        .any(|s| s.alias == info.endpoint.master && s.status == SessionStatus::Ready);
    let copy_targets = snapshot
        .browsers
        .iter()
        .filter(|b| b.key != info.key && b.state == EngineState::Ready)
        .map(|b| {
            let (server, sftp, name) = ref_of(b);
            CopyTarget {
                server,
                sftp,
                label: format!("{name} – {}", b.path),
            }
        })
        .collect();
    BrowserStateView {
        state: browser_state_name(&info.state),
        message,
        server_id: info.server.clone(),
        user: info.endpoint.user.clone(),
        host_name: info.endpoint.host_name.clone(),
        start_path: info.endpoint.start_path.clone(),
        already_logged_in,
        path: info.path.clone(),
        entries: view
            .entries
            .iter()
            .map(|e| RemoteFileView {
                name: e.name.clone(),
                kind: e.kind,
                size: (e.kind != "directory").then_some(e.size),
                modified: e.modified,
                permissions: (!e.permissions.is_empty()).then(|| e.permissions.clone()),
            })
            .collect(),
        skipped_names: view.skipped_names,
        loading: view.loading,
        can_go_back: view.can_go_back,
        transfer: view.transfer.as_ref().map(|t| TransferView {
            title: t.title.clone(),
            detail: t.detail.clone(),
            fraction: t.fraction,
        }),
        notice: view.message.as_ref().map(|m| NoticeView {
            text: m.text.clone(),
            failed: m.failed,
            revealable: m.reveal.is_some(),
        }),
        copy_targets,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_labels() {
        let catalog = Catalog {
            servers: molecp_core::connections::servers_of(
                "- name: prod.x1\n  group: d\n  host: h\n  modules:\n    - type: terminal\n    - type: files\n      path: /p\n\
                 \x20   - type: mount\n      path: /p\n      mount: p\n\
                 - name: y\n  group: d\n  host: h\n  modules:\n    - type: terminal\n    - type: files\n",
            )
            .unwrap(),
            ..Catalog::default()
        };
        assert_eq!(key_for(&catalog, "prod.x1", true).unwrap(), "prod.x1-sftp");
        assert_eq!(key_for(&catalog, "y", true).unwrap(), "y", "no sftp block: own login");
        assert!(key_for(&catalog, "nope", false).is_err());
        assert_eq!(window_label("prod.x1-sftp"), "browser-prod_x1-sftp");
    }

    #[test]
    fn input_checks() {
        assert!(check_name("..").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name("a\nb").is_err());
        assert!(check_names(&[]).is_err());
        assert_eq!(
            upload_dir("/home/u", Some("reports")).unwrap().as_deref(),
            Some("/home/u/reports")
        );
        assert_eq!(upload_dir("/home/u", Some("/tmp")).unwrap().as_deref(), Some("/tmp"));
        assert_eq!(upload_dir("/home/u", None).unwrap(), None);
        assert!(upload_dir("/home/u", Some("../x")).is_err());
        assert!(check_local_paths(&["relative.txt".into()]).is_err());
        let absolute = std::env::temp_dir().join("a.txt").to_string_lossy().into_owned(); // C:\… on Windows
        assert_eq!(check_local_paths(&[absolute]).unwrap().len(), 1);
    }
}
