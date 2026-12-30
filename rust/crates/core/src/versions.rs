//! Earlier versions of connections.yaml (ADR 0082), pure: file names, which versions go, and what differs between two
//! states. The files are in `molecp_engine::connection_store`; the differences reuse the rules of
//! [`crate::proposal`] (one implementation of "what changed").
//!
//! A version is the file **before** a change, byte for byte – also one the app cannot read (a file broken by hand must
//! not be lost because the next save replaces it).

use crate::connections::{Connection, ConnectionsFile, render_block};
use crate::proposal::{self, Line, State};

/// Folder next to connections.yaml. Must stay unknown to "Clear Cache" (`crate::reset`): versions cannot be rebuilt.
pub const FOLDER: &str = "connection-versions";
/// Versions kept – the oldest go first.
pub const KEEP: usize = 20;

/// The change that replaced a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Saved in the Connections editor.
    Edited,
    /// An import (file or ~/.ssh/config).
    Imported,
    /// A proposal of an AI assistant the user applied (ADR 0065).
    AiProposal,
    /// Two connections were merged into one (ADR 0086).
    Merged,
    /// Another version was restored.
    Restored,
    /// A change of an AI assistant was taken back or applied again on the Activity page (ADR 0087).
    Undone,
    /// The app added ids to a hand-written file (free comments are lost then).
    IdsAdded,
}

impl Reason {
    pub const ALL: [Self; 7] = [
        Self::Edited,
        Self::Imported,
        Self::AiProposal,
        Self::Merged,
        Self::Restored,
        Self::Undone,
        Self::IdsAdded,
    ];

    /// Part of the file name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edited => "edited",
            Self::Imported => "import",
            Self::AiProposal => "ai",
            Self::Merged => "merge",
            Self::Restored => "restore",
            Self::Undone => "undo",
            Self::IdsAdded => "ids",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == text)
    }
}

/// A version's identity = its file name `<unix milliseconds>-<reason>.yaml`. Also the only thing the web view may
/// send to name one: [`VersionId::parse`] accepts exactly this form, so it can never be a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionId {
    /// Unix milliseconds of the change.
    pub time: i64,
    pub reason: Reason,
}

impl VersionId {
    pub fn parse(name: &str) -> Option<Self> {
        let (time, reason) = name.strip_suffix(".yaml")?.split_once('-')?;
        if time.is_empty() || time.len() > 15 || !time.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let id = Self {
            time: time.parse().ok()?,
            reason: Reason::parse(reason)?,
        };
        // one spelling only (no leading zeros)
        (id.file_name() == name).then_some(id)
    }

    pub fn file_name(self) -> String {
        format!("{}-{}.yaml", self.time, self.reason.as_str())
    }
}

/// The versions among the names of a folder, newest first. Anything else in it is not ours and stays.
pub fn sorted(names: &[String]) -> Vec<VersionId> {
    let mut list: Vec<VersionId> = names.iter().filter_map(|n| VersionId::parse(n)).collect();
    list.sort_by_key(|v| std::cmp::Reverse(v.time));
    list
}

/// Time of a new version: after every existing one, also when the clock was set back (the order is the history).
pub fn next_time(now: i64, newest: Option<VersionId>) -> i64 {
    newest.map_or(now, |v| now.max(v.time + 1))
}

/// Is a version of `current` needed before `new` replaces it? Not when nothing changes, not when the newest version
/// already holds the same text.
pub fn needed(current: &[u8], new: &[u8], newest: Option<&[u8]>) -> bool {
    current != new && newest != Some(current)
}

/// One connection that differs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionChange {
    pub name: String,
    /// Its name before, when renamed.
    pub renamed_from: Option<String>,
    /// `Added`, `Removed` or `Changed`.
    pub state: State,
    /// What AI assistants could read after it (data rules, ADR 0083).
    pub risks: Vec<String>,
    /// Short labels of what changes ("host", "adds Forward “grafana”"); empty = only the order of its modules.
    pub labels: Vec<String>,
    /// Line diff of its YAML.
    pub lines: Vec<Line>,
}

