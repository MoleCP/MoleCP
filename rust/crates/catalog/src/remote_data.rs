//! Remote MCP servers in the Data tab (ADR 0036), pure part: which reviewed tools stand for "list tables",
//! "describe a table" and "run a query", how their answers become rows (JSON, TSV, Markdown, CSV), table and column
//! lists from those rows, and the tool browser's form built from a tool's input schema. MCP servers answer in many
//! shapes – everything here is best effort and falls back to showing the text. The calls run in
//! `molecp_data::mcp_data`.

use std::collections::BTreeMap;

use molecp_core::models::DatabaseEngine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::catalog::{CatalogColumn, CatalogTable};
use crate::remote::RemoteTool;

/// Rows parsed from a tool answer. `None` = NULL.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    /// Text after the table that is not a row ("… more than 500 rows").
    pub note: Option<String>,
}

/// A tool answer as the Data tab shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolAnswer {
    /// All text content blocks, joined by a blank line (non-text blocks are named: "[image/png]").
    pub text: String,
    /// `structuredContent` (or a text block that is JSON) pretty printed.
    pub json: Option<String>,
    /// The answer as a table, when one of the known shapes matched.
    pub table: Option<Rows>,
    /// `isError` of the tool result – the text is the server's error message.
    pub is_error: bool,
}

/// Reads a `tools/call` result.
pub fn answer(result: &Value) -> ToolAnswer {
    let mut texts = Vec::new();
    for block in result.get("content").and_then(Value::as_array).into_iter().flatten() {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => texts.push(block.get("text").and_then(Value::as_str).unwrap_or_default().to_owned()),
            Some("resource") => {
                let resource = block.get("resource");
                let text = resource.and_then(|r| r.get("text")).and_then(Value::as_str);
                let uri = resource
                    .and_then(|r| r.get("uri"))
                    .and_then(Value::as_str)
                    .unwrap_or("resource");
                texts.push(text.map_or_else(|| format!("[{uri}]"), str::to_owned));
            }
            Some(other) => {
                let mime = block.get("mimeType").and_then(Value::as_str).unwrap_or(other);
                texts.push(format!("[{mime}]"));
            }
            None => {}
        }
    }
    let text = texts.join("\n\n");
    let structured = result.get("structuredContent").filter(|v| !v.is_null());
    let parsed_text = serde_json::from_str::<Value>(text.trim())
        .ok()
        .filter(|v| v.is_object() || v.is_array());
    let json_value = structured.cloned().or(parsed_text);
    let table = json_value
        .as_ref()
        .and_then(rows_from_json)
        .or_else(|| rows_from_text(&text));
    ToolAnswer {
        json: json_value.and_then(|v| serde_json::to_string_pretty(&v).ok()),
        table,
        is_error: result.get("isError").and_then(Value::as_bool).unwrap_or(false),
        text,
    }
}

