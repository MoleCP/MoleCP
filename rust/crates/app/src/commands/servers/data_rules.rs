//! Data rules for AI assistants in the Data Catalog (ADR 0083): which rule applies where, adding and removing rules
//! (for the team = in the connection, or only on this computer), and what waits for the user's review.

use std::collections::BTreeMap;

use molecp_catalog::catalog::CatalogTable;
use molecp_core::connections::ModuleKind;
use molecp_core::data_rule::{DataRule, DataRules, KeyRule};
use molecp_core::models::{DatabaseEngine, DatabaseSource};
use molecp_core::versions::Reason;
use molecp_data::data_rules::{Pending, Rules};
use molecp_sql::data_rules::GrantTable;
use molecp_sql::structure_state::{Item, Names, looks_personal, similar};
use serde::Serialize;
use tauri::AppHandle;

use super::{CmdResult, blocking};
use crate::core::AppCore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataRuleView {
    pub text: String,
    /// In the connection (part of exports); `false` = only on this computer.
    pub team: bool,
    /// Tables / columns of the stored catalog it excludes.
    pub matches: usize,
    pub column: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingItem {
    /// `schema.table.column`
    pub name: String,
    pub kind: String,
    /// The name resembles what disappeared – the UI preselects "Excluded".
    pub similar: bool,
}

/// Something that disappeared or never was there, and what is closed until the user decided.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingView {
    pub database: Option<String>,
    pub lost: Vec<String>,
    pub waiting: Vec<WaitingItem>,
    /// Rules that name nothing in this database: all of it waits.
    pub unmatched: Vec<String>,
    /// Unix seconds.
    pub last_seen: i64,
    pub revision: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataRulesView {
    pub source: String,
    pub title: String,
    pub engine: &'static str,
    pub review_new: bool,
    pub rules: Vec<DataRuleView>,
    /// Catalog name (`schema.table`, `schema.table.column` – PostgreSQL with the database first) → index in `rules`.
    pub excluded: BTreeMap<String, usize>,
    pub pending: Vec<PendingView>,
    /// Columns that look like personal data and are open (`schema.table.column`, type).
    pub suggestions: Vec<WaitingItem>,
    /// The rules or the stored state cannot be read – assistants get nothing from this database.
    pub problem: Option<String>,
}

fn source(core: &AppCore, id: &str) -> CmdResult<DatabaseSource> {
    molecp_data::db::find_source(core.access.as_ref(), id)
        .map(|(_, s)| s)
        .ok_or_else(|| format!("Unknown database: {id}"))
}

/// Catalog schema → schema the rules know (PostgreSQL catalogs put the database first).
fn rule_schema(engine: DatabaseEngine, schema: &str) -> &str {
    match schema.split_once('.') {
        Some((_, s)) if engine == DatabaseEngine::Postgresql => s,
        _ => schema,
    }
}

/// A waiting or lost item in the form a rule for it has.
fn rule_name(engine: DatabaseEngine, item: &Item) -> String {
    match (engine, &item.column) {
        (DatabaseEngine::Elasticsearch, Some(field)) => format!("{}->{field}", item.table),
        (DatabaseEngine::Elasticsearch, None) => item.table.clone(),
        _ => item.text(),
    }
}

fn pending_view(engine: DatabaseEngine, p: Pending) -> PendingView {
    PendingView {
        database: p.database,
        waiting: p
            .new
            .iter()
            .map(|n| WaitingItem {
                name: rule_name(engine, n),
                kind: n.kind.clone(),
                similar: p.lost.iter().any(|l| similar(l, n)),
            })
            .collect(),
        lost: p.lost.iter().map(|l| rule_name(engine, l)).collect(),
        unmatched: p.unmatched,
        last_seen: p.confirmed_at,
        revision: p.revision,
    }
}

/// The rules of a `Redis` module: the catalog's key groups and the fields of its hashes.
fn key_view(out: &mut DataRulesView, source: &DatabaseSource, own: &[String], groups: Vec<CatalogTable>) {
    let mut parsed: Vec<KeyRule> = Vec::new();
    for (text, team) in source
        .rules
        .exclude
        .iter()
        .map(|r| (r, true))
        .chain(own.iter().map(|r| (r, false)))
    {
        match KeyRule::parse(text) {
            Ok(rule) => {
                out.rules.push(DataRuleView {
                    text: text.clone(),
                    team,
                    matches: 0,
                    column: rule.field().is_some(),
                });
                parsed.push(rule);
            }
            Err(e) => out.problem = Some(e),
        }
    }
    for g in groups {
        let name = g.qualified_name();
        if let Some(i) = parsed
            .iter()
            .position(|r| r.field().is_none() && r.covers_group(&g.name))
        {
            out.excluded.insert(name, i);
            out.rules[i].matches += 1;
            continue;
        }
        for c in g.columns.iter().filter(|c| c.kind == "hash field") {
            let field = c.name.to_lowercase();
            let rule = parsed
                .iter()
                .position(|r| r.field() == Some(field.as_str()) && r.covers_group(&g.name));
            if let Some(i) = rule {
                out.excluded.insert(format!("{name}.{}", c.name), i);
                out.rules[i].matches += 1;
            } else if looks_personal(&c.name) {
                out.suggestions.push(WaitingItem {
                    name: format!("{}->{}", g.name, c.name),
                    kind: c.kind.clone(),
                    similar: false,
                });
            }
        }
    }
}

fn view(core: &AppCore, source: &DatabaseSource) -> DataRulesView {
    let settings = core.settings();
    let key = source.rules_key();
    let own = settings.data_rules.get(&key).cloned().unwrap_or_default();
    let mut out = DataRulesView {
        source: source.id.clone(),
        title: source.title(),
        engine: source.engine.as_str(),
        review_new: source.rules.review_new,
        ..DataRulesView::default()
    };
    let catalog = core.updater.store.load(&source.id);
    if source.engine == DatabaseEngine::Redis {
        key_view(&mut out, source, &own, catalog.map(|c| c.tables).unwrap_or_default());
        return out;
    }
    let mut names = Names::default();
    for t in catalog.iter().flat_map(|c| &c.tables) {
        let columns: Vec<(String, String)> = t.columns.iter().map(|c| (c.name.clone(), c.kind.clone())).collect();
        names.insert_table(rule_schema(source.engine, &t.schema), &t.name, &columns);
    }
    let mut parsed = Vec::new();
    for (text, team) in source
        .rules
        .exclude
        .iter()
        .map(|r| (r, true))
        .chain(own.iter().map(|r| (r, false)))
    {
        match DataRule::parse_for(text, source.engine) {
            Ok(rule) => {
                out.rules.push(DataRuleView {
                    text: text.clone(),
                    team,
                    matches: names.matches(&rule),
                    column: rule.is_column(),
                });
                parsed.push(rule);
            }
            Err(e) => out.problem = Some(e),
        }
    }
    for t in catalog.iter().flat_map(|c| &c.tables) {
        let schema = rule_schema(source.engine, &t.schema);
        let table = t.qualified_name();
        if let Some(i) = parsed.iter().position(|r| r.matches_table(schema, &t.name)) {
            out.excluded.insert(table, i);
            continue;
        }
        for c in &t.columns {
            if let Some(i) = parsed.iter().position(|r| r.matches_column(schema, &t.name, &c.name)) {
                out.excluded.insert(format!("{table}.{}", c.name), i);
            } else if !t.is_view() && looks_personal(&c.name) {
                out.suggestions.push(WaitingItem {
                    name: if source.engine == DatabaseEngine::Elasticsearch {
                        format!("{}->{}", t.name, c.name)
                    } else {
                        format!("{schema}.{}.{}", t.name, c.name)
                    },
                    kind: c.kind.clone(),
                    similar: false,
                });
            }
        }
    }
    match Rules::of(&settings, source) {
        Ok(Some(rules)) => {
            for p in core.updater.rules.pending(&key, &rules) {
                match p {
                    Ok(p) => out.pending.push(pending_view(source.engine, p)),
                    Err(e) => out.problem = Some(e),
                }
            }
        }
        Ok(None) => {}
        Err(e) => out.problem = Some(e),
    }
    out
}

/// Databases with something to look at (sidebar badge, Sources → To Review): number of items per source title.
pub fn waiting(core: &AppCore, settings: &molecp_engine::settings::Settings, source: &DatabaseSource) -> usize {
    match Rules::of(settings, source) {
        Ok(Some(rules)) => core.updater.rules.pending(&source.rules_key(), &rules).len(),
        Ok(None) => 0,
        Err(_) => 1,
    }
}

#[tauri::command]
pub async fn data_rules(app: AppHandle, source_id: String) -> CmdResult<DataRulesView> {
    blocking(app, move |core, _| Ok(view(core, &source(core, &source_id)?))).await
}

/// Every database with something waiting.
#[tauri::command]
pub async fn data_rules_waiting(app: AppHandle) -> CmdResult<Vec<DataRulesView>> {
    blocking(app, |core, _| {
        let settings = core.settings();
        Ok(molecp_data::db::all_sources(core.access.as_ref())
            .into_iter()
            .filter(|(_, s)| waiting(core, &settings, s) > 0)
            .map(|(_, s)| view(core, &s))
            .collect())
    })
    .await
}

fn changed(list: &[String], add: &[String], remove: &[String]) -> Vec<String> {
    let mut out: Vec<String> = list.iter().filter(|r| !remove.contains(r)).cloned().collect();
    for rule in add {
        if !out.contains(rule) {
            out.push(rule.clone());
        }
    }
    out
}

/// Adds / removes rules. `team`: in the connection (connections.yaml, the state before is kept as a version), else
/// only on this computer.
#[tauri::command]
pub async fn data_rules_change(
    app: AppHandle,
    source_id: String,
    team: bool,
    add: Vec<String>,
    remove: Vec<String>,
) -> CmdResult<DataRulesView> {
    blocking(app, move |core, _| {
        let found = source(core, &source_id)?;
        for rule in &add {
            DataRules::check(rule, found.engine)?;
        }
        if team {
            let mut file = core.catalog().file.clone();
            let rules = file
                .connections
                .iter_mut()
                .find(|c| c.names.contains(&found.server))
                .and_then(|c| {
                    c.modules.iter_mut().find_map(|m| match &mut m.kind {
                        ModuleKind::Database(d) if d.name == found.label => Some(&mut d.rules),
                        _ => None,
                    })
                })
                .ok_or("The connection of this database was not found")?;
            rules.exclude = changed(&rules.exclude, &add, &remove);
            core.access.save_file(&file, &BTreeMap::new(), Reason::Edited)?;
        } else {
            let key = found.rules_key();
            core.update_settings(|s| {
                let next = changed(s.data_rules.get(&key).map_or(&[][..], Vec::as_slice), &add, &remove);
                if next.is_empty() {
                    s.data_rules.remove(&key);
                } else {
                    s.data_rules.insert(key.clone(), next);
                }
            });
        }
        Ok(view(core, &source(core, &source_id)?))
    })
    .await
}

/// The user looked at what waits; everything they saw is known now (excluded or allowed by the rules).
#[tauri::command]
pub async fn data_rules_confirm(
    app: AppHandle,
    source_id: String,
    database: Option<String>,
    revision: String,
) -> CmdResult<DataRulesView> {
    blocking(app, move |core, _| {
        let found = source(core, &source_id)?;
        core.updater
            .rules
            .confirm(&found.rules_key(), database.as_deref(), &revision)?;
        Ok(view(core, &found))
    })
    .await
}

/// Forgets an unreadable state file.
#[tauri::command]
pub async fn data_rules_discard(app: AppHandle, source_id: String) -> CmdResult<DataRulesView> {
    blocking(app, move |core, _| {
        let found = source(core, &source_id)?;
        core.updater.rules.discard(&found.rules_key());
        Ok(view(core, &found))
    })
    .await
}

/// GRANT statements for a database user limited to what the rules leave open – text to copy, never run.
#[tauri::command]
pub async fn data_rules_grants(app: AppHandle, source_id: String) -> CmdResult<String> {
    blocking(app, move |core, _| {
        let found = source(core, &source_id)?;
        let rules = Rules::of(&core.settings(), &found)?.unwrap_or_default();
        let catalog = core
            .updater
            .store
            .load(&found.id)
            .filter(|c| c.access && !c.tables.is_empty())
            .ok_or("The Data Catalog has no tables of this database yet – connect it once.")?;
        if found.engine == DatabaseEngine::Sqlite {
            return Err("SQLite has no database users.".into());
        }
        if found.engine == DatabaseEngine::Redis {
            let mut groups: Vec<String> = catalog.tables.iter().map(|t| t.name.clone()).collect();
            groups.sort();
            groups.dedup();
            return Ok(molecp_sql::key_rules::acl(&groups, &rules.keys));
        }
        let documents = match found.engine {
            DatabaseEngine::Mongodb => Some(molecp_sql::doc_rules::role as fn(&[GrantTable], &[DataRule]) -> String),
            DatabaseEngine::Elasticsearch => Some(molecp_sql::elastic_rules::role as _),
            _ => None,
        };
        let postgres = found.engine == DatabaseEngine::Postgresql;
        // PostgreSQL grants run inside one database
        let mut databases: BTreeMap<String, Vec<GrantTable>> = BTreeMap::new();
        for t in &catalog.tables {
            let database = if postgres {
                t.schema.split_once('.').map_or("", |(d, _)| d)
            } else {
                ""
            };
            databases.entry(database.to_owned()).or_default().push(GrantTable {
                schema: rule_schema(found.engine, &t.schema).to_owned(),
                table: t.name.clone(),
                view: t.is_view(),
                columns: t.columns.iter().map(|c| c.name.clone()).collect(),
            });
        }
        if let Some(role) = documents {
            let tables = databases.into_values().flatten().collect::<Vec<_>>();
            return Ok(role(&tables, &rules.rules));
        }
        Ok(databases
            .iter()
            .map(|(database, tables)| {
                let head = if database.is_empty() {
                    String::new()
                } else {
                    format!("-- Database {database}\n")
                };
                head + &molecp_sql::data_rules::grants(found.engine, tables, &rules.rules)
            })
            .collect::<Vec<_>>()
            .join("\n"))
    })
    .await
}
