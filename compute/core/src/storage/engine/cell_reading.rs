//! What a workbook shows, and then only what changed in it.
//!
//! A caller that keeps a workbook open and describes each edit needs every cell once, and after
//! that the cells whose value, formula or text is different. Every read visits every cell: nothing
//! is inferred from what an edit was supposed to touch. Only the cells that differ are formatted
//! and returned.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use cell_types::{SheetId, SheetPos};
use compute_formats::CultureInfo;
use rustc_hash::FxHashMap;
use serde::Serialize;
use value_types::{CellValue, ComputeError};

use super::ComputeEngine;
use super::services::queries::{authored_formula, merge_origins, visible_formula, visible_value};
use crate::storage::properties::NumberFormats;

/// The last read, kept with the engine so the next one can tell what changed.
#[derive(Default)]
pub(crate) struct CellReadings {
    sheets: FxHashMap<SheetId, Vec<Read>>,
    locale: Option<CultureInfo>,
}

struct Read {
    at: (u32, u32),
    value: CellValue,
    formula: Option<Box<str>>,
    format: Arc<str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SheetReading {
    id: String,
    name: String,
    /// First row, first column, last row and last column with content.
    bounds: Option<(u32, u32, u32, u32)>,
    /// The sheet was not in the last read, so `cells` is all of it.
    full: bool,
    /// Row, column, value, text, formula. In row order.
    cells: Vec<(u32, u32, CellValue, String, Option<String>)>,
    /// Cells of the last read that are empty now.
    removed: Vec<(u32, u32)>,
}

/// Every sheet in order, as JSON, with the cells that differ from the last read.
pub(in crate::storage::engine) fn read_changed_cells(
    engine: &mut ComputeEngine,
    all: bool,
) -> Result<String, ComputeError> {
    let mut last = std::mem::take(&mut engine.cell_readings);
    if all || last.locale.as_ref() != Some(&engine.settings.locale) {
        last.sheets.clear();
    }
    let mut next = CellReadings {
        locale: Some(engine.settings.locale.clone()),
        ..Default::default()
    };
    let mut sheets = Vec::new();
    for sheet_id in engine.stores.storage.sheet_order() {
        let (reading, kept) = read_sheet(engine, &sheet_id, last.sheets.remove(&sheet_id));
        sheets.push(reading);
        next.sheets.insert(sheet_id, kept);
    }
    engine.cell_readings = next;
    serde_json::to_string(&sheets).map_err(|error| ComputeError::Eval {
        message: error.to_string(),
    })
}

/// Exactly equal. A formula's `=` ignores case and the sign of zero; a reader sees both.
fn same_value(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Number(a), CellValue::Number(b)) => a.get().to_bits() == b.get().to_bits(),
        (CellValue::Text(a), CellValue::Text(b)) => a == b,
        _ => a == b,
    }
}

