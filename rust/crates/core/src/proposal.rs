//! Configuration changes proposed by AI assistants (ADR 0065), pure: what a proposal changes, shown before the user
//! decides. An assistant sends one item in the file format (a connection, a Monitor check, a glossary term); the app
//! checks it like an import and this module computes the differences against the stored item:
//!
//! - fields (top-level keys) with their value before and after, long texts with a word diff,
//! - list items (a connection's modules, a check's rules) matched by identity – added, removed, changed,
//! - a line diff of the two YAML texts,
//! - the kind – *add* (new item), *extend* (only additions), *change* (anything else). The app names the change from
//!   this, never from the assistant's words: a "small fix" that moves a host is a change.
//!
//! Risks of a connection or check (another server, host keys, removed modules, hosts a check calls) are listed here
//! too; glossary risks live with the glossary model (`molecp_catalog`).

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::connections::{Connection, Module, ModuleKind, Scope};
use crate::monitor::Check;
use crate::yaml::{self, Value};

/// What the change is, computed from the difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// A new item.
    Add,
    /// Only additions: new fields, list values that keep every old value, new list items.
    Extend,
    /// Anything else (a value changed or removed, an item removed or changed).
    Change,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Extend => "extend",
            Self::Change => "change",
        }
    }
}

/// State of one field, item or line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Added,
    Removed,
    Changed,
    Same,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Changed => "changed",
            Self::Same => "same",
        }
    }
}

/// A piece of a word diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// `Same`, `Added` or `Removed`.
    pub state: State,
    pub text: String,
}

/// One field (a top-level key, or a key of a list item).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub state: State,
    /// Word diff of long texts (descriptions, instructions); empty for short values.
    pub words: Vec<Part>,
}

/// One list item (a module, a rule).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemChange {
    /// Its type for the icon (`terminal`, `forward`, … / the rule's level).
    pub kind: String,
    /// "Forward “grafana”".
    pub label: String,
    pub state: State,
    /// Short summary of its values (added / removed / unchanged items).
    pub detail: String,
    /// The changed keys (changed items).
    pub fields: Vec<FieldChange>,
}

/// One line of the YAML line diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Same(String),
    Added(String),
    Removed(String),
    /// Unchanged lines left out.
    Gap(usize),
}

/// The difference of a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub kind: ChangeKind,
    /// Changed fields only (all fields of a new item).
    pub fields: Vec<FieldChange>,
    /// Every list item with its state (unchanged ones too – the dialog shows them grey).
    pub items: Vec<ItemChange>,
    pub lines: Vec<Line>,
}

impl Diff {
    /// Nothing would change.
    pub fn is_empty(&self) -> bool {
        self.kind != ChangeKind::Add && self.fields.is_empty() && self.items.iter().all(|i| i.state == State::Same)
    }

    /// Short labels of what changes ("host", "port", "adds forward “grafana”") – the activity log and the answer.
    pub fn labels(&self) -> Vec<String> {
        let mut out: Vec<String> = self.fields.iter().map(|f| f.field.clone()).collect();
        for item in &self.items {
            match item.state {
                State::Added => out.push(format!("adds {}", item.label)),
                State::Removed => out.push(format!("removes {}", item.label)),
                State::Changed => out.push(format!("changes {}", item.label)),
                State::Same => {}
            }
        }
        out
    }
}

/// How the items of one area are compared.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    /// Keys never shown (ids, device state).
    pub hidden: &'static [&'static str],
    /// The key holding list items compared one by one (`modules`, `rules`).
    pub items_key: Option<&'static str>,
    /// Identity of a list item – the same identity in old and new is the same item.
    pub identity: fn(&Value) -> String,
    /// Type (icon) and label of a list item.
    pub label: fn(&Value) -> (String, String),
    /// Keys of an item that are part of its identity (not shown as its fields).
    pub item_keys: &'static [&'static str],
}

/// Connections: modules matched by type and name (`sharing::same_module`).
pub const CONNECTIONS: Layout = Layout {
    hidden: &["id"],
    items_key: Some("modules"),
    identity: module_identity,
    label: module_label,
    item_keys: &["type", "name"],
};

