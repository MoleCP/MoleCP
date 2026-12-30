//! Undo of a configuration change an AI assistant proposed and the user applied (ADR 0087): the Activity page shows
//! the item before and after it and takes back that one change – or applies it again. Later edits of other lines stay
//! (three-way merge, `molecp_core::proposal::revert`); an edit of the same place is never overwritten. The result is
//! checked like a file and saved the way the editor saves, so the state before the undo is a version (ADR 0082).
//!
//! Only connections can be changed back: Monitor checks and glossary terms keep no versions – their former values are
//! shown.

use std::collections::BTreeMap;

use molecp_catalog::mcp_log::Change;
use molecp_core::connections::{self, Connection, ConnectionsFile};
use molecp_core::proposal::{self, Revert};
use serde_json::{Value, json};

use crate::access::TunnelInfo;
use crate::proposals::{Area, field_views, item_views, line_views};

fn block_of(file: &ConnectionsFile, id: &str) -> Option<String> {
    file.connections
        .iter()
        .find(|c| c.id == id)
        .map(connections::render_block)
}

/// What the step would do: `again` = apply the change again instead of taking it back.
fn plan(change: &Change, now: Option<&str>, again: bool) -> Revert {
    if again {
        proposal::revert(&change.before, &change.after, now)
    } else {
        proposal::revert(&change.after, &change.before, now)
    }
}

fn current(app: &dyn TunnelInfo) -> Result<ConnectionsFile, String> {
    let catalog = app.servers();
    match &catalog.load_error {
        Some(e) => Err(format!("The connections file cannot be read – {e}")),
        None => Ok(catalog.file.clone()),
    }
}

/// The change as the web view shows it (`ActivityChange` in `ui/src/lib/api.ts`). `state`: `applied` (can be undone),
/// `undone` (can be applied again), `changed` (edited since at the same place), `gone`, `fixed` (no undo for this area).
///
/// # Errors
/// An area or a block this build cannot read.
pub fn view(app: &dyn TunnelInfo, change: &Change) -> Result<Value, String> {
    let area = Area::parse(&change.area).ok_or("Unknown area")?;
    let before = Some(change.before.as_str()).filter(|b| !b.is_empty());
    let diff = proposal::diff(before, &change.after, area.layout())?;
    let mut state = "fixed";
    let mut since = Vec::new();
    let mut connection = None;
    if area == Area::Connections {
        let file = current(app)?;
        let now = block_of(&file, &change.item);
        connection = file
            .connections
            .iter()
            .find(|c| c.id == change.item)
            .map(|c| c.name().to_owned());
        state = match plan(change, now.as_deref(), false) {
            Revert::Put(_) | Revert::Remove => "applied",
            Revert::Done => "undone",
            Revert::Conflict => "changed",
            Revert::Missing => "gone",
        };
        if let (Revert::Conflict, Some(now)) = (plan(change, now.as_deref(), false), &now) {
            since = proposal::diff(Some(&change.after), now, area.layout())?.labels();
        }
    }
    Ok(json!({
        "area": area.as_str(),
        "kind": diff.kind.as_str(),
        "fields": field_views(&diff.fields),
        "items": item_views(&diff.items),
        "lines": line_views(&diff.lines),
        "state": state,
        "since": since,
        "connection": connection,
    }))
}

/// Takes the change back (`again`: applies it again). Returns the connection's name.
///
/// # Errors
/// The reason for the user; nothing was saved then.
pub fn apply(app: &dyn TunnelInfo, change: &Change, again: bool) -> Result<String, String> {
    if Area::parse(&change.area) != Some(Area::Connections) {
        return Err("Only changes of connections can be undone".into());
    }
    let mut file = current(app)?;
    let index = file.connections.iter().position(|c| c.id == change.item);
    let now = index.map(|i| connections::render_block(&file.connections[i]));
    let mut renames = BTreeMap::new();
    let name = match (plan(change, now.as_deref(), again), index) {
        (Revert::Put(text), index) => {
            let mut item: Connection = connections::parse_block(&text)
                .map_err(|e| format!("The result would not be a valid connection: {e}"))?;
            item.id.clone_from(&change.item);
            let name = item.name().to_owned();
            match index {
                Some(i) => {
                    let old = file.connections[i].name().to_owned();
                    if old != name {
                        renames.insert(old, name.clone());
                    }
                    file.connections[i] = item;
                }
                None => file.connections.push(item),
            }
            name
        }
        (Revert::Remove, Some(i)) => file.connections.remove(i).name().to_owned(),
        (Revert::Conflict, _) => {
            return Err(
                "The same part of this connection was changed since – compare in Connections → Versions…".into(),
            );
        }
        (Revert::Missing, _) => return Err("This connection no longer exists".into()),
        (Revert::Done | Revert::Remove, _) => return Err("The connection is already like that".into()),
    };
    if let Some(problem) = file.problem() {
        return Err(format!("Not changed: {problem}"));
    }
    app.save_undone(&file, &renames)?;
    Ok(name)
}