/// A JSON value as a grid cell: strings as they are, `null` as NULL, everything else as compact JSON.
fn cell(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

fn rows_of_objects(items: &[Value]) -> Option<Rows> {
    let objects: Vec<&Map<String, Value>> = items.iter().map(Value::as_object).collect::<Option<_>>()?;
    let mut columns: Vec<String> = Vec::new();
    for object in &objects {
        for key in object.keys() {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
    }
    if columns.is_empty() {
        return None;
    }
    let rows = objects
        .iter()
        .map(|o| columns.iter().map(|c| o.get(c).and_then(cell)).collect())
        .collect();
    Some(Rows {
        columns,
        rows,
        note: None,
    })
}

fn rows_of_arrays(columns: Vec<String>, items: &[Value]) -> Option<Rows> {
    let rows: Vec<Vec<Option<String>>> = items
        .iter()
        .map(|r| r.as_array().map(|cells| cells.iter().map(cell).collect()))
        .collect::<Option<_>>()?;
    let width = rows.iter().map(Vec::len).max().unwrap_or(0).max(columns.len());
    if width == 0 {
        return None;
    }
    let mut columns = columns;
    for i in columns.len()..width {
        columns.push(format!("column{}", i + 1));
    }
    let rows = rows
        .into_iter()
        .map(|mut r| {
            r.resize(width, None);
            r
        })
        .collect();
    Some(Rows {
        columns,
        rows,
        note: None,
    })
}

/// Known JSON shapes: a list of objects, `{columns, rows}`, an object holding one list (`{"tables": […]}`), a list
/// of scalars, a flat object (key / value).
pub fn rows_from_json(value: &Value) -> Option<Rows> {
    match value {
        Value::Array(items) if items.is_empty() => None,
        Value::Array(items) if items.iter().all(Value::is_object) => rows_of_objects(items),
        Value::Array(items) if items.iter().all(Value::is_array) => rows_of_arrays(Vec::new(), items),
        Value::Array(items) if items.iter().all(|v| !v.is_object() && !v.is_array()) => Some(Rows {
            columns: vec!["value".into()],
            rows: items.iter().map(|v| vec![cell(v)]).collect(),
            note: None,
        }),
        Value::Object(object) => {
            if let (Some(columns), Some(rows)) = (object.get("columns"), object.get("rows").and_then(Value::as_array)) {
                let names: Vec<String> = columns
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| {
                        c.as_str()
                            .or_else(|| c.get("name").and_then(Value::as_str))
                            .map(str::to_owned)
                    })
                    .collect();
                if rows.iter().all(Value::is_object) && !rows.is_empty() {
                    return rows_of_objects(rows);
                }
                return rows_of_arrays(names, rows);
            }
            let lists: Vec<&Vec<Value>> = object.values().filter_map(Value::as_array).collect();
            if let [list] = lists.as_slice()
                && let Some(rows) = rows_from_json(&Value::Array((*list).clone()))
            {
                return Some(rows);
            }
            if object.is_empty() || object.values().any(|v| v.is_object() || v.is_array()) {
                return None;
            }
            Some(Rows {
                columns: vec!["key".into(), "value".into()],
                rows: object.iter().map(|(k, v)| vec![Some(k.clone()), cell(v)]).collect(),
                note: None,
            })
        }
        _ => None,
    }
}

/// `\n`, `\t`, `\\` and `\0` of `mysql --batch`-like output.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Splits rows of a delimited text: the first line is the header, rows need its field count; the first line that
/// does not fit ends the table (the rest is the note).
fn delimited(
    lines: &[&str],
    split: &dyn Fn(&str) -> Vec<String>,
    value: &dyn Fn(String) -> Option<String>,
) -> Option<Rows> {
    let (header, rest) = lines.split_first()?;
    let columns = split(header);
    if columns.len() < 2 || columns.iter().any(String::is_empty) {
        return None;
    }
    let mut rows = Vec::new();
    let mut note = Vec::new();
    for line in rest {
        let fields = split(line);
        if note.is_empty() && fields.len() == columns.len() {
            rows.push(fields.into_iter().map(value).collect());
        } else if !line.trim().is_empty() {
            note.push(line.trim());
        }
    }
    // a "table" whose lines mostly did not fit is prose with a delimiter in it
    if rows.len() < note.len() {
        return None;
    }
    Some(Rows {
        columns,
        rows,
        note: (!note.is_empty()).then(|| note.join("\n")),
    })
}

/// Tab separated (first line = header, `NULL` = NULL, backslash escapes), a Markdown table, or CSV with plain
/// header names.
pub fn rows_from_text(text: &str) -> Option<Rows> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .skip_while(|l| l.trim().is_empty())
        .collect();
    let lines: Vec<&str> = {
        let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
        lines[..end].to_vec()
    };
    if lines.first()?.contains('\t') {
        let split = |l: &str| l.split('\t').map(str::to_owned).collect();
        // NULL markers are compared before the escapes are resolved (`\N` vs. a text "\N")
        let value = |f: String| (f != "NULL" && f != "\\N").then(|| unescape(&f));
        let mut rows = delimited(&lines, &split, &value)?;
        rows.columns = rows.columns.iter().map(|c| unescape(c)).collect();
        return Some(rows);
    }
    if lines.first()?.trim_start().starts_with('|') {
        return markdown(&lines);
    }
    let header = lines.first()?;
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || "_.$".contains(c));
    if header.contains(',') && header.split(',').all(|h| plain(h.trim())) {
        return delimited(&lines, &csv_fields, &Some);
    }
    None
}

/// The answer of a tool that returns rows (the query tool): a known table shape, or – since a query answer is
/// always a table – text without delimiters as one column (`COUNT(*)\n2500`: header line, one value per line).
pub fn query_rows(answer: &ToolAnswer) -> Option<Rows> {
    if let Some(rows) = &answer.table {
        return Some(rows.clone());
    }
    let mut lines = answer.text.lines().map(str::trim_end).filter(|l| !l.is_empty());
    let header = lines.next()?.trim();
    if header.is_empty() || answer.json.is_some() {
        return None;
    }
    Some(Rows {
        columns: vec![unescape(header)],
        rows: lines
            .map(|l| vec![(l != "NULL" && l != "\\N").then(|| unescape(l))])
            .collect(),
        note: None,
    })
}

fn markdown(lines: &[&str]) -> Option<Rows> {
    let cells = |line: &str| -> Vec<String> {
        let inner = line.trim().trim_start_matches('|');
        let inner = inner.strip_suffix('|').unwrap_or(inner);
        inner.split('|').map(|c| c.trim().replace("<br>", "\n")).collect()
    };
    let separator = |line: &str| {
        let line = line.trim();
        line.starts_with('|') && line.chars().all(|c| "|-: ".contains(c)) && line.contains('-')
    };
    let table: Vec<&str> = lines
        .iter()
        .copied()
        .take_while(|l| l.trim_start().starts_with('|'))
        .collect();
    let (header, rest) = table.split_first()?;
    let columns = cells(header);
    let rows: Vec<Vec<Option<String>>> = rest
        .iter()
        .filter(|l| !separator(l))
        .map(|l| {
            let mut row: Vec<Option<String>> = cells(l).into_iter().map(|c| (c != "NULL").then_some(c)).collect();
            row.resize(columns.len(), None);
            row
        })
        .collect();
    let note: Vec<&str> = lines[table.len()..]
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    Some(Rows {
        columns,
        rows,
        note: (!note.is_empty()).then(|| note.join("\n")),
    })
}