/// Monitor checks: rules are added or removed as a whole (a changed rule is another rule).
pub const MONITOR: Layout = Layout {
    hidden: &["id", "active", "mcp"],
    items_key: Some("rules"),
    identity: rule_identity,
    label: rule_label,
    item_keys: &["level", "when", "value"],
};

/// Glossary terms: fields only.
pub const GLOSSARY: Layout = Layout {
    hidden: &[],
    items_key: None,
    identity: rule_identity,
    label: rule_label,
    item_keys: &[],
};

fn module_identity(v: &Value) -> String {
    let get = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    format!("{} {}", get("type"), get("name"))
}

fn module_label(v: &Value) -> (String, String) {
    let kind = v.get("type").and_then(Value::as_str).unwrap_or("module").to_owned();
    let title = match kind.as_str() {
        "terminal" => "Terminal",
        "files" => "Files",
        "mount" => "Mount",
        "database" => "Database",
        "forward" => "Forward",
        "mcp" => "MCP",
        "folder" => "Folder",
        "logs" => "Logs",
        "api" => "API",
        _ => "Module",
    };
    let label = match v.get("name").and_then(Value::as_str) {
        Some(name) => format!("{title} “{name}”"),
        None => title.to_owned(),
    };
    (kind, label)
}

fn rule_identity(v: &Value) -> String {
    flatten(v)
}

fn rule_label(v: &Value) -> (String, String) {
    let get = |k: &str| v.get(k).map(flatten).unwrap_or_default();
    let level = get("level");
    let value = get("value");
    let when = get("when");
    let label = if value.is_empty() {
        format!("{level}: {when}")
    } else {
        format!("{level}: {when} {value}")
    };
    (level, label)
}