fn read_sheet(
    engine: &ComputeEngine,
    sheet_id: &SheetId,
    last: Option<Vec<Read>>,
) -> (SheetReading, Vec<Read>) {
    let full = last.is_none();
    let bounds = engine
        .get_data_bounds(sheet_id)
        .map(|b| (b.min_row, b.min_col, b.max_row, b.max_col));
    let mut reading = SheetReading {
        id: sheet_id.to_uuid_string(),
        name: engine.get_sheet_name(sheet_id).unwrap_or_default(),
        bounds,
        full,
        cells: Vec::new(),
        removed: Vec::new(),
    };
    let mut last = last.unwrap_or_default().into_iter().peekable();
    let mut kept = Vec::with_capacity(last.len());
    let store = engine.cell_store.get_sheet(sheet_id);
    if let (Some(store), Some((first_row, first_col, last_row, last_col))) = (store, bounds) {
        let merges = merge_origins(engine, sheet_id, store);
        let mut formats = NumberFormats::new(
            &engine.stores.storage,
            sheet_id,
            engine.stores.grid_indexes.get(sheet_id),
            store,
        );
        let structured = has_structured_formats(engine, sheet_id);
        let mut codes: HashMap<String, Arc<str>> = HashMap::new();
        let has_data_tables = engine
            .cell_store
            .all_data_table_regions()
            .iter()
            .any(|region| region.sheet == reading.id);
        let columns: Vec<_> = (first_col..=last_col)
            .map(|col| store.col_id_at(col))
            .collect();
        for row in first_row..=last_row {
            let row_id = store.row_id_at(row);
            for col in first_col..=last_col {
                let at = SheetPos::new(row, col);
                let authored = row_id
                    .zip(columns[(col - first_col) as usize])
                    .and_then(|(row, col)| store.authored_cell_id(row, col));
                let origin = merges.get(&(row, col));
                // Most of a sheet's rectangle is empty. A position without a cell of its own can
                // still show a range-backed or spilled value, a merge or a data table.
                if authored.is_none()
                    && origin.is_none()
                    && !has_data_tables
                    && engine
                        .cell_store
                        .get_cell_value_at(sheet_id, at)
                        .is_none_or(CellValue::is_null)
                {
                    continue;
                }
                let own = authored.or_else(|| store.cell_id_at(at));
                let id = match origin {
                    Some(&(r, c)) => store.cell_id_at(SheetPos::new(r, c)).or(own),
                    None => own,
                };
                let (value, formula) = match &id {
                    Some(id) => (
                        visible_value(engine, sheet_id, id, at),
                        if has_data_tables {
                            visible_formula(engine, sheet_id, id, at)
                        } else {
                            authored_formula(engine, id)
                        },
                    ),
                    None => match engine.cell_store.get_cell_value_at(sheet_id, at) {
                        Some(value) if !value.is_null() => (
                            Some(value),
                            engine
                                .cell_store
                                .cse_anchor_covering(sheet_id, row, col)
                                .and_then(|(anchor, _)| authored_formula(engine, &anchor)),
                        ),
                        _ => continue,
                    },
                };
                let value = value.unwrap_or(&CellValue::Null);
                let formula = formula.filter(|text| !text.is_empty());
                let empty = match value {
                    CellValue::Null => true,
                    CellValue::Text(text) => text.is_empty(),
                    _ => false,
                };
                if empty && formula.is_none() {
                    continue;
                }
                let table = structured.then(|| {
                    super::services::resolve_structured_format_at_cell(
                        &engine.cell_store,
                        sheet_id,
                        row,
                        col,
                    )
                });
                let format = formats.at(
                    id.as_ref(),
                    row,
                    col,
                    table
                        .as_ref()
                        .and_then(|format| format.as_ref()?.number_format.as_deref()),
                );
                while let Some(gone) = last.next_if(|read| read.at < (row, col)) {
                    reading.removed.push(gone.at);
                }
                if let Some(read) = last.next_if(|read| read.at == (row, col)) {
                    if same_value(&read.value, value)
                        && read.formula.as_deref() == formula.as_deref()
                        && *read.format == *format
                    {
                        kept.push(read);
                        continue;
                    }
                }
                let text =
                    compute_formats::format_value(value, &format, &engine.settings.locale).text;
                let shown = match value {
                    CellValue::Error(error, _) => CellValue::Text(error.as_str().into()),
                    other => other.clone(),
                };
                let text = if text.is_empty() {
                    super::queries::plain_text(value)
                } else {
                    text
                };
                let formula = formula.map(Cow::into_owned);
                kept.push(Read {
                    at: (row, col),
                    value: value.clone(),
                    formula: formula.as_deref().map(Into::into),
                    format: codes
                        .entry(format.into_owned())
                        .or_insert_with_key(|code| code.as_str().into())
                        .clone(),
                });
                reading.cells.push((row, col, shown, text, formula));
            }
        }
    }
    reading.removed.extend(last.map(|read| read.at));
    (reading, kept)
}

/// Whether a table or pivot table on the sheet can format its cells.
fn has_structured_formats(engine: &ComputeEngine, sheet_id: &SheetId) -> bool {
    let id = sheet_id.to_uuid_string();
    let store = &engine.cell_store;
    store.all_tables().iter().any(|table| table.sheet_id == id)
        || store
            .all_pivot_tables()
            .iter()
            .any(|pivot| pivot.sheet == id)
}
