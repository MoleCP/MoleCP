//! `MongoDB`, `Redis` and `Elasticsearch` modules beyond single requests (ADR 0054, 0084): the data catalog, the structure of a collection /
//! key group and the `Redis` key browser (Data tab pages, row count, MCP `browse_table`).
//!
//! Everything goes through `DatabaseConnection::mongo_documents` / `redis_replies`, which check every request
//! against the read operations / the command allowlist right before the client. The catalog keeps names and types
//! only – never values (sampled documents and keys are read, their content is dropped).

use std::collections::BTreeMap;

use molecp_catalog::catalog::{CatalogColumn, CatalogTable, ServerSchema, Timestamp};
use molecp_core::models::DatabaseEngine;
use molecp_sql::elastic::{self, Cluster, Operation, Request, TableKind};
use molecp_sql::key_rules::KeyGuard;
use molecp_sql::mongo;
use molecp_sql::redis::{self, Command, Reply};
use molecp_sql::structure::{Column, Key, TableStructure};
use molecp_sql::tabular::TabularResult;

use crate::db::DatabaseConnection;

/// The catalog of a module without SQL. `Ok` = save it (may be "no access"); `Err` = keep the previous one.
pub fn collect(server: &str, connection: &DatabaseConnection, now: Timestamp) -> Result<ServerSchema, String> {
    let engine = connection.engine;
    let result = match engine {
        DatabaseEngine::Mongodb => mongo_catalog(connection),
        DatabaseEngine::Elasticsearch => elastic_catalog(connection),
        _ => redis_catalog(connection),
    };
    match result {
        Ok((tables, error)) => Ok(ServerSchema {
            server: server.to_owned(),
            updated: now,
            access: true,
            error,
            tables,
            engine: Some(engine.title().to_owned()),
        }),
        Err(error) if connection.is_access_denied(&error) => Ok(ServerSchema {
            server: server.to_owned(),
            updated: now,
            access: false,
            error: Some(error),
            tables: Vec::new(),
            engine: Some(engine.title().to_owned()),
        }),
        Err(error) => Err(error),
    }
}

fn field_column(field: &mongo::Field, sampled: usize) -> CatalogColumn {
    CatalogColumn {
        name: field.name.clone(),
        kind: field.type_text(),
        comment: (field.present < sampled).then(|| format!("in {} of {sampled} sampled documents", field.present)),
    }
}

/// Indexes, aliases and data streams with their mappings as they are now.
pub fn elastic_cluster(connection: &DatabaseConnection) -> Result<Cluster, String> {
    let ask = |op: Operation| connection.elastic(&Request::new(None, op), 1);
    Cluster::parse(
        &ask(Operation::Resolve)?,
        &ask(Operation::Visible)?,
        &ask(Operation::Mappings)?,
    )
}

fn elastic_catalog(connection: &DatabaseConnection) -> Result<(Vec<CatalogTable>, Option<String>), String> {
    let cluster = elastic_cluster(connection)?;
    // the number of documents needs a right of its own (`monitor`) – the catalog is complete without it
    let counts = connection
        .elastic(&Request::new(None, Operation::Stats), 1)
        .map(|answer| elastic::counts(&answer))
        .unwrap_or_default();
    let tables = cluster
        .tables()
        .iter()
        .map(|t| {
            let rows: Option<Vec<i64>> = t.indexes.iter().map(|i| counts.get(i).copied()).collect();
            CatalogTable {
                schema: elastic::SCHEMA.to_owned(),
                name: t.name.clone(),
                comment: match t.kind {
                    TableKind::Index => None,
                    TableKind::Alias => Some(format!("alias of {}", shortened(&t.indexes))),
                    TableKind::Stream => Some("data stream".to_owned()),
                    TableKind::Series => Some(format!("{} indexes: {}", t.indexes.len(), shortened(&t.indexes))),
                },
                rows: rows.map(|r| r.iter().sum()),
                // an alias is how the application calls its index, not a view of it
                view: None,
                columns: cluster
                    .fields(t)
                    .into_iter()
                    .map(|(name, kind)| CatalogColumn {
                        name,
                        kind,
                        comment: None,
                    })
                    .collect(),
            }
        })
        .collect();
    Ok((tables, None))
}

fn shortened(names: &[String]) -> String {
    match names {
        [first, .., last] if names.len() > 3 => format!("{first} … {last}"),
        _ => names.join(", "),
    }
}