/// A value as one line of text: lists joined with ", " (lists of maps with "; "), maps as "key: value" in key order.
pub fn flatten(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Scalar(s) => s.clone(),
        Value::List(items) => {
            let separator = if items.iter().all(|i| matches!(i, Value::Scalar(_))) {
                ", "
            } else {
                "; "
            };
            items.iter().map(flatten).collect::<Vec<_>>().join(separator)
        }
        Value::Map(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            keys.iter()
                .map(|k| format!("{k}: {}", map.get(*k).map(flatten).unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
}

/// A list item of a file (`- id: …` with its continuation lines, comment lines allowed) as a top-level map text.
pub fn item_map_text(item: &str) -> String {
    let mut out = String::new();
    let mut indent: Option<usize> = None;
    for line in item.lines() {
        if line.trim_start().starts_with('#') && indent.is_none() {
            continue;
        }
        match indent {
            None => {
                let lead = line.len() - line.trim_start().len();
                let rest = line.trim_start();
                let Some(after_dash) = rest.strip_prefix("- ").or_else(|| (rest == "-").then_some("")) else {
                    // not a list item: take it as a map already
                    out.push_str(line);
                    out.push('\n');
                    indent = Some(0);
                    continue;
                };
                indent = Some(lead + 2);
                out.push_str(after_dash);
                out.push('\n');
            }
            Some(n) => {
                let cut = line.char_indices().take_while(|(i, c)| *i < n && *c == ' ').count();
                out.push_str(&line[cut..]);
                out.push('\n');
            }
        }
    }
    out
}

/// The order of the top-level keys in a map text (the parser's map has none).
fn key_order(map_text: &str) -> Vec<String> {
    map_text
        .lines()
        .filter(|l| !l.starts_with(' ') && !l.starts_with('#'))
        .filter_map(|l| l.split_once(':').map(|(k, _)| k.trim().to_owned()))
        .filter(|k| !k.is_empty() && !k.starts_with('-'))
        .collect()
}

/// A revision of an item: FNV-1a of its text. An assistant names the revision it read; a different one means the
/// item changed since (not a security check – the user decides on the shown difference anyway).
pub fn revision(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn scalars(v: &Value) -> Option<Vec<String>> {
    match v {
        Value::Scalar(s) => Some(vec![s.clone()]),
        Value::List(items) => items.iter().map(|i| i.as_str().map(str::to_owned)).collect(),
        _ => None,
    }
}

/// `before` → `after` only adds: a new value, or a list that keeps every old value.
fn only_adds(before: Option<&Value>, after: Option<&Value>) -> bool {
    match (before, after) {
        (None | Some(Value::Null), Some(_)) => true,
        (Some(b), Some(a)) => match (scalars(b), scalars(a)) {
            (Some(b), Some(a)) => a.len() > b.len() && b.iter().all(|x| a.contains(x)),
            _ => false,
        },
        _ => false,
    }
}

fn field_change(field: &str, before: Option<&Value>, after: Option<&Value>) -> Option<FieldChange> {
    let b = before.map(flatten).filter(|s| !s.is_empty());
    let a = after.map(flatten).filter(|s| !s.is_empty());
    if b == a {
        return None;
    }
    let state = match (&b, &a) {
        (None, Some(_)) => State::Added,
        (Some(_), None) => State::Removed,
        _ => State::Changed,
    };
    let words = match (&b, &a) {
        (Some(b), Some(a)) if b.chars().count() > 40 || a.chars().count() > 40 || b.contains('\n') => word_diff(b, a),
        _ => Vec::new(),
    };
    Some(FieldChange {
        field: field.to_owned(),
        before: b,
        after: a,
        state,
        words,
    })
}

fn map_of(v: &Value) -> HashMap<String, Value> {
    match v {
        Value::Map(m) => m.clone(),
        _ => HashMap::new(),
    }
}

fn item_detail(v: &Value, layout: &Layout) -> String {
    let mut map = map_of(v);
    map.retain(|k, _| !layout.item_keys.contains(&k.as_str()));
    flatten(&Value::Map(map))
}

fn compare_items(old: &[Value], new: &[Value], layout: &Layout) -> (Vec<ItemChange>, bool) {
    let mut out = Vec::new();
    let mut extends_only = true;
    let identity = layout.identity;
    for n in new {
        let (kind, label) = (layout.label)(n);
        match old.iter().find(|o| identity(o) == identity(n)) {
            None => out.push(ItemChange {
                kind,
                label,
                state: State::Added,
                detail: item_detail(n, layout),
                fields: Vec::new(),
            }),
            Some(o) if o == n => out.push(ItemChange {
                kind,
                label,
                state: State::Same,
                detail: item_detail(n, layout),
                fields: Vec::new(),
            }),
            Some(o) => {
                let (om, nm) = (map_of(o), map_of(n));
                let mut keys: Vec<&String> = om.keys().chain(nm.keys()).collect();
                keys.sort();
                keys.dedup();
                let fields: Vec<FieldChange> = keys
                    .into_iter()
                    .filter(|k| !layout.item_keys.contains(&k.as_str()))
                    .filter_map(|k| field_change(k, om.get(k), nm.get(k)))
                    .collect();
                extends_only = false;
                out.push(ItemChange {
                    kind,
                    label,
                    state: State::Changed,
                    detail: item_detail(n, layout),
                    fields,
                });
            }
        }
    }
    for o in old {
        if !new.iter().any(|n| identity(n) == identity(o)) {
            let (kind, label) = (layout.label)(o);
            extends_only = false;
            out.push(ItemChange {
                kind,
                label,
                state: State::Removed,
                detail: item_detail(o, layout),
                fields: Vec::new(),
            });
        }
    }
    (out, extends_only)
}

/// The difference between the stored item and the proposed one. Both are list items of their file (`- …`) as the app
/// renders them – the proposal after parsing and rendering again, so formatting never counts as a change.
///
/// # Errors
/// A text that is no YAML map (the caller rendered it, so this means a bug, not bad input).
pub fn diff(old: Option<&str>, new: &str, layout: &Layout) -> Result<Diff, String> {
    let new_text = item_map_text(new);
    let new_value = yaml::parse(&new_text).map_err(|e| e.to_string())?;
    let old_text = old.map(item_map_text);
    let old_value = match &old_text {
        Some(t) => Some(yaml::parse(t).map_err(|e| e.to_string())?),
        None => None,
    };
    let empty = Value::Map(HashMap::new());
    let old_map = old_value.as_ref().unwrap_or(&empty);
    let mut order = key_order(&new_text);
    if let Some(t) = &old_text {
        for k in key_order(t) {
            if !order.contains(&k) {
                order.push(k);
            }
        }
    }
    let mut fields = Vec::new();
    let mut extends_only = true;
    for key in &order {
        if layout.hidden.contains(&key.as_str()) || layout.items_key == Some(key.as_str()) {
            continue;
        }
        let (before, after) = (old_map.get(key), new_value.get(key));
        if let Some(change) = field_change(key, before, after) {
            extends_only &= only_adds(before, after);
            fields.push(change);
        }
    }
    let mut items = Vec::new();
    if let Some(key) = layout.items_key {
        let list = |v: Option<&Value>| v.and_then(Value::as_list).map(<[Value]>::to_vec).unwrap_or_default();
        let (changes, only_new) = compare_items(&list(old_map.get(key)), &list(new_value.get(key)), layout);
        extends_only &= only_new;
        items = changes;
    }
    let kind = if old.is_none() {
        ChangeKind::Add
    } else if extends_only {
        ChangeKind::Extend
    } else {
        ChangeKind::Change
    };
    let lines = line_diff(old.unwrap_or_default(), new, 2);
    Ok(Diff {
        kind,
        fields,
        items,
        lines,
    })
}

// MARK: line and word diff

/// Longest common subsequence of two token lists: for each position of `a` and `b` whether it is kept.
#[allow(clippy::many_single_char_names)] // the textbook names of the LCS table
fn lcs<T: PartialEq>(a: &[T], b: &[T]) -> (Vec<bool>, Vec<bool>) {
    let (n, m) = (a.len(), b.len());
    let mut keep_a = vec![false; n];
    let mut keep_b = vec![false; m];
    // the dialog shows small items; a huge input is compared as "everything changed" instead of a big table
    if n.saturating_mul(m) > 4_000_000 {
        return (keep_a, keep_b);
    }
    let mut table = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[at(i, j)] = if a[i] == b[j] {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            keep_a[i] = true;
            keep_b[j] = true;
            i += 1;
            j += 1;
        } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (keep_a, keep_b)
}

/// Line diff of two texts; unchanged runs longer than `context` lines on both sides of a change are folded into a
/// [`Line::Gap`]. Removed lines come before the added ones of the same place.
pub fn line_diff(old: &str, new: &str, context: usize) -> Vec<Line> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (keep_a, keep_b) = lcs(&a, &b);
    let mut full = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && !keep_a[i] {
            full.push(Line::Removed(a[i].to_owned()));
            i += 1;
        } else if j < b.len() && !keep_b[j] {
            full.push(Line::Added(b[j].to_owned()));
            j += 1;
        } else {
            full.push(Line::Same(b[j].to_owned()));
            i += 1;
            j += 1;
        }
    }
    let changed: Vec<bool> = full.iter().map(|l| !matches!(l, Line::Same(_))).collect();
    let near = |k: usize| {
        let lo = k.saturating_sub(context);
        let hi = (k + context).min(changed.len().saturating_sub(1));
        changed[lo..=hi].iter().any(|c| *c)
    };
    let mut out = Vec::new();
    let mut gap = 0;
    for (k, line) in full.into_iter().enumerate() {
        if matches!(line, Line::Same(_)) && !near(k) {
            gap += 1;
            continue;
        }
        if gap > 0 {
            out.push(Line::Gap(gap));
            gap = 0;
        }
        out.push(line);
    }
    if gap > 0 {
        out.push(Line::Gap(gap));
    }
    out
}

/// What changes from `base` to `other`: a range of base lines and what stands there instead.
fn hunks<'a>(base: &[&str], other: &[&'a str]) -> Vec<(std::ops::Range<usize>, Vec<&'a str>)> {
    let (keep_a, keep_b) = lcs(base, other);
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < base.len() || j < other.len() {
        let start = i;
        let mut lines = Vec::new();
        while i < base.len() && !keep_a[i] {
            i += 1;
        }
        while j < other.len() && !keep_b[j] {
            lines.push(other[j]);
            j += 1;
        }
        if i - start == lines.len() && !lines.is_empty() {
            // as many lines as before: one key per line, so neighbouring values count as changes of their own
            out.extend(
                lines
                    .into_iter()
                    .enumerate()
                    .map(|(k, l)| (start + k..start + k + 1, vec![l])),
            );
        } else if start < i || !lines.is_empty() {
            out.push((start..i, lines));
        } else {
            i += 1;
            j += 1;
        }
    }
    out
}

