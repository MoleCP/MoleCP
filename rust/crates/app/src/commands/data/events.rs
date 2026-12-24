//! Engine → web view events of the Data and MCP tabs: tunnel states of database servers (`data-tunnel-status`,
//! relayed from the engine's `status` events), catalog changes (`data-catalog-changed`, `catalog-overview-changed`).

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use tauri::{Emitter as _, Listener as _};

use super::dto::{Empty, ServerEvent, TunnelDto, TunnelEvent};
use super::{DataState, locked};

/// A catalog update runs at most this long before the "done" events are sent anyway.
const CATALOG_WATCH_LIMIT: Duration = Duration::from_secs(15 * 60);

pub fn start(state: &Arc<DataState>) {
    // catalog collected or deleted (tunnel connect hook, Reload, MCP) → reload in every window
    let weak = Arc::downgrade(state);
    state.data.updater.set_on_change(Box::new(move |server: &str| {
        if let Some(state) = weak.upgrade() {
            catalog_changed(&state, server);
        }
    }));
    // The engine's event sink may run while the engine holds its lock – the handler only signals a worker, which
    // reads the tunnel states afterwards (no engine call on the emitting thread).
    let (tx, rx) = channel::<()>();
    // remote MCP sessions opened / ended and Connect progress (ADR 0036 addendum 2026-11-27) – the hook may run
    // inside a request, it only signals
    let remote_signal = tx.clone();
    state.data.remote.set_on_change(Box::new(move || {
        let _ = remote_signal.send(());
    }));
    let signal: Sender<()> = tx;
    state.app.listen_any("engine", move |event| {
        let relevant = serde_json::from_str::<serde_json::Value>(event.payload())
            .ok()
            .and_then(|v| {
                v.get("kind")
                    .and_then(|k| k.as_str())
                    .map(|k| matches!(k, "status" | "stateChanged"))
            })
            .unwrap_or(false);
        if relevant {
            let _ = signal.send(());
        }
    });
    let weak = Arc::downgrade(state);
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            // coalesce bursts (connect progress lines)
            std::thread::sleep(Duration::from_millis(80));
            while rx.try_recv().is_ok() {}
            let Some(state) = weak.upgrade() else { return };
            relay_tunnels(&state);
        }
    });
    relay_tunnels(state);
}

/// Sends `data-tunnel-status` (server id – the UI applies it to every database of the server, ADR 0031) for every
/// database server whose state changed since the last call.
fn relay_tunnels(state: &DataState) {
    let info = state.tunnel_info();
    // one event per database source – each has its own module tunnel (ADR 0033)
    let sources: Vec<(String, molecp_data::TunnelStatus)> = info
        .servers()
        .selectable()
        .flat_map(molecp_core::models::ServerEntry::database_sources)
        .map(|s| (s.id.clone(), molecp_data::db::source_state(info, &s)))
        // remote MCP servers: tunnel, Connect progress and session (ADR 0036 addendum 2026-11-27)
        .chain(molecp_data::remote::endpoints(&info.servers()).into_iter().map(|ep| {
            let status = molecp_data::mcp_data::endpoint_state(info, &state.data.remote, &ep);
            (molecp_data::mcp_data::source_id(&ep), status)
        }))
        .collect();
    let mut changed = Vec::new();
    {
        let mut last = locked(&state.tunnels);
        last.retain(|id, _| sources.iter().any(|(s, _)| s == id));
        for (id, status) in sources {
            let tunnel = TunnelDto::new(status, || info.connection_blocker());
            if last.get(&id) != Some(&tunnel) {
                last.insert(id.clone(), tunnel.clone());
                changed.push(TunnelEvent { server_id: id, tunnel });
            }
        }
    }
    let any = !changed.is_empty();
    for event in changed {
        state.emit("data-tunnel-status", event);
    }
    // the list itself: saved/imported connections and Connect ticks change it (stateChanged) – the Data tab only
    // read it at start and showed no server after the first import (Linux test 2026-11-25)
    let current: Vec<(String, String)> = state
        .data
        .sources()
        .into_iter()
        .map(|s| (s.db.id.clone(), s.db.title()))
        .chain(
            molecp_data::mcp_data::sources(info, &state.data.remote)
                .into_iter()
                .map(|m| (m.id.clone(), m.title())),
        )
        .collect();
    let list_changed = {
        let mut last = locked(&state.sources);
        let changed = *last != current;
        *last = current;
        changed
    };
    if list_changed {
        state.emit("data-servers-changed", Empty {});
    }
    if any {
        state.emit("catalog-overview-changed", Empty {});
    }
}

pub fn catalog_changed(state: &DataState, server: &str) {
    state.emit(
        "data-catalog-changed",
        ServerEvent {
            server_id: server.to_owned(),
        },
    );
    state.emit("catalog-overview-changed", Empty {});
    // Connect shows a denied login at the module (ADR 0077)
    let _ = state.app.emit("engine", molecp_engine::events::Event::StateChanged);
}

/// After starting a catalog update: announce "running", wait until it ended (success, failure or not started) and
/// send the change events – a failed update does not call the updater's change hook, but the pane must stop its
/// spinner and show the failure.
pub fn watch_catalog(state: &Arc<DataState>, server: &str) {
    state.emit("catalog-overview-changed", Empty {});
    let weak: Weak<DataState> = Arc::downgrade(state);
    let server = server.to_owned();
    std::thread::spawn(move || {
        let started = Instant::now();
        loop {
            let Some(state) = weak.upgrade() else { return };
            if !state.data.updater.is_running(&server) || started.elapsed() > CATALOG_WATCH_LIMIT {
                catalog_changed(&state, &server);
                return;
            }
            drop(state);
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}