/// "Structure" of an index, alias or data stream: every field of the mapping.
pub fn elastic_structure(connection: &DatabaseConnection, name: &str) -> Result<TableStructure, String> {
    let cluster = elastic_cluster(connection)?;
    let table = cluster
        .tables()
        .into_iter()
        .find(|t| t.name == name)
        .ok_or_else(|| format!("index_not_found_exception: no such index [{name}]"))?;
    let note = |kind: &str| {
        if kind.starts_with("text (") {
            "sorted, grouped and compared as a whole by the sub-field"
        } else if kind.starts_with("alias of ") {
            "another name of that field"
        } else if kind == "nested" {
            "list of objects – searched with a nested query"
        } else {
            ""
        }
    };
    let mut columns = vec![Column::new("_id", "keyword", false, "document id")];
    "PRI".clone_into(&mut columns[0].key);
    columns.extend(
        cluster
            .fields(&table)
            .iter()
            .map(|(name, kind)| Column::new(name, kind, true, note(kind))),
    );
    Ok(TableStructure {
        columns,
        ..TableStructure::default()
    })
}

/// Sort columns of a page as fields that can be sorted (`name` → `name.keyword`), from the types of the stored catalog.
pub fn elastic_order(columns: &[CatalogColumn], order: &[(String, bool)]) -> Vec<(String, bool)> {
    let kind = |name: &str| columns.iter().find(|c| c.name == name).map_or("", |c| c.kind.as_str());
    order
        .iter()
        .map(|(name, descending)| (elastic::sort_field(name, kind(name)), *descending))
        .collect()
}

/// Every database's collections with the fields of a few sampled documents.
fn mongo_catalog(connection: &DatabaseConnection) -> Result<(Vec<CatalogTable>, Option<String>), String> {
    let lines = connection.mongo_documents("db.molecpCatalog()", None, i64::MAX)?;
    let mut errors = Vec::new();
    let mut tables = Vec::new();
    for line in &lines {
        // a database whose collections could not be listed
        if let [(key, _), ..] = line.as_slice()
            && key == "db"
            && !line.iter().any(|(k, _)| k == "collection")
            && let Some(error) = line.iter().find(|(k, _)| k == "error").and_then(|(_, v)| v.as_str())
        {
            let db = line[0].1.as_str().unwrap_or_default();
            errors.push(format!("{db}: {error}"));
        }
    }
    for c in mongo::catalog(&lines) {
        if let Some(error) = &c.error {
            errors.push(format!("{}.{}: {error}", c.database, c.collection));
        }
        let sampled = c.fields.iter().find(|f| f.name == "_id").map_or(0, |f| f.present);
        tables.push(CatalogTable {
            schema: c.database,
            name: c.collection,
            comment: None,
            rows: c.count,
            view: c.view.then_some(true),
            columns: c.fields.iter().map(|f| field_column(f, sampled)).collect(),
        });
    }
    Ok((tables, (!errors.is_empty()).then(|| errors.join("\n"))))
}

/// Keys of every `Redis` database (INFO keyspace) grouped by their prefix (`user:*`): type and approximate count;
/// hashes add the field names of one key as columns.
fn redis_catalog(connection: &DatabaseConnection) -> Result<(Vec<CatalogTable>, Option<String>), String> {
    let databases = redis_databases(connection)?;
    let mut tables = Vec::new();
    let mut notes = Vec::new();
    for db in databases.iter().take(16) {
        let schema = format!("db{db}");
        let (keys, complete) = scan_keys(connection, &schema, "*", redis::BROWSE_MAX_KEYS, None)?;
        if !complete {
            notes.push(format!(
                "{schema}: only the first {} keys were grouped – counts are a sample",
                keys.len()
            ));
        }
        let mut groups: BTreeMap<String, (i64, Vec<u8>)> = BTreeMap::new();
        for key in &keys {
            let display = String::from_utf8_lossy(key).into_owned();
            let entry = groups.entry(redis::key_group(&display)).or_insert((0, key.clone()));
            entry.0 += 1;
        }
        let samples: Vec<Vec<u8>> = groups.values().map(|(_, k)| k.clone()).collect();
        let types = connection.redis_replies(
            Some(&schema),
            &samples.iter().map(|k| Command::new(&[b"TYPE", k])).collect::<Vec<_>>(),
            false,
        )?;
        let hash_samples: Vec<(usize, &Vec<u8>)> = samples
            .iter()
            .enumerate()
            .filter(|(i, _)| types.get(*i).and_then(Reply::as_str) == Some("hash"))
            .collect();
        let fields = connection.redis_replies(
            Some(&schema),
            &hash_samples
                .iter()
                .map(|(_, k)| Command::new(&[b"HSCAN", k, b"0", b"COUNT", b"50"]))
                .collect::<Vec<_>>(),
            false,
        )?;
        for (i, (group, (count, _))) in groups.into_iter().enumerate() {
            let kind = types.get(i).and_then(Reply::as_str).unwrap_or("unknown").to_owned();
            let mut columns: Vec<CatalogColumn> = ["key", "type", "ttl", "size", "value"]
                .iter()
                .map(|c| CatalogColumn {
                    name: (*c).to_owned(),
                    kind: if *c == "value" { kind.clone() } else { "string".into() },
                    comment: None,
                })
                .collect();
            if let Some(position) = hash_samples.iter().position(|(j, _)| *j == i)
                && let Some(Reply::Value(value)) = fields.get(position)
                && let Some(flat) = value.as_array().and_then(|v| v.get(1)).and_then(|v| v.as_array())
            {
                for pair in flat.chunks(2) {
                    if let Some(name) = pair.first().and_then(redis::cell) {
                        columns.push(CatalogColumn {
                            name,
                            kind: "hash field".into(),
                            comment: None,
                        });
                    }
                }
            }
            tables.push(CatalogTable {
                schema: schema.clone(),
                name: group,
                comment: Some(kind),
                rows: Some(count),
                view: None,
                columns,
            });
        }
    }
    Ok((tables, (!notes.is_empty()).then(|| notes.join("\n"))))
}