/// Three-way merge by lines: `ours` and `theirs` both started from `base`. `None` = both changed the same place in
/// different ways – that is the user's decision, never a guess. The result is only text: the caller checks it like a
/// file.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let (base, ours, theirs): (Vec<&str>, Vec<&str>, Vec<&str>) =
        (base.lines().collect(), ours.lines().collect(), theirs.lines().collect());
    let (a, b) = (hunks(&base, &ours), hunks(&base, &theirs));
    let mut all = a.clone();
    for h in b {
        if a.contains(&h) {
            continue; // both did the same
        }
        // two changed lines next to each other are fine; something inserted right at the edge of a change is not (its
        // place would be a guess)
        let apart = |x: &std::ops::Range<usize>, y: &std::ops::Range<usize>| {
            x.end < y.start || (x.end == y.start && !x.is_empty() && !y.is_empty())
        };
        if a.iter().any(|(r, _)| !apart(r, &h.0) && !apart(&h.0, r)) {
            return None;
        }
        all.push(h);
    }
    all.sort_by_key(|(r, _)| r.start);
    let mut out = String::new();
    let mut at = 0;
    let mut add = |lines: &[&str]| {
        for line in lines {
            out.push_str(line);
            out.push('\n');
        }
    };
    for (range, new) in all {
        add(&base[at..range.start]);
        add(&new);
        at = range.end;
    }
    add(&base[at..]);
    Some(out)
}

