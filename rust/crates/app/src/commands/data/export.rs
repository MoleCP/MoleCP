//! Export sheet: options (remembered), preview, clipboard and Save…. The engine renders the text (`molecp_sql::export`)
//! and writes the file the user chose in the save panel – the only way row data reaches the disk. "All rows" runs the
//! statement again through the read-only path (`DataContext::fetch_all`).

use std::sync::Arc;

use molecp_data::browser::export_to_file;
use molecp_data::store;
use molecp_sql::export::{self, ExportFormat, ExportOptions};
use molecp_sql::kind::ColumnKind;
use molecp_sql::tabular::TabularResult;
use tauri::{State, WebviewWindow};
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use tauri_plugin_dialog::DialogExt as _;

use super::cache::KeptResult;
use super::dto::{ExportOutcomeDto, ExportRequestDto, ExportRows};
use super::{CmdResult, CommandError, Data, blocking, locked, validate};

/// Rows of the preview.
const PREVIEW_ROWS: usize = 12;
const DELIMITERS: [&str; 4] = [",", ";", "\t", "|"];
const NULL_TEXTS: [&str; 3] = ["", "NULL", "\\N"];

fn check_options(options: &ExportOptions) -> CmdResult<()> {
    if !DELIMITERS.contains(&options.delimiter.as_str()) {
        return Err(CommandError::input(format!(
            "Unsupported delimiter {:?}",
            options.delimiter
        )));
    }
    if !NULL_TEXTS.contains(&options.null_text.as_str()) {
        return Err(CommandError::input(format!(
            "Unsupported NULL text {:?}",
            options.null_text
        )));
    }
    if !(1..=100_000).contains(&options.rows_per_insert) {
        return Err(CommandError::input("Rows per INSERT must be 1…100000"));
    }
    validate::text("Table name", &options.table_name, 256, false)
}

/// Columns and selected rows must exist in the kept result.
fn check_request(request: &ExportRequestDto, result: &TabularResult) -> CmdResult<()> {
    validate::text("Name", &request.name, validate::MAX_NAME, false)?;
    check_options(&request.options)?;
    if request.columns.is_empty() {
        return Err(CommandError::input("No columns to export"));
    }
    if let Some(bad) = request.columns.iter().find(|&&c| c >= result.columns.len()) {
        return Err(CommandError::input(format!("Unknown column index {bad}")));
    }
    if request.rows == ExportRows::Selected
        && let Some(bad) = request.row_indexes.iter().find(|&&r| r >= result.rows.len())
    {
        return Err(CommandError::input(format!("Unknown row index {bad}")));
    }
    if let Some(order) = &request.row_order
        && export::reordered(result, order).is_none()
    {
        return Err(CommandError::input(
            "The row order does not match the result – run it again",
        ));
    }
    if let Some(sort) = request.sort
        && sort.column >= result.columns.len()
    {
        return Err(CommandError::input(format!("Unknown sort column {}", sort.column)));
    }
    Ok(())
}

/// The shown rows in display order (a local sort applied – `row_order`), or the selected ones of them in the order
/// given (their indexes count in display order, as the grid sends them).
fn shown_rows(request: &ExportRequestDto, result: &TabularResult) -> TabularResult {
    let shown = request
        .row_order
        .as_deref()
        .and_then(|order| export::reordered(result, order))
        .unwrap_or_else(|| result.clone());
    match request.rows {
        ExportRows::Selected => TabularResult::new(
            shown.columns.clone(),
            request
                .row_indexes
                .iter()
                .filter_map(|&r| shown.rows.get(r).cloned())
                .collect(),
        ),
        ExportRows::Shown | ExportRows::All => shown,
    }
}

/// Kinds per column of `result` – the kept ones when the columns are the same (the "all rows" run).
fn kinds_for(kept: &KeptResult, result: &TabularResult) -> Vec<ColumnKind> {
    if result.columns == kept.result.columns {
        kept.kinds.clone()
    } else {
        ColumnKind::kinds(&result.columns, &result.rows, &std::collections::HashMap::new())
    }
}

fn kept(data: &Data, id: &str) -> CmdResult<Arc<KeptResult>> {
    locked(&data.0.results)
        .get(id)
        .ok_or_else(|| CommandError::input("The result is gone – run it again"))
}