/// One CSV line (RFC 4180 quotes; a line break inside quotes is not supported – such answers stay text).
fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if field.is_empty() => quoted = true,
            (',', false) => fields.push(std::mem::take(&mut field)),
            (c, _) => field.push(c),
        }
    }
    fields.push(field);
    fields
}

// MARK: table and column lists

fn column_index(rows: &Rows, names: &[&str]) -> Option<usize> {
    names
        .iter()
        .find_map(|name| rows.columns.iter().position(|c| c.trim().eq_ignore_ascii_case(name)))
}

fn value_at(row: &[Option<String>], index: Option<usize>) -> Option<String> {
    index
        .and_then(|i| row.get(i).cloned().flatten())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// Tables of a "list tables" answer: columns like `TABLE_SCHEMA` / `schema` / `database`, `TABLE_NAME` / `name`,
/// `TABLE_TYPE`, `TABLE_ROWS`, `TABLE_COMMENT` – or one column of `schema.table` names. Tables without a schema are
/// left out (the Data tab qualifies every table).
pub fn tables_from(rows: &Rows) -> Vec<CatalogTable> {
    let schema = column_index(
        rows,
        &[
            "table_schema",
            "schema",
            "schema_name",
            "database",
            "db",
            "table_catalog",
        ],
    );
    let name = column_index(rows, &["table_name", "table", "name", "tablename"]);
    let kind = column_index(rows, &["table_type", "type", "kind"]);
    let count = column_index(
        rows,
        &["table_rows", "rows", "row_count", "estimated_rows", "rows_estimate"],
    );
    let comment = column_index(rows, &["table_comment", "comment", "description", "remarks"]);
    let single = (rows.columns.len() == 1).then_some(0);
    let mut tables: Vec<CatalogTable> = rows
        .rows
        .iter()
        .filter_map(|row| {
            let (schema, name) = match (value_at(row, schema), value_at(row, name.or(single))) {
                (Some(schema), Some(name)) => (schema, name),
                (None, Some(qualified)) => {
                    let (schema, name) = qualified.rsplit_once('.')?;
                    (schema.to_owned(), name.to_owned())
                }
                _ => return None,
            };
            let view = value_at(row, kind).map(|k| k.to_ascii_uppercase().contains("VIEW"));
            Some(CatalogTable {
                schema,
                name,
                comment: value_at(row, comment),
                // estimates come as integers or floats ("1.2e4"); out of range = unknown
                rows: value_at(row, count)
                    .and_then(|r| r.parse::<f64>().ok())
                    .filter(|r| (0.0..9.0e15).contains(r))
                    .and_then(|r| format!("{r:.0}").parse::<i64>().ok()),
                view: view.filter(|v| *v),
                columns: Vec::new(),
            })
        })
        .collect();
    tables.sort_by(|a, b| (&a.schema, &a.name).cmp(&(&b.schema, &b.name)));
    tables.dedup_by(|a, b| a.schema == b.schema && a.name == b.name);
    tables
}

/// A column of a "describe table" answer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DescribedColumn {
    pub name: String,
    pub kind: String,
    pub nullable: bool,
    /// PRI / UNI / MUL as `SHOW COLUMNS` says, else "".
    pub key: String,
    pub default_value: Option<String>,
    pub extra: String,
    pub comment: String,
}

/// Columns of a "describe table" answer (`SHOW COLUMNS` / `information_schema.COLUMNS`-like column names).
pub fn columns_from(rows: &Rows) -> Vec<DescribedColumn> {
    let name = column_index(rows, &["column_name", "field", "name", "column"]);
    let kind = column_index(rows, &["column_type", "type", "data_type", "datatype"]);
    let nullable = column_index(rows, &["is_nullable", "nullable", "null", "notnull"]);
    let key = column_index(rows, &["column_key", "key", "key_type", "pk"]);
    let default = column_index(rows, &["column_default", "default", "default_value"]);
    let extra = column_index(rows, &["extra"]);
    let comment = column_index(rows, &["column_comment", "comment", "description", "remarks"]);
    let not_null_column =
        nullable.is_some_and(|i| rows.columns.get(i).is_some_and(|c| c.eq_ignore_ascii_case("notnull")));
    rows.rows
        .iter()
        .filter_map(|row| {
            let name = value_at(row, name)?;
            let flag =
                value_at(row, nullable).map(|v| matches!(v.to_ascii_lowercase().as_str(), "yes" | "true" | "1" | "t"));
            let key = value_at(row, key).unwrap_or_default();
            let key = match key.to_ascii_lowercase().as_str() {
                "true" | "1" | "t" | "yes" | "primary" | "primary key" => "PRI".to_owned(),
                "false" | "0" | "f" | "no" => String::new(),
                _ => key,
            };
            Some(DescribedColumn {
                name,
                kind: value_at(row, kind).unwrap_or_default(),
                nullable: flag.is_none_or(|f| f != not_null_column),
                key,
                default_value: value_at(row, default).filter(|d| d != "NULL"),
                extra: value_at(row, extra).unwrap_or_default(),
                comment: value_at(row, comment).unwrap_or_default(),
            })
        })
        .collect()
}