/// Taking one recorded change of an item back (or applying it again): `from` = the item after the change, `to` =
/// before it (empty = the item did not exist), `now` = the item as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revert {
    /// The item becomes this text.
    Put(String),
    /// The change had added the item: it goes.
    Remove,
    /// It already is like that.
    Done,
    /// The same place was changed again since.
    Conflict,
    /// The item is gone.
    Missing,
}

pub fn revert(from: &str, to: &str, now: Option<&str>) -> Revert {
    match (from.is_empty(), to.is_empty(), now) {
        (_, true, None) => Revert::Done,
        (_, true, Some(now)) if now == from => Revert::Remove,
        (true, false, None) => Revert::Put(to.to_owned()),
        (true, false, Some(now)) if now == to => Revert::Done,
        (_, true, Some(_)) | (true, false, Some(_)) => Revert::Conflict,
        (false, false, None) => Revert::Missing,
        (false, false, Some(now)) => match merge(from, now, to) {
            Some(text) if text == now => Revert::Done,
            Some(text) => Revert::Put(text),
            None => Revert::Conflict,
        },
    }
}

/// Words and the whitespace between them, in order.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut space: Option<bool> = None;
    for (i, c) in text.char_indices() {
        let is_space = c.is_whitespace();
        if space.is_some_and(|s| s != is_space) {
            out.push(&text[start..i]);
            start = i;
        }
        space = Some(is_space);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Word diff of two texts (whitespace kept); neighbouring parts of the same state are merged.
pub fn word_diff(old: &str, new: &str) -> Vec<Part> {
    let a = tokens(old);
    let b = tokens(new);
    let (keep_a, keep_b) = lcs(&a, &b);
    let mut out: Vec<Part> = Vec::new();
    let mut push = |state: State, text: &str| match out.last_mut() {
        Some(last) if last.state == state => last.text.push_str(text),
        _ => out.push(Part {
            state,
            text: text.to_owned(),
        }),
    };
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && !keep_a[i] {
            push(State::Removed, a[i]);
            i += 1;
        } else if j < b.len() && !keep_b[j] {
            push(State::Added, b[j]);
            j += 1;
        } else {
            push(State::Same, b[j]);
            i += 1;
            j += 1;
        }
    }
    out
}

// MARK: risks

fn address(c: &Connection) -> String {
    match c.port {
        Some(port) => format!("{}:{port}", c.host),
        None => c.host.clone(),
    }
}

fn module_title(m: &Module) -> String {
    let (_, label) = module_label(&module_value(m));
    label
}

