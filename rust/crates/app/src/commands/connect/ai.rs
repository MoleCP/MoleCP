//! AI access of log and file sources from Connect, the menu bar and favorites (ADR 0066): the same access as AI
//! Assistants → Sources (`LogAccess::refresh`, `FileAccess::access_by_user`), started by the user's click – one source
//! after another (a security key handles one login at a time, ADR 0011).

use molecp_catalog::favorites::{self as fav, AiKind};
use molecp_engine::events::Event;
use tauri::Emitter;

use super::overview::{AiSourceView, ai_sources};
use crate::core::AppCore;

fn changed(core: &AppCore) {
    let _ = core.app.emit("engine", Event::StateChanged);
}

fn kind_of(view: &AiSourceView) -> AiKind {
    if view.kind == AiKind::Logs.as_str() {
        AiKind::Logs
    } else {
        AiKind::Files
    }
}

/// The sources the ids name – an id that is no AI source (renamed, `ai: off`, never one) is refused.
fn resolve(core: &AppCore, ids: &[String]) -> Result<Vec<(String, AiSourceView)>, String> {
    let all = ai_sources(core);
    ids.iter()
        .map(|id| {
            all.iter()
                .find(|(_, a)| &a.id == id)
                .cloned()
                .ok_or_else(|| format!("“{}” is no source AI assistants may read", id.escape_debug()))
        })
        .collect()
}

/// The sources of favorite entries (`<server>:ai:<kind>[/<module>]`); other entries are skipped.
pub fn members(core: &AppCore, entries: &[String]) -> Vec<AiSourceView> {
    let all = ai_sources(core);
    let mut found: Vec<AiSourceView> = Vec::new();
    for entry in entries {
        let Some((server, member)) = fav::ai_member(entry) else {
            continue;
        };
        for (s, a) in &all {
            if s == server && member.covers(kind_of(a), &a.module) && !found.iter().any(|f| f.id == a.id) {
                found.push(a.clone());
            }
        }
    }
    found
}

/// "Access" / "Access all": opens the sources that are not open yet, one after another. Sources already logging in
/// (another click, another window) are skipped. Errors name the source; the others still run.
pub fn access(core: &AppCore, ids: &[String]) -> Result<(), String> {
    let wanted = resolve(core, ids)?;
    super::check_blocker(core)?;
    let todo: Vec<(String, AiSourceView)> = wanted
        .into_iter()
        .filter(|(_, a)| a.state == "off" && core.claim_ai_busy(&a.id, "Waiting…"))
        .collect();
    if todo.is_empty() {
        return Ok(());
    }
    changed(core);
    let mut errors = Vec::new();
    for (server, a) in &todo {
        core.set_ai_busy(&a.id, Some("Logging in…"));
        changed(core);
        let result = match kind_of(a) {
            AiKind::Logs => core
                .logs
                .source_by_id(&a.id)
                .and_then(|source| core.logs.refresh(&source).map(|_| ())),
            AiKind::Files => core.files.access_by_user(&a.id).map(|_| ()),
        };
        core.set_ai_busy(&a.id, None);
        if let Err(e) = result {
            errors.push(format!("{server} / {}: {e}", a.module));
        }
    }
    changed(core);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// "End access" / "End access all".
pub fn end_access(core: &AppCore, ids: &[String]) -> Result<(), String> {
    for (_, a) in resolve(core, ids)? {
        match kind_of(&a) {
            AiKind::Logs => {
                if let Ok(source) = core.logs.source_by_id(&a.id) {
                    core.logs.close(&source);
                }
            }
            AiKind::Files => core.files.end_access(&a.id),
        }
    }
    changed(core);
    Ok(())
}

/// "End AI access" (Connect toolbar, menu bar footer): every log and file source AI assistants can read now – also
/// those an assistant opened after the approval dialog. The Data tab's own log sessions stay.
pub fn end_all(core: &AppCore) {
    core.logs.end_all();
    core.files.end_all();
    changed(core);
}