/// What turns `from` into `to`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comparison {
    pub changes: Vec<ConnectionChange>,
    /// The connections both have stand in another order.
    pub reordered: bool,
}

/// The connection `c` of the state `own` in the other state `file`: by its id, else by its name – but never one whose
/// id `own` still has (that one was renamed, and another took its former name).
fn find<'a>(file: &'a ConnectionsFile, own: &ConnectionsFile, c: &Connection) -> Option<&'a Connection> {
    let by_id = |f: &'a ConnectionsFile| f.connections.iter().find(|o| !c.id.is_empty() && o.id == c.id);
    by_id(file).or_else(|| {
        file.connections
            .iter()
            .find(|o| o.name() == c.name() && !own.connections.iter().any(|x| !x.id.is_empty() && x.id == o.id))
    })
}

/// Compares two states of the file, connection by connection.
///
/// # Errors
/// A block the YAML parser refuses (both files were rendered by the app, so this means a bug).
pub fn compare(from: &ConnectionsFile, to: &ConnectionsFile) -> Result<Comparison, String> {
    let mut changes = Vec::new();
    for new in &to.connections {
        let text = render_block(new);
        let Some(old) = find(from, to, new) else {
            changes.push(ConnectionChange {
                name: new.name().to_owned(),
                renamed_from: None,
                risks: Vec::new(),
                state: State::Added,
                labels: Vec::new(),
                lines: proposal::line_diff("", &text, 0),
            });
            continue;
        };
        let old_text = render_block(old);
        if old_text == text {
            continue;
        }
        let diff = proposal::diff(Some(&old_text), &text, &proposal::CONNECTIONS)?;
        changes.push(ConnectionChange {
            name: new.name().to_owned(),
            renamed_from: (old.name() != new.name()).then(|| old.name().to_owned()),
            risks: crate::data_rule::loosened(old, new),
            state: State::Changed,
            labels: diff.labels(),
            lines: diff.lines,
        });
    }
    for old in &from.connections {
        if find(to, from, old).is_none() {
            changes.push(ConnectionChange {
                name: old.name().to_owned(),
                renamed_from: None,
                risks: Vec::new(),
                state: State::Removed,
                labels: Vec::new(),
                lines: proposal::line_diff(&render_block(old), "", 0),
            });
        }
    }
    // the common connections by their name in `from`, once in each order
    let before = from.connections.iter().filter(|c| find(to, from, c).is_some());
    let after = to.connections.iter().filter_map(|c| find(from, to, c));
    let reordered = !before.map(Connection::name).eq(after.map(Connection::name));
    Ok(Comparison { changes, reordered })
}

/// A state without ids (a hand-written file) takes them from `known` by name, so settings and secrets keyed by a
/// connection's id stay with it – a new random id would orphan them. An id the state already uses is never doubled.
pub fn adopt_ids(file: &mut ConnectionsFile, known: &ConnectionsFile) {
    for i in 0..file.connections.len() {
        if !file.connections[i].id.is_empty() {
            continue;
        }
        let name = file.connections[i].name().to_owned();
        if let Some(c) = known.connections.iter().find(|c| c.name() == name)
            && !file.connections.iter().any(|x| x.id == c.id)
        {
            file.connections[i].id.clone_from(&c.id);
        }
    }
}