fn module_value(m: &Module) -> Value {
    let mut map = HashMap::new();
    map.insert("type".to_owned(), Value::Scalar(m.kind.type_name().to_owned()));
    if let Some(name) = m.kind.name() {
        map.insert("name".to_owned(), Value::Scalar(name.to_owned()));
    }
    Value::Map(map)
}

fn same_module(a: &Module, b: &Module) -> bool {
    a.kind.type_name() == b.kind.type_name() && a.kind.name() == b.kind.name()
}

/// What to look at before applying a connection: another server, host keys, the login, removed modules, the team
/// export – plus the import risks of the parts that change (`sharing::risks`: jump hosts, URLs, agent, algorithms).
pub fn connection_risks(old: Option<&Connection>, new: &Connection) -> Vec<String> {
    let mut list = Vec::new();
    match old {
        None if new.has_ssh() => list.push(format!("New host {}", address(new))),
        Some(o) if o.has_ssh() && new.has_ssh() && (o.host != new.host || o.port != new.port) => {
            list.push(format!(
                "Logins of “{}” go to another server: {} (was {})",
                new.name(),
                address(new),
                address(o)
            ));
        }
        Some(o) if !o.has_ssh() && new.has_ssh() => list.push(format!("Logs in to {} now", address(new))),
        _ => {}
    }
    match old {
        Some(o) if !o.host_keys.is_empty() && o.host_keys != new.host_keys => {
            if o.host_keys.iter().all(|k| new.host_keys.contains(k)) {
                list.push("Adds a pinned host key".to_owned());
            } else {
                list.push(
                    "Pinned host key replaced or removed – a key of the old pin is no longer accepted".to_owned(),
                );
            }
        }
        _ => {}
    }
    if let Some(o) = old
        && (o.user != new.user || o.key != new.key || o.auth != new.auth)
    {
        list.push("Changes the login (user, key or password login)".to_owned());
    }
    if let Some(o) = old {
        for m in o
            .modules
            .iter()
            .filter(|m| !new.modules.iter().any(|n| same_module(m, n)))
        {
            list.push(format!("Removes the module {}", module_title(m)));
        }
    }
    // the import risks of what changes: the connection itself, and only the added or changed modules
    let changed_modules: Vec<Module> = new
        .modules
        .iter()
        .filter(|m| old.is_none_or(|o| !o.modules.iter().any(|x| x == *m)))
        .cloned()
        .collect();
    let delta = Connection {
        modules: changed_modules,
        ..new.clone()
    };
    let address_changed = old.is_none_or(|o| o.host != new.host || o.port != new.port);
    for risk in crate::sharing::risks(&delta, old) {
        let pin = risk.starts_with("No host key pinned –");
        if (pin && !address_changed) || risk.starts_with("Replaces your connection") {
            continue;
        }
        if !list.contains(&risk) {
            list.push(risk);
        }
    }
    if new.scope == Scope::Team && !new.teams.is_empty() {
        list.push(format!(
            "Team connection ({}) – the change goes into your next team export",
            new.teams.join(", ")
        ));
    }
    list
}

/// What to look at before applying a Monitor check: the hosts it calls and a login it needs.
pub fn check_risks(old: Option<&Check>, new: &Check, start: bool) -> Vec<String> {
    let mut list = Vec::new();
    let old_hosts = old.map(Check::hosts).unwrap_or_default();
    let mut every = String::new();
    let _ = write!(every, "every {}", interval_text(new.interval));
    for host in new.hosts() {
        if !old_hosts.contains(&host) {
            list.push(if start || old.is_some_and(|o| o.active) {
                format!("MoleCP will call {host} {every}")
            } else {
                format!("MoleCP will call {host} {every} once the check runs")
            });
        }
    }
    let changed = old.is_none_or(|o| o.auth.auth != new.auth.auth || o.hosts() != new.hosts());
    if crate::monitor::needs_secret(&new.auth) && changed {
        list.push("Needs a login value – enter it in the check's editor in Monitor".to_owned());
    }
    if new.auth.client_cert && old.is_none_or(|o| !o.auth.client_cert) {
        list.push("Needs a client certificate – choose it in the check's editor in Monitor".to_owned());
    }
    list
}