/// Default file name of the save panel (`DataExportView`: `/` → `_`, `.tsv` for tab-separated CSV).
fn file_name(name: &str, options: &ExportOptions) -> String {
    let base: String = name
        .chars()
        .map(|c| if c == '/' || c == ':' || c.is_control() { '_' } else { c })
        .take(120)
        .collect();
    let base = if base.trim().is_empty() {
        "export".to_owned()
    } else {
        base
    };
    let extension = if options.format == ExportFormat::Csv && options.delimiter == "\t" {
        "tsv"
    } else {
        options.format.file_extension()
    };
    format!("{base}.{extension}")
}

#[tauri::command]
pub fn data_export_options(data: State<'_, Data>) -> ExportOptions {
    store::export_options(&data.0.tunnel_info().settings().ui)
}

#[tauri::command]
pub fn data_set_export_options(data: State<'_, Data>, options: ExportOptions) -> CmdResult<()> {
    check_options(&options)?;
    let info = data.0.tunnel_info();
    if store::export_options(&info.settings().ui) != options {
        info.update_settings(&mut |s| store::set_export_options(&mut s.ui, &options));
    }
    Ok(())
}

#[tauri::command]
pub async fn data_export_preview(data: State<'_, Data>, request: ExportRequestDto) -> CmdResult<String> {
    let kept = kept(&data, &request.result_id)?;
    check_request(&request, &kept.result)?;
    blocking(move || {
        let mut rows = shown_rows(&request, &kept.result);
        rows.rows.truncate(PREVIEW_ROWS);
        export::render(&rows, &request.columns, &kept.kinds, &request.options, kept.engine)
    })
    .await
}

/// Rows of the export (blocking for "all": the statement runs again).
fn export_rows(
    data: &super::DataState,
    kept: &KeptResult,
    request: &ExportRequestDto,
) -> Result<(TabularResult, bool), String> {
    if request.rows == ExportRows::All {
        let (mut rows, capped) = data
            .data
            .fetch_all(&kept.server, &kept.source)
            .map_err(|e| e.to_string())?;
        // the same columns as the shown result – then its local sort applies to all rows too
        if let Some(sort) = request.sort
            && rows.columns == kept.result.columns
        {
            export::sort_rows(&mut rows, sort.column, sort.descending);
        }
        Ok((rows, capped))
    } else {
        Ok((shown_rows(request, &kept.result), false))
    }
}