/// Names that change when `from` becomes `to` (old → new) – the settings of this computer follow them like after a
/// rename in the editor. A swap of two names is fine, every name moves once.
pub fn renames(from: &ConnectionsFile, to: &ConnectionsFile) -> std::collections::BTreeMap<String, String> {
    to.connections
        .iter()
        .filter(|c| !c.id.is_empty())
        .filter_map(|new| {
            let old = from.connections.iter().find(|o| o.id == new.id)?;
            (old.name() != new.name()).then(|| (old.name().to_owned(), new.name().to_owned()))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections;

    fn file(items: &str) -> ConnectionsFile {
        connections::load(&format!(
            "format: molecp-connections\nversion: 1\nscope: complete\nconnections:\n{items}"
        ))
        .unwrap()
    }

    const A: &str = "  - id: 1\n    name: alpha\n    host: a.example.com\n    modules:\n      - type: terminal\n";
    const B: &str = "  - id: 2\n    name: beta\n    host: b.example.com\n    modules:\n      - type: terminal\n";

    #[test]
    fn names_and_order() {
        for reason in Reason::ALL {
            let id = VersionId {
                time: 1_766_577_600_123,
                reason,
            };
            assert_eq!(VersionId::parse(&id.file_name()), Some(id));
        }
        let names: Vec<String> = ["5-import.yaml", "notes.txt", "12-edited.yaml", "7-ai.yaml"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(sorted(&names).iter().map(|v| v.time).collect::<Vec<_>>(), [12, 7, 5]);
        assert_eq!(next_time(100, VersionId::parse("200-ai.yaml")), 201, "clock set back");
        assert_eq!(next_time(300, VersionId::parse("200-ai.yaml")), 300);
        assert_eq!(next_time(300, None), 300);
    }

    #[test]
    fn comparison() {
        let from = file(&format!("{A}{B}"));
        assert_eq!(compare(&from, &from).unwrap(), Comparison::default());
        let to = file(
            "  - id: 1\n    name: alpha2\n    host: other.example.com\n    modules:\n      - type: terminal\n      - type: files\n  - id: 3\n    name: gamma\n    host: c.example.com\n    modules:\n      - type: terminal\n",
        );
        let c = compare(&from, &to).unwrap();
        let states: Vec<_> = c.changes.iter().map(|x| (x.name.as_str(), x.state)).collect();
        assert_eq!(
            states,
            [
                ("alpha2", State::Changed),
                ("gamma", State::Added),
                ("beta", State::Removed)
            ]
        );
        assert_eq!(c.changes[0].renamed_from.as_deref(), Some("alpha"));
        assert_eq!(c.changes[0].labels, ["name", "host", "adds Files"]);
        assert!(c.changes[2].lines.iter().all(|l| matches!(l, Line::Removed(_))));
        assert!(!c.reordered);
        assert_eq!(
            renames(&from, &to).into_iter().collect::<Vec<_>>(),
            [("alpha".into(), "alpha2".into())]
        );
        let mut plain = file(&A.replace("- id: 1\n    name", "- name"));
        assert!(plain.connections[0].id.is_empty());
        adopt_ids(&mut plain, &from);
        assert_eq!(plain.connections[0].id, "1");
        let swapped = compare(&from, &file(&format!("{B}{A}"))).unwrap();
        assert!(swapped.changes.is_empty() && swapped.reordered);
        // alpha was renamed and a new connection took its name: one renamed, one added
        let taken = compare(
            &from,
            &file(&format!(
                "{}{B}{}",
                A.replace("alpha", "old"),
                A.replace("id: 1", "id: 9")
            )),
        )
        .unwrap();
        let states: Vec<_> = taken.changes.iter().map(|x| (x.name.as_str(), x.state)).collect();
        assert_eq!(states, [("old", State::Changed), ("alpha", State::Added)]);
    }

    /// Teams chosen in the matrix are a change like any other, and a restored module without a team stays without one –
    /// never "all teams" (ADR 0078).
    #[test]
    fn a_module_without_a_team_survives() {
        let with = |module: &str| {
            file(&format!(
                "  - id: 1\n    name: alpha\n    teams:\n      - finance\n      - sales\n    host: a.example.com\n    \
                 modules:\n      - type: terminal\n{module}"
            ))
        };
        let unassigned = with("        unassigned: yes\n");
        for later in [with(""), with("        teams:\n          - sales\n")] {
            let c = compare(&unassigned, &later).unwrap();
            assert_eq!(c.changes.len(), 1);
            assert_eq!(c.changes[0].labels, ["changes Terminal"]);
            assert!(!c.reordered);
        }
        let restored = connections::load(&connections::render(&unassigned)).unwrap();
        assert!(restored.connections[0].modules[0].unassigned);
        assert_eq!(compare(&unassigned, &restored).unwrap(), Comparison::default());
    }
}