/// "30 s", "5 min", "2 h".
pub fn interval_text(seconds: u32) -> String {
    if seconds >= 3600 && seconds.is_multiple_of(3600) {
        format!("{} h", seconds / 3600)
    } else if seconds >= 60 && seconds.is_multiple_of(60) {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds} s")
    }
}

/// The module types a connection has, in order – a compact list line (`read_config` without a name).
pub fn module_summary(c: &Connection) -> String {
    c.modules
        .iter()
        .map(|m| match (&m.kind, m.kind.name()) {
            (ModuleKind::Terminal, _) => "terminal".to_owned(),
            (_, Some(name)) => format!("{} {name}", m.kind.type_name()),
            (_, None) => m.kind.type_name().to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections;

    const OLD: &str = "- id: A1\n  name: shop-db1\n  group: shop\n  teams:\n    - shop\n  host: db1.shop.example.com\n  port: 2222\n  modules:\n    - type: terminal\n    - type: files\n    - type: database\n      name: mysql\n      engine: mysql\n      local-port: 33101\n      target: /var/run/mysqld/mysqld.sock\n";

    fn connection(block: &str) -> Connection {
        connections::parse_block(block).unwrap()
    }

    #[test]
    fn a_new_module_is_an_extension() {
        let new = format!(
            "{OLD}    - type: forward\n      name: grafana\n      local-port: 48300\n      target: 127.0.0.1:3000\n"
        );
        let d = diff(Some(OLD), &new, &CONNECTIONS).unwrap();
        assert_eq!(d.kind, ChangeKind::Extend);
        assert!(d.fields.is_empty());
        assert_eq!(d.labels(), vec!["adds Forward “grafana”".to_owned()]);
        assert_eq!(d.items.iter().filter(|i| i.state == State::Same).count(), 3);
    }

    #[test]
    fn a_moved_host_and_a_removed_module_are_a_change() {
        let new = OLD
            .replace("db1.shop.example.com", "db1-new.shop.example.com")
            .replace("    - type: files\n", "")
            .replace("33101", "33102");
        let d = diff(Some(OLD), &new, &CONNECTIONS).unwrap();
        assert_eq!(d.kind, ChangeKind::Change);
        assert_eq!(d.fields.len(), 1);
        assert_eq!(d.fields[0].field, "host");
        assert_eq!(d.fields[0].before.as_deref(), Some("db1.shop.example.com"));
        let labels = d.labels();
        assert!(labels.contains(&"removes Files".to_owned()), "{labels:?}");
        assert!(labels.contains(&"changes Database “mysql”".to_owned()), "{labels:?}");
        let changed = d.items.iter().find(|i| i.state == State::Changed).unwrap();
        assert_eq!(changed.fields[0].field, "local-port");
        let risks = connection_risks(Some(&connection(OLD)), &connection(&new));
        assert!(
            risks
                .iter()
                .any(|r| r.starts_with("Logins of “shop-db1” go to another server")),
            "{risks:?}"
        );
        assert!(risks.iter().any(|r| r == "Removes the module Files"), "{risks:?}");
        assert!(
            risks.iter().any(|r| r.starts_with("Team connection (shop)")),
            "{risks:?}"
        );
    }

    #[test]
    fn an_added_team_tag_extends_and_an_ignored_id_does_not_count() {
        let new = OLD
            .replace("    - shop\n", "    - shop\n    - finance\n")
            .replace("A1", "B2");
        let d = diff(Some(OLD), &new, &CONNECTIONS).unwrap();
        assert_eq!(d.kind, ChangeKind::Extend);
        assert_eq!(d.labels(), vec!["teams".to_owned()]);
        assert!(diff(Some(OLD), OLD, &CONNECTIONS).unwrap().is_empty());
    }

    #[test]
    fn a_new_item_is_an_add_with_all_lines_added() {
        let d = diff(None, OLD, &CONNECTIONS).unwrap();
        assert_eq!(d.kind, ChangeKind::Add);
        assert!(d.lines.iter().all(|l| matches!(l, Line::Added(_))));
        assert!(d.items.iter().all(|i| i.state == State::Added));
        let risks = connection_risks(None, &connection(OLD));
        assert_eq!(risks[0], "New host db1.shop.example.com:2222");
        assert!(risks.iter().any(|r| r.starts_with("No host key pinned")), "{risks:?}");
    }

    #[test]
    fn line_diff_folds_unchanged_runs() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let new = "a\nb\nc\nd\nE\nf\ng\nh\n";
        let lines = line_diff(old, new, 1);
        assert_eq!(
            lines,
            vec![
                Line::Gap(3),
                Line::Same("d".into()),
                Line::Removed("e".into()),
                Line::Added("E".into()),
                Line::Same("f".into()),
                Line::Gap(2),
            ]
        );
    }

    #[test]
    fn merge_keeps_both_changes_or_refuses() {
        let base = "a\nb\nc\nd\n";
        assert_eq!(
            merge(base, "a\nB\nc\nd\n", "a\nb\nc\nD\n").as_deref(),
            Some("a\nB\nc\nD\n")
        );
        assert_eq!(
            merge(base, "a\nB\nC\nd\n", "a\nb\nC\nd\n").as_deref(),
            Some("a\nB\nC\nd\n"),
            "one of two neighbouring changes is the same"
        );
        assert_eq!(
            merge(base, "a\nB\nc\nd\n", "a\nb\nC\nd\n").as_deref(),
            Some("a\nB\nC\nd\n"),
            "neighbouring lines"
        );
        assert_eq!(merge(base, "a\nB\nc\nd\n", "a\nX\nc\nd\n"), None);
        assert_eq!(
            merge(base, "a\nB\nc\nd\n", "a\nB\nc\nd\n").as_deref(),
            Some("a\nB\nc\nd\n")
        );
        assert_eq!(merge(base, base, "a\nc\nd\n").as_deref(), Some("a\nc\nd\n"));
        assert_eq!(
            merge(base, "a\nb\nc\nd\ne\n", "z\na\nb\nc\nd\n").as_deref(),
            Some("z\na\nb\nc\nd\ne\n")
        );
        assert_eq!(
            merge(base, "a\nb\nx\nc\nd\n", "a\nb\ny\nc\nd\n"),
            None,
            "two insertions at one place"
        );
        assert_eq!(
            merge(base, "a\nb\nx\nc\nd\n", "a\nb\nC\nd\n"),
            None,
            "an insertion at the edge of a change"
        );
    }

    #[test]
    fn revert_takes_back_one_change_only() {
        let (before, after) = ("n: a\nport: 1\nkey: k\n", "n: a\nport: 2\nkey: k\n");
        assert_eq!(revert(after, before, Some(after)), Revert::Put(before.into()));
        assert_eq!(revert(after, before, Some(before)), Revert::Done);
        assert_eq!(revert(after, before, Some("n: a\nport: 3\nkey: k\n")), Revert::Conflict);
        assert_eq!(
            revert(after, before, Some("n: a\nport: 2\nkey: k\nuser: me\n")),
            Revert::Put("n: a\nport: 1\nkey: k\nuser: me\n".into()),
            "a later change elsewhere stays"
        );
        assert_eq!(revert(after, before, None), Revert::Missing);
        assert_eq!(revert(after, "", Some(after)), Revert::Remove);
        assert_eq!(
            revert(after, "", Some(before)),
            Revert::Conflict,
            "an added item changed since is not removed"
        );
        assert_eq!(revert(after, "", None), Revert::Done);
        assert_eq!(revert("", after, None), Revert::Put(after.into()));
    }

    #[test]
    fn word_diff_keeps_the_text() {
        let parts = word_diff(
            "Sum of all active subscriptions",
            "Sum of the prices of all active subscriptions",
        );
        let after: String = parts
            .iter()
            .filter(|p| p.state != State::Removed)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(after, "Sum of the prices of all active subscriptions");
        assert!(
            parts
                .iter()
                .any(|p| p.state == State::Added && p.text.contains("prices"))
        );
    }

    #[test]
    fn item_text_of_a_list_item_with_a_comment() {
        assert_eq!(
            item_map_text("# finance\n- term: MRR\n  aliases: x\n"),
            "term: MRR\naliases: x\n"
        );
        assert_eq!(item_map_text("  - id: 1\n    name: a\n"), "id: 1\nname: a\n");
        assert_eq!(revision("a"), revision("a"));
        assert_ne!(revision("a"), revision("b"));
    }
}