/// The databases with keys (`INFO keyspace`), else the login's database (or 0).
fn redis_databases(connection: &DatabaseConnection) -> Result<Vec<u32>, String> {
    let info = Command::new(&[b"INFO", b"keyspace"]);
    let replies = connection.redis_replies(None, std::slice::from_ref(&info), false)?;
    let mut databases: Vec<u32> = match replies.first() {
        Some(Reply::Text(text)) => redis::info_table(text)
            .rows
            .iter()
            .filter_map(|r| r.get(1).cloned().flatten())
            .filter_map(|db| crate::db::redis_database(Some(&db)))
            .collect(),
        Some(Reply::Error(e)) => return Err(e.clone()),
        _ => Vec::new(),
    };
    if databases.is_empty() {
        databases.push(crate::db::redis_database(connection.database.as_deref()).unwrap_or(0));
    }
    Ok(databases)
}

/// `SCAN` rounds until `want` distinct keys or the end; `true` = the whole key space was scanned. `guard`: keys an AI
/// assistant may not see are passed over (ADR 0083).
fn scan_keys(
    connection: &DatabaseConnection,
    schema: &str,
    pattern: &str,
    want: usize,
    guard: Option<&KeyGuard>,
) -> Result<(Vec<Vec<u8>>, bool), String> {
    let mut cursor = "0".to_owned();
    let mut keys: Vec<Vec<u8>> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..redis::SCAN_MAX_ROUNDS {
        let replies = connection.redis_replies(Some(schema), &[redis::scan(&cursor, pattern)], true)?;
        let reply = replies.first().ok_or("no reply to SCAN")?;
        if let Reply::Error(e) = reply {
            return Err(e.clone());
        }
        let (next, shown) = redis::scan_reply(reply).ok_or("unexpected SCAN reply")?;
        for key in shown {
            let bytes = redis::key_bytes(&key);
            if guard.is_none_or(|g| g.key_open(&bytes)) && seen.insert(bytes.clone()) {
                keys.push(bytes);
            }
        }
        if next == "0" {
            return Ok((keys, true));
        }
        if keys.len() >= want {
            return Ok((keys, false));
        }
        cursor = next;
    }
    Ok((keys, false))
}

