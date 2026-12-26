//! Reviews waiting in AI Assistants → Sources (ADR 0061): new or changed tools of remote MCP servers and operations of
//! API modules that are not offered to AI assistants until the user reviews them. The sidebar shows the sum as a badge
//! and the Sources page per section.
//!
//! `settings_status` runs on every state change (throttled), and counting an API module means parsing its stored
//! description – so each source's count is cached and counted again only when its fingerprint changed: the stored
//! file's time and size, this device's review and the team rules.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use molecp_core::models::AiAccess;
use molecp_engine::settings::Settings;
use serde::Serialize;

use super::locked;
use crate::core::AppCore;

/// The sidebar badge and the Sources page's section counts.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewsWaiting {
    /// Tools of remote MCP servers (Sources → Remote Servers).
    pub remote: usize,
    /// Operations of API modules (Sources → APIs).
    pub apis: usize,
    /// Databases whose structure changed so that new tables and columns wait (ADR 0083).
    pub data: usize,
    /// One line per source with something waiting, for the tooltip ("2 tools (shop · common)").
    pub sources: Vec<String>,
}

/// Source key → (fingerprint, count).
static COUNTS: LazyLock<Mutex<HashMap<String, (String, usize)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn cached(key: &str, fingerprint: String, count: impl FnOnce() -> usize) -> usize {
    if let Some((f, n)) = locked(&COUNTS).get(key)
        && *f == fingerprint
    {
        return *n;
    }
    let n = count();
    locked(&COUNTS).insert(key.to_owned(), (fingerprint, n));
    n
}

/// Time and size of a stored file – `none` while it does not exist.
fn file_stamp(path: &std::path::Path) -> String {
    std::fs::metadata(path).map_or_else(
        |_| "none".to_owned(),
        |m| format!("{:?}/{}", m.modified().ok(), m.len()),
    )
}

/// A source counts like in Requirements: not switched off, and a tunnelled one only while its connection is in Connect
/// (a direct one is always usable). Reviews of sources the user does not use are no reason to call for attention.
fn in_use(settings: &Settings, connection: &str, module: &str, tunnel: Option<&(String, usize, String)>) -> bool {
    !settings.module_off(connection, module)
        && tunnel.is_none_or(|(server, _, _)| settings.connect_servers.contains(server))
}

/// A remote MCP server whose waiting tools count – also what Sources → To Review lists (`RemoteServerView::counted`).
pub fn remote_counted(settings: &Settings, ep: &molecp_data::remote::Endpoint) -> bool {
    in_use(settings, &ep.connection, &ep.module, ep.tunnel.as_ref())
}

/// An API module whose waiting operations count (AI access not off, in use) – `ApiModuleView::counted`.
pub fn api_counted(settings: &Settings, ep: &molecp_data::api::ApiEndpoint) -> bool {
    ep.module.ai != AiAccess::Off && in_use(settings, &ep.connection, &ep.module.name, ep.tunnel.as_ref())
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

pub fn waiting(core: &AppCore, settings: &Settings) -> ReviewsWaiting {
    let catalog = core.catalog();
    let mut out = ReviewsWaiting::default();
    for ep in molecp_data::remote::endpoints(&catalog) {
        if !remote_counted(settings, &ep) {
            continue;
        }
        let device = settings.mcp_remote.get(&ep.key);
        let fingerprint = format!(
            "{}|{}",
            file_stamp(&core.remote.cache_file(&ep)),
            device
                .and_then(|d| serde_json::to_string(&d.tools).ok())
                .unwrap_or_default()
        );
        let n = cached(&format!("mcp {}", ep.key), fingerprint, || {
            molecp_data::remote::review_states(&core.remote.cached_tools(&ep), device)
                .iter()
                .filter(|(_, state)| !matches!(state, molecp_catalog::remote::ToolState::Confirmed(_)))
                .count()
        });
        if n > 0 {
            out.remote += n;
            out.sources.push(format!("{} ({})", plural(n, "tool"), ep.title()));
        }
    }
    for ep in molecp_data::api::endpoints(&catalog) {
        if !api_counted(settings, &ep) {
            continue;
        }
        let device = molecp_data::api::device(settings, &ep);
        let fingerprint = format!(
            "{}|{}|{:?}|{:?}",
            file_stamp(&core.apis.spec_file(&ep)),
            serde_json::to_string(&device.operations).unwrap_or_default(),
            ep.module.exclude,
            ep.module.include
        );
        let n = cached(&format!("api {}", ep.key), fingerprint, || {
            core.apis.stored(&ep).map_or(0, |s| {
                molecp_data::api::review_states(&s.spec, &ep, &device)
                    .iter()
                    .filter(|o| o.pending)
                    .count()
            })
        });
        if n > 0 {
            out.apis += n;
            out.sources
                .push(format!("{} ({})", plural(n, "API operation"), ep.title()));
        }
    }
    for (server, source) in molecp_data::db::all_sources(core.access.as_ref()) {
        // looked at only where rules exist and assistants may use the database
        let own = settings.data_rules.get(&source.rules_key());
        if source.rules.is_empty() && own.is_none()
            || source.ai == AiAccess::Off
            || settings.module_off(&server.id, &source.label)
        {
            continue;
        }
        let fingerprint = format!(
            "{}|{:?}|{own:?}",
            core.updater.rules.stamp(&source.rules_key()),
            source.rules
        );
        let n = cached(&format!("data {}", source.id), fingerprint, || {
            super::data_rules::waiting(core, settings, &source)
        });
        if n > 0 {
            out.data += n;
            out.sources.push(format!("new columns ({})", source.title()));
        }
    }
    out
}