/// Catalog columns of a described table (completion, column kinds).
pub fn catalog_columns(columns: &[DescribedColumn]) -> Vec<CatalogColumn> {
    columns
        .iter()
        .map(|c| CatalogColumn {
            name: c.name.clone(),
            kind: c.kind.clone(),
            comment: (!c.comment.is_empty()).then(|| c.comment.clone()),
        })
        .collect()
}

// MARK: tool roles

/// A property of a tool's input schema.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Property {
    name: String,
    kind: String,
    required: bool,
}

fn properties(schema: &str) -> Vec<Property> {
    let Ok(value) = serde_json::from_str::<Value>(schema) else {
        return Vec::new();
    };
    let required: Vec<&str> = value
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    value
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(name, p)| Property {
            name: name.clone(),
            kind: type_name(p),
            required: required.contains(&name.as_str()),
        })
        .collect()
}

fn type_name(property: &Value) -> String {
    match property.get("type") {
        Some(Value::String(t)) => t.clone(),
        // ["string", "null"]
        Some(Value::Array(types)) => types
            .iter()
            .filter_map(Value::as_str)
            .find(|t| *t != "null")
            .unwrap_or("string")
            .to_owned(),
        _ if property.get("enum").is_some() => "string".into(),
        _ => String::new(),
    }
}

/// How the Data tab calls a tool: the argument that takes the SQL / table name and, for "describe", an optional
/// separate schema argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub tool: String,
    /// Argument for the SQL text (query) or the table (describe); `None` for "list tables".
    pub argument: Option<String>,
    /// "describe": schema / database argument – then `argument` gets the bare table name.
    pub schema_argument: Option<String>,
}

/// The tools the Data tab uses, recognized by name and input schema.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DataTools {
    pub list_tables: Option<ToolCall>,
    pub describe: Option<ToolCall>,
    pub query: Option<ToolCall>,
}

const QUERY_NAMES: &[&str] = &[
    "query",
    "run_query",
    "execute_query",
    "sql",
    "run_sql",
    "execute_sql",
    "select",
    "read_query",
];
const QUERY_ARGS: &[&str] = &["sql", "query", "statement", "sql_query", "q"];
const LIST_NAMES: &[&str] = &[
    "list_tables",
    "get_tables",
    "tables",
    "show_tables",
    "list_objects",
    "list_relations",
];
const DESCRIBE_NAMES: &[&str] = &[
    "describe_table",
    "describe",
    "get_table_schema",
    "table_schema",
    "get_columns",
    "list_columns",
    "columns",
    "get_table_info",
];
const TABLE_ARGS: &[&str] = &["table", "table_name", "name", "object", "relation"];
const SCHEMA_ARGS: &[&str] = &["schema", "database", "schema_name", "db"];

fn named<'a>(tools: &'a [RemoteTool], names: &[&str]) -> Vec<&'a RemoteTool> {
    // exact names first (in the list's order), then names that end with one (`mysql_query`, `db.list_tables`)
    let mut found: Vec<&RemoteTool> = names
        .iter()
        .filter_map(|n| tools.iter().find(|t| t.name.eq_ignore_ascii_case(n)))
        .collect();
    for n in names {
        for t in tools {
            let lower = t.name.to_ascii_lowercase();
            let suffixed = [format!("_{n}"), format!(".{n}"), format!("-{n}")]
                .iter()
                .any(|s| lower.ends_with(s.as_str()));
            if suffixed && !found.iter().any(|f| f.name == t.name) {
                found.push(t);
            }
        }
    }
    found
}

/// Only the given arguments may be required – a tool that needs more can't be called by the Data tab.
fn only_required(props: &[Property], allowed: &[&str]) -> bool {
    props
        .iter()
        .filter(|p| p.required)
        .all(|p| allowed.contains(&p.name.as_str()))
}

fn string_arg<'a>(props: &'a [Property], names: &[&str]) -> Option<&'a Property> {
    names.iter().find_map(|n| {
        props
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(n) && matches!(p.kind.as_str(), "string" | ""))
    })
}

/// The user's choice for one role of an MCP server in the Data tab (ADR 0075): this tool, or none at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoleChoice {
    Tool(String),
    Off,
}

/// Role choices of one MCP server ("Use as Table List" in the Data tab) – `None` = recognized by name and schema.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DataRoles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tables: Option<RoleChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<RoleChoice>,
}