#[tauri::command]
pub async fn data_export(
    data: State<'_, Data>,
    window: WebviewWindow,
    request: ExportRequestDto,
    target: String,
) -> CmdResult<ExportOutcomeDto> {
    let kept = kept(&data, &request.result_id)?;
    check_request(&request, &kept.result)?;
    let state = Arc::clone(&data.0);
    match target.as_str() {
        "clipboard" => {
            let worker = Arc::clone(&state);
            let rendered = blocking(move || {
                export_rows(&worker, &kept, &request).map(|(rows, capped)| {
                    let kinds = kinds_for(&kept, &rows);
                    (
                        export::render(&rows, &request.columns, &kinds, &request.options, kept.engine),
                        rows.rows.len(),
                        capped,
                    )
                })
            })
            .await?;
            Ok(match rendered {
                Ok((text, count, capped)) => match state.app.clipboard().write_text(text) {
                    Ok(()) => ExportOutcomeDto::done(count, capped, None),
                    Err(e) => ExportOutcomeDto::failed(format!("Could not copy to the clipboard: {e}")),
                },
                Err(error) => ExportOutcomeDto::failed(error),
            })
        }
        "file" => {
            let suggested = file_name(&request.name, &request.options);
            let app = state.app.clone();
            blocking(move || {
                // the panel first, then the rows – a cancelled panel runs nothing
                let chosen = app
                    .dialog()
                    .file()
                    .set_parent(&window)
                    .set_file_name(&suggested)
                    .blocking_save_file();
                let Some(chosen) = chosen else {
                    return ExportOutcomeDto::cancelled();
                };
                let path = match chosen.into_path() {
                    Ok(path) => path,
                    Err(e) => return ExportOutcomeDto::failed(format!("Unsupported location: {e}")),
                };
                let (rows, capped) = match export_rows(&state, &kept, &request) {
                    Ok(rows) => rows,
                    Err(error) => return ExportOutcomeDto::failed(error),
                };
                let kinds = kinds_for(&kept, &rows);
                match export_to_file(&path, &rows, &request.columns, &kinds, &request.options, kept.engine) {
                    Ok(()) => {
                        ExportOutcomeDto::done(rows.rows.len(), capped, Some(molecp_platform::paths::tilde(&path)))
                    }
                    Err(e) => ExportOutcomeDto::failed(format!("Could not save {}: {e}", path.display())),
                }
            })
            .await
        }
        other => Err(CommandError::input(format!("Unknown export target: {other}"))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use molecp_core::models::DatabaseEngine;
    use molecp_data::browser::ExportSource;

    fn request(rows: ExportRows, row_indexes: Vec<usize>, columns: Vec<usize>) -> ExportRequestDto {
        ExportRequestDto {
            result_id: "r1".into(),
            name: "orders".into(),
            rows,
            row_indexes,
            row_order: None,
            sort: None,
            columns,
            options: ExportOptions::default(),
        }
    }

    #[test]
    fn export_requests() {
        let result = TabularResult::new(
            vec!["id".into(), "name".into()],
            vec![vec![Some("1".into()), Some("a".into())], vec![Some("2".into()), None]],
        );
        assert!(check_request(&request(ExportRows::Shown, vec![], vec![0, 1]), &result).is_ok());
        assert!(check_request(&request(ExportRows::Shown, vec![], vec![2]), &result).is_err());
        assert!(check_request(&request(ExportRows::Shown, vec![], vec![]), &result).is_err());
        assert!(check_request(&request(ExportRows::Selected, vec![5], vec![0]), &result).is_err());
        // selected indexes only matter for "selected"
        assert!(check_request(&request(ExportRows::All, vec![5], vec![0]), &result).is_ok());
        let selected = shown_rows(&request(ExportRows::Selected, vec![1], vec![0]), &result);
        assert_eq!(selected.rows, vec![vec![Some("2".into()), None]]);
        // locally sorted (header click): shown rows in display order, selected indexes count in that order
        let mut sorted = request(ExportRows::Shown, vec![], vec![0]);
        sorted.row_order = Some(vec![1, 0]);
        assert!(check_request(&sorted, &result).is_ok());
        assert_eq!(shown_rows(&sorted, &result).rows[0][0].as_deref(), Some("2"));
        sorted.rows = ExportRows::Selected;
        sorted.row_indexes = vec![1];
        assert_eq!(
            shown_rows(&sorted, &result).rows,
            vec![vec![Some("1".into()), Some("a".into())]]
        );
        sorted.row_order = Some(vec![1, 1]);
        assert!(check_request(&sorted, &result).is_err(), "not a permutation");
        sorted.row_order = None;
        sorted.sort = Some(super::super::dto::ExportSort {
            column: 2,
            descending: false,
        });
        assert!(check_request(&sorted, &result).is_err(), "unknown sort column");
        let mut bad = request(ExportRows::Shown, vec![], vec![0]);
        bad.options.delimiter = "x".into();
        assert!(check_request(&bad, &result).is_err());

        let kept = KeptResult {
            server: "s".into(),
            engine: DatabaseEngine::Mysql,
            result: result.clone(),
            kinds: vec![ColumnKind::Integer, ColumnKind::Text],
            source: ExportSource::Query {
                sql: "SELECT 1".into(),
                database: None,
            },
        };
        assert_eq!(kinds_for(&kept, &result), vec![ColumnKind::Integer, ColumnKind::Text]);
        let other = TabularResult::new(vec!["x".into()], vec![vec![Some("1".into())]]);
        assert_eq!(kinds_for(&kept, &other), vec![ColumnKind::Integer]);
    }

    #[test]
    fn file_names() {
        let mut options = ExportOptions::default();
        assert_eq!(file_name("orders", &options), "orders.csv");
        assert_eq!(file_name("a/b:c", &options), "a_b_c.csv");
        assert_eq!(file_name("  ", &options), "export.csv");
        options.delimiter = "\t".into();
        assert_eq!(file_name("t", &options), "t.tsv");
        options.format = ExportFormat::Markdown;
        assert_eq!(file_name("t", &options), "t.md");
    }
}