/// One page of the key browser: keys matching the pattern (the filter, if any, replaces the group's pattern),
/// sorted by key, with type, TTL, size, memory and a preview of the value. `true` = there may be more. `guard`: for an AI
/// assistant – without excluded keys, and without the preview of a value with excluded fields.
pub fn redis_page(
    connection: &DatabaseConnection,
    schema: &str,
    pattern: &str,
    descending: bool,
    offset: usize,
    limit: usize,
    guard: Option<&KeyGuard>,
) -> Result<(TabularResult, bool), String> {
    let want = offset.saturating_add(limit).saturating_add(1);
    let (mut keys, complete) = scan_keys(connection, schema, pattern, want.min(redis::BROWSE_MAX_KEYS), guard)?;
    keys.sort();
    if descending {
        keys.reverse();
    }
    let more = !complete || keys.len() > offset + limit;
    let page: Vec<Vec<u8>> = keys.into_iter().skip(offset).take(limit).collect();
    let described = connection.redis_replies(Some(schema), &redis::describe_commands(&page), false)?;
    let kinds: Vec<String> = page
        .iter()
        .enumerate()
        .map(|(i, _)| described.get(i * 3).and_then(Reply::as_str).unwrap_or("").to_owned())
        .collect();
    let mut second: Vec<Command> = Vec::new();
    let mut slots: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    for (key, kind) in page.iter().zip(&kinds) {
        let size = redis::size_command(key, kind).map(|c| {
            second.push(c);
            second.len() - 1
        });
        let shown = guard.is_none_or(|g| !g.has_hidden_fields(key));
        let preview = redis::preview_command(key, kind).filter(|_| shown).map(|c| {
            second.push(c);
            second.len() - 1
        });
        slots.push((size, preview));
    }
    let values = connection.redis_replies(Some(schema), &second, false)?;
    let rows = page
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let (size, preview) = slots[i];
            vec![
                Some(String::from_utf8_lossy(key).into_owned()),
                Some(kinds[i].clone()).filter(|k| !k.is_empty() && k != "none"),
                described.get(i * 3 + 1).and_then(redis::ttl_text),
                size.and_then(|s| values.get(s))
                    .and_then(Reply::as_i64)
                    .map(|n| n.to_string()),
                described.get(i * 3 + 2).and_then(Reply::as_i64).map(|n| n.to_string()),
                preview
                    .and_then(|p| values.get(p))
                    .and_then(|r| redis::preview_text(&kinds[i], r)),
            ]
        })
        .collect();
    let columns = redis::BROWSE_COLUMNS.iter().map(|c| (*c).to_owned()).collect();
    Ok((TabularResult::new(columns, rows), more))
}

/// Keys matching the pattern: `DBSIZE` for every key, else counted with `SCAN` (a "≥" count when the rounds ran
/// out).
pub fn redis_count(connection: &DatabaseConnection, schema: &str, pattern: &str) -> Result<String, String> {
    if pattern == "*" {
        let replies = connection.redis_replies(Some(schema), &[Command::new(&[b"DBSIZE"])], false)?;
        return replies
            .first()
            .and_then(Reply::as_i64)
            .map(|n| n.to_string())
            .ok_or_else(|| "DBSIZE failed".into());
    }
    let max = redis::SCAN_MAX_ROUNDS * redis::SCAN_COUNT;
    let (keys, complete) = scan_keys(connection, schema, pattern, max, None)?;
    Ok(if complete {
        keys.len().to_string()
    } else {
        format!("≥ {}", keys.len())
    })
}

/// "Structure" of a collection: the fields of sampled documents (types, how often present) and the indexes.
pub fn mongo_structure(
    connection: &DatabaseConnection,
    database: &str,
    collection: &str,
) -> Result<TableStructure, String> {
    let name = mongo::Request::new(
        Some(collection),
        mongo::Operation::Sample {
            size: mongo::STRUCTURE_SAMPLE,
        },
    );
    let docs = connection.mongo_documents(&name.shell(), Some(database), mongo::STRUCTURE_SAMPLE)?;
    let sampled = docs.len();
    let columns = mongo::fields(&docs)
        .iter()
        .map(|f| {
            let mut column = Column::new(
                &f.name,
                &f.type_text(),
                f.present < sampled || f.types.iter().any(|t| t == "null"),
                &if f.present < sampled {
                    format!("in {} of {sampled} sampled documents", f.present)
                } else {
                    String::new()
                },
            );
            if f.name == "_id" {
                "PRI".clone_into(&mut column.key);
            }
            column
        })
        .collect();
    let indexes = mongo::Request::new(Some(collection), mongo::Operation::Indexes);
    let keys = connection
        .mongo_documents(&indexes.shell(), Some(database), 1000)?
        .iter()
        .filter_map(|doc| mongo::index(doc))
        .map(|(name, kind, fields, index_type)| Key {
            name,
            kind,
            columns: fields,
            index_type,
        })
        .collect();
    Ok(TableStructure {
        columns,
        keys,
        ..TableStructure::default()
    })
}

/// "Structure" of a key group: the browser's columns.
pub fn redis_structure() -> TableStructure {
    let note = |c: &str| match c {
        "key" => "the key (shown as text)",
        "ttl" => "time to live – empty: no expiry",
        "size" => "length of a string, elements of a hash / list / set / sorted set / stream",
        "memory" => "bytes (MEMORY USAGE)",
        "value" => "a string's first 4 KB, the first 50 elements of a collection (JSON)",
        _ => "",
    };
    TableStructure {
        columns: redis::BROWSE_COLUMNS
            .iter()
            .map(|c| Column::new(c, "string", *c != "key", note(c)))
            .collect(),
        ..TableStructure::default()
    }
}