impl DataRoles {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// How the tool is called as the query tool – `None` when it has no SQL argument or needs more than that. An optional
/// database argument carries the Query tab's chosen database (else the table names get its prefix –
/// `molecp_sql::qualify`, 2026-11-26).
pub fn query_call(tool: &RemoteTool) -> Option<ToolCall> {
    let props = properties(&tool.schema);
    let arg = string_arg(&props, QUERY_ARGS)?;
    let schema = string_arg(&props, SCHEMA_ARGS);
    let mut allowed = vec![arg.name.as_str()];
    allowed.extend(schema.map(|s| s.name.as_str()));
    only_required(&props, &allowed).then(|| ToolCall {
        tool: tool.name.clone(),
        argument: Some(arg.name.clone()),
        schema_argument: schema.map(|s| s.name.clone()),
    })
}

/// How the tool is called as the table list – `None` when it needs an argument.
pub fn list_call(tool: &RemoteTool) -> Option<ToolCall> {
    only_required(&properties(&tool.schema), &[]).then(|| ToolCall {
        tool: tool.name.clone(),
        argument: None,
        schema_argument: None,
    })
}

/// A role: the user's choice wins; a chosen tool that is gone, no longer confirmed or changed its arguments counts as
/// no choice.
fn role(
    tools: &[RemoteTool],
    choice: Option<&RoleChoice>,
    names: &[&str],
    call: fn(&RemoteTool) -> Option<ToolCall>,
) -> Option<ToolCall> {
    match choice {
        Some(RoleChoice::Off) => return None,
        Some(RoleChoice::Tool(name)) => {
            if let Some(found) = tools.iter().find(|t| t.name == *name).and_then(call) {
                return Some(found);
            }
        }
        None => {}
    }
    named(tools, names).into_iter().find_map(call)
}

/// Picks the tools for the Data tab among `tools` (the caller passes only the tools the user confirmed for read).
pub fn data_tools(tools: &[RemoteTool], roles: &DataRoles) -> DataTools {
    let query = role(tools, roles.query.as_ref(), QUERY_NAMES, query_call);
    let list_tables = role(tools, roles.tables.as_ref(), LIST_NAMES, list_call);
    let describe = named(tools, DESCRIBE_NAMES).into_iter().find_map(|t| {
        let props = properties(&t.schema);
        let table = string_arg(&props, TABLE_ARGS)?;
        let schema = string_arg(&props, SCHEMA_ARGS);
        let mut allowed = vec![table.name.as_str()];
        allowed.extend(schema.map(|s| s.name.as_str()));
        only_required(&props, &allowed).then(|| ToolCall {
            tool: t.name.clone(),
            argument: Some(table.name.clone()),
            schema_argument: schema.map(|s| s.name.clone()),
        })
    });
    DataTools {
        list_tables,
        describe,
        query,
    }
}

/// SQL dialect of the server, from the tools' names and descriptions: PostgreSQL when they mention it, else MySQL.
/// `true` = guessed (neither was mentioned).
pub fn engine(tools: &[RemoteTool]) -> (DatabaseEngine, bool) {
    let text = tools
        .iter()
        .map(|t| format!("{} {}", t.name, t.description))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if text.contains("postgres") || text.contains("psql") {
        (DatabaseEngine::Postgresql, false)
    } else if text.contains("mysql") || text.contains("mariadb") {
        (DatabaseEngine::Mysql, false)
    } else {
        (DatabaseEngine::Mysql, true)
    }
}

/// Arguments of a "describe" call for `schema.table`.
pub fn describe_arguments(call: &ToolCall, schema: &str, table: &str) -> Value {
    let mut args = Map::new();
    if let Some(name) = &call.argument {
        let value = if call.schema_argument.is_some() {
            table.to_owned()
        } else {
            format!("{schema}.{table}")
        };
        args.insert(name.clone(), Value::String(value));
    }
    if let Some(name) = &call.schema_argument {
        args.insert(name.clone(), Value::String(schema.to_owned()));
    }
    Value::Object(args)
}

/// Arguments of a "query" call; `database` goes into the tool's database argument when it has one.
pub fn query_arguments(call: &ToolCall, sql: &str, database: Option<&str>) -> Value {
    let mut args = Map::new();
    if let Some(name) = &call.argument {
        args.insert(name.clone(), Value::String(sql.to_owned()));
    }
    if let (Some(name), Some(db)) = (&call.schema_argument, database.filter(|d| !d.is_empty())) {
        args.insert(name.clone(), Value::String(db.to_owned()));
    }
    Value::Object(args)
}

// MARK: tool browser form

/// Input kind of a form field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    /// SQL, code or long text (a text area).
    Multiline,
    Integer,
    Number,
    Boolean,
    /// One of `options`.
    Choice,
    /// Arrays, objects or anything without a simple type: JSON text.
    Json,
}

impl FieldKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Multiline => "multiline",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Choice => "choice",
            Self::Json => "json",
        }
    }
}

/// One input of the tool browser's form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    pub name: String,
    pub kind: FieldKind,
    pub required: bool,
    pub description: String,
    /// The schema's `default` as text (shown as placeholder; an empty field is left out of the call).
    pub default: Option<String>,
    pub options: Vec<String>,
}

const LONG_TEXT: &[&str] = &[
    "sql",
    "query",
    "statement",
    "code",
    "script",
    "body",
    "text",
    "content",
    "sql_query",
];

/// The form of a tool: required fields first, then the rest (each group by name – the schema's order is not kept).
pub fn form(schema: &str) -> Vec<FormField> {
    let Ok(value) = serde_json::from_str::<Value>(schema) else {
        return Vec::new();
    };
    let required: Vec<&str> = value
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut fields: Vec<FormField> = value
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(name, p)| {
            let options: Vec<String> = p
                .get("enum")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(cell)
                .collect();
            let kind = if options.is_empty() {
                match type_name(p).as_str() {
                    "string" if LONG_TEXT.contains(&name.to_ascii_lowercase().as_str()) => FieldKind::Multiline,
                    "string" => FieldKind::Text,
                    "integer" => FieldKind::Integer,
                    "number" => FieldKind::Number,
                    "boolean" => FieldKind::Boolean,
                    _ => FieldKind::Json,
                }
            } else {
                FieldKind::Choice
            };
            FormField {
                name: name.clone(),
                kind,
                required: required.contains(&name.as_str()),
                description: p
                    .get("description")
                    .or_else(|| p.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                default: p.get("default").and_then(cell),
                options,
            }
        })
        .collect();
    fields.sort_by_key(|f| !f.required);
    fields
}

/// The call's arguments from the form's text values: empty optional fields are left out, required ones must be
/// set, numbers / booleans / choices / JSON are checked. Fields the form does not have are refused.
pub fn arguments(fields: &[FormField], values: &BTreeMap<String, String>) -> Result<Value, String> {
    if let Some(unknown) = values.keys().find(|k| !fields.iter().any(|f| &f.name == *k)) {
        return Err(format!("Unknown argument “{unknown}”"));
    }
    let mut args = Map::new();
    for field in fields {
        let raw = values.get(&field.name).map_or("", String::as_str);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            if field.required {
                return Err(format!("“{}” is required", field.name));
            }
            continue;
        }
        let value = match field.kind {
            FieldKind::Text | FieldKind::Multiline => Value::String(raw.to_owned()),
            FieldKind::Integer => trimmed
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| format!("“{}” must be a whole number", field.name))?,
            FieldKind::Number => trimmed
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .ok_or_else(|| format!("“{}” must be a number", field.name))?,
            FieldKind::Boolean => match trimmed {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => return Err(format!("“{}” must be true or false", field.name)),
            },
            FieldKind::Choice => {
                if !field.options.iter().any(|o| o == trimmed) {
                    return Err(format!("“{}” must be one of {}", field.name, field.options.join(", ")));
                }
                // enums of numbers stay numbers
                serde_json::from_str::<Value>(trimmed)
                    .ok()
                    .filter(|v| v.is_number() || v.is_boolean())
                    .unwrap_or_else(|| Value::String(trimmed.to_owned()))
            }
            FieldKind::Json => serde_json::from_str::<Value>(trimmed)
                .map_err(|e| format!("“{}” is not valid JSON: {e}", field.name))?,
        };
        args.insert(field.name.clone(), value);
    }
    Ok(Value::Object(args))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(name: &str, schema: &Value, description: &str) -> RemoteTool {
        RemoteTool {
            name: name.into(),
            description: description.into(),
            schema: schema.to_string(),
            read_only_hint: Some(true),
        }
    }

    #[test]
    fn tsv_answer_with_note_and_nulls() {
        let result = json!({"content": [{"type": "text", "text":
            "TABLE_SCHEMA\tTABLE_NAME\tTABLE_TYPE\tTABLE_ROWS\nshop_dev\tcustomers\tBASE TABLE\t2500\n\
             shop_dev\tv_active\tVIEW\tNULL\n… more than 500 rows – add a LIMIT"}]});
        let a = answer(&result);
        let rows = a.table.unwrap();
        assert_eq!(rows.columns.len(), 4);
        assert_eq!(rows.rows.len(), 2);
        assert_eq!(rows.rows[1][3], None);
        assert!(rows.note.unwrap().starts_with("… more"));
        let tables = tables_from(&Rows {
            columns: rows.columns,
            rows: rows.rows,
            note: None,
        });
        assert_eq!(tables[0].qualified_name(), "shop_dev.customers");
        assert_eq!(tables[0].rows, Some(2500));
        assert_eq!(tables[1].view, Some(true));
        assert!(!a.is_error);
    }

    #[test]
    fn json_shapes() {
        let objects = rows_from_json(&json!([{"a": 1, "b": null}, {"a": 2, "c": {"x": 1}}])).unwrap();
        assert_eq!(objects.columns, vec!["a", "b", "c"]);
        assert_eq!(objects.rows[1], vec![Some("2".into()), None, Some("{\"x\":1}".into())]);
        let columns_rows = rows_from_json(&json!({"columns": ["id", "n"], "rows": [[1, "x"], [2]]})).unwrap();
        assert_eq!(columns_rows.rows[1], vec![Some("2".into()), None]);
        let wrapped = rows_from_json(&json!({"tables": [{"schema": "s", "name": "t"}], "count": 1})).unwrap();
        assert_eq!(tables_from(&wrapped)[0].qualified_name(), "s.t");
        let flat = rows_from_json(&json!({"version": "8.4", "uptime": 12})).unwrap();
        assert_eq!(flat.columns, vec!["key", "value"]);
        let structured = answer(&json!({"content": [{"type": "text", "text": "done"}],
            "structuredContent": {"result": [{"id": 1}]}}));
        assert_eq!(structured.table.unwrap().rows.len(), 1);
        assert!(structured.json.unwrap().contains("\"result\""));
        let names = rows_from_json(&json!(["a.t1", "b.t2"])).unwrap();
        assert_eq!(tables_from(&names)[1].qualified_name(), "b.t2");
    }

    #[test]
    fn text_shapes() {
        let md = rows_from_text("| id | name |\n|---|:---|\n| 1 | a<br>b |\n| 2 | NULL |\n\n2 rows").unwrap();
        assert_eq!(
            md.rows,
            vec![
                vec![Some("1".into()), Some("a\nb".into())],
                vec![Some("2".into()), None]
            ]
        );
        assert_eq!(md.note.as_deref(), Some("2 rows"));
        let csv = rows_from_text("id,name\n1,\"x, y\"\n2,\"say \"\"hi\"\"\"").unwrap();
        assert_eq!(csv.rows[0][1].as_deref(), Some("x, y"));
        assert_eq!(csv.rows[1][1].as_deref(), Some("say \"hi\""));
        assert!(rows_from_text("Hello, this is prose.\nNothing to see").is_none());
        assert!(rows_from_text("plain text").is_none());
        let escaped = rows_from_text("a\tb\nx\\ny\t\\N").unwrap();
        assert_eq!(escaped.rows[0], vec![Some("x\ny".into()), None]);
        let error = answer(&json!({"content": [{"type": "text", "text": "Only SELECT"}], "isError": true}));
        assert!(error.is_error && error.table.is_none() && error.text == "Only SELECT");
    }

    #[test]
    fn single_column_query_answers() {
        let one = answer(&json!({"content": [{"type": "text", "text": "COUNT(*)\n2500\n"}]}));
        assert!(one.table.is_none());
        let rows = query_rows(&one).unwrap();
        assert_eq!(rows.columns, vec!["COUNT(*)"]);
        assert_eq!(rows.rows, vec![vec![Some("2500".to_owned())]]);
        let empty = query_rows(&answer(&json!({"content": [{"type": "text", "text": "id"}]}))).unwrap();
        assert!(empty.rows.is_empty());
        assert!(query_rows(&answer(&json!({"content": []}))).is_none());
    }

    #[test]
    fn columns_of_describe_answers() {
        let rows = rows_from_text(
            "COLUMN_NAME\tCOLUMN_TYPE\tIS_NULLABLE\tCOLUMN_KEY\tCOLUMN_COMMENT\nid\tint\tNO\tPRI\t\nemail\tvarchar(255)\tYES\t\tmail",
        )
        .unwrap();
        let columns = columns_from(&rows);
        assert_eq!(columns[0].key, "PRI");
        assert!(!columns[0].nullable && columns[1].nullable);
        assert_eq!(catalog_columns(&columns)[1].comment.as_deref(), Some("mail"));
        let pg = rows_from_json(&json!([{"name": "id", "type": "integer", "notnull": true, "pk": true}])).unwrap();
        let pg = columns_from(&pg);
        assert!(!pg[0].nullable);
        assert_eq!(pg[0].key, "PRI");
    }

    #[test]
    fn recognizes_data_tools() {
        let tools = vec![
            tool(
                "list_tables",
                &json!({"type": "object", "properties": {"schema": {"type": "string"}}}),
                "",
            ),
            tool(
                "describe_table",
                &json!({"type": "object", "properties": {"table": {"type": "string"}}, "required": ["table"]}),
                "",
            ),
            tool(
                "query",
                &json!({"type": "object", "properties": {"sql": {"type": "string"}}, "required": ["sql"]}),
                "Runs a MySQL statement",
            ),
            tool(
                "run_query",
                &json!({"type": "object", "properties": {"sql": {"type": "string"}, "token": {"type": "string"}},
                       "required": ["sql", "token"]}),
                "",
            ),
        ];
        let found = data_tools(&tools, &DataRoles::default());
        assert_eq!(found.query.as_ref().unwrap().tool, "query");
        assert_eq!(found.list_tables.as_ref().unwrap().tool, "list_tables");
        let describe = found.describe.unwrap();
        assert_eq!(describe_arguments(&describe, "s", "t"), json!({"table": "s.t"}));
        assert_eq!(
            query_arguments(found.query.as_ref().unwrap(), "SELECT 1", Some("shop")),
            json!({"sql": "SELECT 1"}),
            "no database argument – the statement carries the database"
        );
        let with_db = data_tools(&[tool(
            "query",
            &json!({"properties": {"sql": {"type": "string"}, "database": {"type": "string"}}, "required": ["sql"]}),
            "",
        )], &DataRoles::default())
        .query
        .unwrap();
        assert_eq!(with_db.schema_argument.as_deref(), Some("database"));
        assert_eq!(
            query_arguments(&with_db, "SELECT 1", Some("shop")),
            json!({"sql": "SELECT 1", "database": "shop"})
        );
        assert_eq!(query_arguments(&with_db, "SELECT 1", None), json!({"sql": "SELECT 1"}));
        assert_eq!(engine(&tools), (DatabaseEngine::Mysql, false));
        // a tool that needs an argument the Data tab can't fill is not used
        assert!(data_tools(&tools[3..], &DataRoles::default()).query.is_none());
        let split = tool(
            "pg_describe_table",
            &json!({"properties": {"schema": {"type": "string"}, "table_name": {"type": "string"}},
                   "required": ["schema", "table_name"]}),
            "PostgreSQL",
        );
        let found = data_tools(std::slice::from_ref(&split), &DataRoles::default());
        assert_eq!(
            describe_arguments(found.describe.as_ref().unwrap(), "public", "t"),
            json!({"schema": "public", "table_name": "t"})
        );
        assert_eq!(engine(&[split]), (DatabaseEngine::Postgresql, false));
    }

    #[test]
    fn chosen_roles() {
        let tools = [
            tool("list_tables", &json!({}), ""),
            tool("get_objects", &json!({"properties": {"kind": {"type": "string"}}}), ""),
            tool(
                "search",
                &json!({"properties": {"q": {"type": "string"}}, "required": ["q"]}),
                "",
            ),
            tool(
                "get_ticket",
                &json!({"properties": {"ticket_id": {"type": "string"}}, "required": ["ticket_id"]}),
                "",
            ),
        ];
        let list = |roles: &DataRoles| data_tools(&tools, roles).list_tables.map(|c| c.tool);
        let mut roles = DataRoles::default();
        assert_eq!(list(&roles).as_deref(), Some("list_tables"));
        roles.tables = Some(RoleChoice::Tool("get_objects".into()));
        assert_eq!(list(&roles).as_deref(), Some("get_objects"));
        roles.tables = Some(RoleChoice::Off);
        assert_eq!(list(&roles), None);
        // needs an argument, or gone (not confirmed any more): recognized by name again
        for name in ["get_ticket", "gone"] {
            roles.tables = Some(RoleChoice::Tool(name.into()));
            assert_eq!(list(&roles).as_deref(), Some("list_tables"), "{name}");
        }
        roles.query = Some(RoleChoice::Tool("search".into()));
        let query = data_tools(&tools, &roles).query.unwrap();
        assert_eq!(query_arguments(&query, "SELECT 1", None), json!({"q": "SELECT 1"}));
        roles.query = Some(RoleChoice::Tool("get_ticket".into()));
        assert!(data_tools(&tools, &roles).query.is_none(), "no SQL argument");

        roles.tables = Some(RoleChoice::Off);
        let text = serde_json::to_string(&roles).unwrap();
        assert_eq!(text, r#"{"tables":"off","query":{"tool":"get_ticket"}}"#);
        assert_eq!(serde_json::from_str::<DataRoles>(&text).unwrap(), roles);
        assert!(serde_json::from_str::<DataRoles>("{}").unwrap().is_empty());
    }

    #[test]
    fn form_and_arguments() {
        let schema = json!({"type": "object", "properties": {
            "sql": {"type": "string", "description": "SQL"},
            "limit": {"type": "integer", "default": 100},
            "schema": {"type": "string", "enum": ["a", "b"]},
            "verbose": {"type": "boolean"},
            "ratio": {"type": ["number", "null"]},
            "filters": {"type": "object"}
        }, "required": ["sql"]})
        .to_string();
        let fields = form(&schema);
        assert_eq!(fields[0].name, "sql");
        assert_eq!(fields[0].kind, FieldKind::Multiline);
        let kind = |n: &str| fields.iter().find(|f| f.name == n).unwrap().kind;
        assert_eq!(kind("limit"), FieldKind::Integer);
        assert_eq!(kind("schema"), FieldKind::Choice);
        assert_eq!(kind("ratio"), FieldKind::Number);
        assert_eq!(kind("filters"), FieldKind::Json);
        let values = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
        };
        assert_eq!(
            arguments(
                &fields,
                &values(&[("sql", "SELECT 1"), ("limit", "5"), ("verbose", "true"), ("schema", "")])
            )
            .unwrap(),
            json!({"sql": "SELECT 1", "limit": 5, "verbose": true})
        );
        assert!(
            arguments(&fields, &values(&[("limit", "5")]))
                .unwrap_err()
                .contains("required")
        );
        assert!(arguments(&fields, &values(&[("sql", "x"), ("limit", "5.5")])).is_err());
        assert!(arguments(&fields, &values(&[("sql", "x"), ("schema", "c")])).is_err());
        assert!(arguments(&fields, &values(&[("sql", "x"), ("filters", "{")])).is_err());
        assert!(arguments(&fields, &values(&[("sql", "x"), ("other", "1")])).is_err());
        assert_eq!(
            arguments(&fields, &values(&[("sql", "x"), ("filters", "{\"a\": [1]}")])).unwrap()["filters"],
            json!({"a": [1]})
        );
    }
}
