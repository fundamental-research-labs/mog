//! Autofit service — compute optimal column widths and row heights from cell content.
//!
//! Iterates cells in the target column/row, formats display text via
//! `compute_formats::format_value`, measures text width/height via
//! `compute_text_measurement`, and returns the max dimension.
//!
//! Both read-only (compute dimension) and write (compute + set) variants
//! are provided. The bridge layer in `layout.rs` delegates to these functions.

use cell_types::SheetId;
use compute_text_measurement as text_measure;
use domain_types::units::{Pixels, points_to_pixels};
use rustc_hash::FxHashMap;
use value_types::{CellValue, ComputeError};

use crate::cells::CellStore;
use crate::snapshot::MutationResult;
use crate::storage::engine::settings::EngineSettings;
use crate::storage::engine::stores::EngineStores;
use crate::storage::properties;
use crate::storage::sheet::{dimensions, merges};

/// CSS pixels per typographic point (font sizes are stored in points).
const PX_PER_PT: f32 = 96.0 / 72.0;
/// Maximum autofit column width in pixels.
const MAX_AUTOFIT_WIDTH: Pixels = Pixels(500.0);
/// Maximum autofit row height in pixels (Excel max).
const MAX_AUTOFIT_HEIGHT: Pixels = Pixels(409.0);
/// Minimum column width in pixels.
const MIN_COL_WIDTH: Pixels = Pixels(20.0);
/// Minimum row height in pixels.
const MIN_ROW_HEIGHT: Pixels = Pixels(16.0);

// ---------------------------------------------------------------------------
// Read-only: compute optimal dimension without setting it
// ---------------------------------------------------------------------------

/// Compute the optimal width for a single column.
pub(in crate::storage::engine) fn auto_fit_column(
    stores: &mut EngineStores,
    cell_store: &CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    col: u32,
) -> Result<Pixels, ComputeError> {
    let grid = match stores.grid_indexes.get(sheet_id) {
        Some(g) => g,
        None => return Ok(stores.layout_metrics.default_column_width()),
    };

    let max_row = grid.row_count();

    // Collect cells to measure (avoids borrow conflict with stores.measurement_cache)
    let cells_to_measure: Vec<_> = cell_store
        .get_sheet(sheet_id)
        .into_iter()
        .flat_map(|sheet| sheet.cells_in_range(0, col, max_row.saturating_sub(1), col))
        .collect();

    let all_merges = cell_store
        .get_sheet(sheet_id)
        .map(|sheet| merges::get_all_merges(&stores.storage, *sheet_id, sheet))
        .unwrap_or_default();

    // Build merge lookup: (row, col) → index into all_merges. O(total merge area).
    let merge_at = build_merge_lookup(&all_merges);

    let mut max_width: Pixels = Pixels(0.0);

    for (cell_id, row, cell_col) in cells_to_measure {
        if dimensions::is_row_hidden(
            &stores.storage,
            sheet_id,
            row,
            stores.grid_indexes.get(sheet_id),
        ) {
            continue;
        }

        // Skip non-origin merge cells, and origin cells spanning multiple columns
        if let Some(&mi) = merge_at.get(&(row, cell_col)) {
            let merge = &all_merges[mi];
            if row != merge.start_row || cell_col != merge.start_col {
                continue;
            }
            if merge.end_col > merge.start_col {
                continue;
            }
        }

        let width = Pixels(measure_cell_width_for_autofit(
            stores, cell_store, settings, sheet_id, &cell_id, row, cell_col,
        ));
        if width.0 > max_width.0 {
            max_width = width;
        }
    }

    Ok(Pixels(
        max_width.0.clamp(MIN_COL_WIDTH.0, MAX_AUTOFIT_WIDTH.0),
    ))
}

/// Compute optimal widths for multiple columns in a single call.
pub(in crate::storage::engine) fn auto_fit_columns(
    stores: &mut EngineStores,
    cell_store: &CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    cols: &[u32],
) -> Result<Vec<(u32, Pixels)>, ComputeError> {
    let mut results = Vec::with_capacity(cols.len());
    for &col in cols {
        let width = auto_fit_column(stores, cell_store, settings, sheet_id, col)?;
        results.push((col, width));
    }
    Ok(results)
}

/// Compute the optimal height for a single row.
pub(in crate::storage::engine) fn auto_fit_row(
    stores: &mut EngineStores,
    cell_store: &CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    row: u32,
) -> Result<Pixels, ComputeError> {
    let grid = match stores.grid_indexes.get(sheet_id) {
        Some(g) => g,
        None => return Ok(stores.layout_metrics.default_row_height()),
    };

    let max_col = grid.col_count();

    let cells_to_measure: Vec<_> = cell_store
        .get_sheet(sheet_id)
        .into_iter()
        .flat_map(|sheet| sheet.cells_in_range(row, 0, row, max_col.saturating_sub(1)))
        .collect();

    let all_merges = cell_store
        .get_sheet(sheet_id)
        .map(|sheet| merges::get_all_merges(&stores.storage, *sheet_id, sheet))
        .unwrap_or_default();

    // Build merge lookup: (row, col) → index into all_merges. O(total merge area).
    let merge_at = build_merge_lookup(&all_merges);

    let mut max_height: Pixels = Pixels(0.0);

    for (cell_id, cell_row, col) in cells_to_measure {
        if dimensions::is_column_hidden(
            &stores.storage,
            sheet_id,
            col,
            stores.grid_indexes.get(sheet_id),
        ) {
            continue;
        }

        if let Some(&mi) = merge_at.get(&(cell_row, col)) {
            let merge = &all_merges[mi];
            if cell_row != merge.start_row || col != merge.start_col {
                continue;
            }
            if merge.end_row > merge.start_row {
                continue;
            }
        }

        let height = Pixels(measure_cell_height_for_autofit(
            stores, cell_store, settings, sheet_id, &cell_id, cell_row, col,
        ));
        if height.0 > max_height.0 {
            max_height = height;
        }
    }

    if max_height.0 == 0.0 {
        let default = points_to_pixels(super::queries::get_default_row_height(stores, sheet_id));
        return Ok(default);
    }

    // Excel never fits a row below one line of the workbook's Normal font:
    // the row's empty cells use it (an 8 pt line in a Calibri 11 workbook
    // fits to 15 pt, not 11.25 pt).
    let normal_line = normal_font_line_height(stores);
    Ok(Pixels(
        max_height
            .0
            .max(normal_line)
            .clamp(MIN_ROW_HEIGHT.0, MAX_AUTOFIT_HEIGHT.0),
    ))
}

/// Font family and pixel size autofit measures a cell with. A cell without
/// its own font uses the workbook's Normal style font.
fn autofit_font(stores: &EngineStores, effective: &domain_types::CellFormat) -> (String, f32) {
    // The cascade already applies the Normal style, so this lookup only runs
    // for a format that never went through it.
    let normal = || properties::get_workbook_base_format(&stores.storage);
    let family = effective
        .font_family
        .clone()
        .or_else(|| normal().font_family)
        .unwrap_or_else(|| "Calibri".to_string());
    // Layout is in 96-dpi pixels; the measurement functions take pixels.
    let size_pt = effective
        .font_size
        .or_else(|| normal().font_size)
        .map(|s| s.points() as f32)
        .unwrap_or(11.0);
    (family, size_pt * PX_PER_PT)
}

/// Height of one line of the workbook's Normal style font, in pixels.
fn normal_font_line_height(stores: &mut EngineStores) -> f64 {
    let (family, size) = autofit_font(stores, &domain_types::CellFormat::default());
    text_measure::measure_cell_height(
        stores
            .font_db
            .get_or_init(compute_text_measurement::FontDb::with_defaults),
        &family,
        size,
        false,
        false,
        false,
        "0",
        0.0,
    ) as f64
}

/// Compute optimal heights for multiple rows in a single call.
pub(in crate::storage::engine) fn auto_fit_rows(
    stores: &mut EngineStores,
    cell_store: &CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    rows: &[u32],
) -> Result<Vec<(u32, Pixels)>, ComputeError> {
    let mut results = Vec::with_capacity(rows.len());
    for &row in rows {
        let height = auto_fit_row(stores, cell_store, settings, sheet_id, row)?;
        results.push((row, height));
    }
    Ok(results)
}

// ---------------------------------------------------------------------------
// Write: compute + set in one call
// ---------------------------------------------------------------------------

/// Compute and set optimal widths for a single column.
pub(in crate::storage::engine) fn auto_fit_column_and_set(
    stores: &mut EngineStores,
    cell_store: &mut CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    col: u32,
) -> Result<MutationResult, ComputeError> {
    let width = auto_fit_column(stores, cell_store, settings, sheet_id, col)?;
    super::structural::set_col_width(stores, cell_store, sheet_id, col, width)
}

/// Compute and set optimal widths for multiple columns.
pub(in crate::storage::engine) fn auto_fit_columns_and_set(
    stores: &mut EngineStores,
    cell_store: &mut CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    cols: &[u32],
) -> Result<MutationResult, ComputeError> {
    let widths = auto_fit_columns(stores, cell_store, settings, sheet_id, cols)?;
    let mut combined = MutationResult::empty();
    for (col, width) in widths {
        let result = super::structural::set_col_width(stores, cell_store, sheet_id, col, width)?;
        merge_mutation_results(&mut combined, result);
    }
    Ok(combined)
}

/// Compute and set optimal heights for multiple rows.
pub(in crate::storage::engine) fn auto_fit_rows_and_set(
    stores: &mut EngineStores,
    cell_store: &mut CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    rows: &[u32],
) -> Result<MutationResult, ComputeError> {
    let heights = auto_fit_rows(stores, cell_store, settings, sheet_id, rows)?;
    let mut combined = MutationResult::empty();
    for (row, height) in heights {
        let result = super::structural::set_row_height(stores, cell_store, sheet_id, row, height)?;
        merge_mutation_results(&mut combined, result);
    }
    Ok(combined)
}

/// Merge dimension and floating object changes from `src` into `dst`.
fn merge_mutation_results(dst: &mut MutationResult, src: MutationResult) {
    dst.dimension_changes.extend(src.dimension_changes);
    dst.floating_object_changes
        .extend(src.floating_object_changes);
}

// ---------------------------------------------------------------------------
// Merge lookup
// ---------------------------------------------------------------------------

/// Build a HashMap from (row, col) to the index of the merge containing that
/// cell. Since merges never overlap, each position maps to at most one merge.
/// This turns per-cell merge lookups from O(M) to O(1).
fn build_merge_lookup(
    merges: &[domain_types::ResolvedMergedRegion],
) -> FxHashMap<(u32, u32), usize> {
    let mut map = FxHashMap::default();
    for (idx, m) in merges.iter().enumerate() {
        for r in m.start_row..=m.end_row {
            for c in m.start_col..=m.end_col {
                map.insert((r, c), idx);
            }
        }
    }
    map
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Measure the width a cell needs for its content.
fn measure_cell_width_for_autofit(
    stores: &mut EngineStores,
    cell_store: &CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    cell_id: &cell_types::CellId,
    row: u32,
    col: u32,
) -> f64 {
    let value = get_cell_value(stores, cell_store, sheet_id, cell_id);
    if matches!(value, CellValue::Null) {
        return 0.0;
    }

    let effective = get_effective_format(stores, cell_store, settings, sheet_id, cell_id, row, col);
    let format_code = effective.number_format.as_deref().unwrap_or("General");
    let display_text = compute_formats::format_value(&value, format_code, &settings.locale).text;

    if display_text.is_empty() {
        return 0.0;
    }

    let (font_family, font_size) = autofit_font(stores, &effective);
    let bold = effective.bold.unwrap_or(false);
    let italic = effective.italic.unwrap_or(false);
    let indent = effective.indent.unwrap_or(0);
    let rotation = effective.text_rotation.unwrap_or(0).max(0) as u16;

    if rotation != 0 {
        let (w, _h) = text_measure::measure_rotated_cell(
            stores
                .font_db
                .get_or_init(compute_text_measurement::FontDb::with_defaults),
            &font_family,
            font_size,
            bold,
            italic,
            &display_text,
            rotation,
        );
        return w as f64;
    }

    // Check cache
    if let Some((font_id, _)) = stores
        .font_db
        .get_or_init(compute_text_measurement::FontDb::with_defaults)
        .resolve_styled(&font_family, bold, italic)
        && let Some(cached) = stores
            .measurement_cache
            .get(font_id, font_size, &display_text)
    {
        let indent_px = indent as f32 * text_measure::cell_measure::INDENT_WIDTH;
        return (cached
            + text_measure::cell_measure::CELL_PADDING * 2.0
            + text_measure::cell_measure::AUTOFIT_PADDING
            + indent_px) as f64;
    }

    let width = text_measure::measure_cell_width(
        stores
            .font_db
            .get_or_init(compute_text_measurement::FontDb::with_defaults),
        &font_family,
        font_size,
        bold,
        italic,
        indent,
        &display_text,
    );

    width as f64
}

/// Measure the height a cell needs for its content.
fn measure_cell_height_for_autofit(
    stores: &mut EngineStores,
    cell_store: &CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    cell_id: &cell_types::CellId,
    row: u32,
    col: u32,
) -> f64 {
    let value = get_cell_value(stores, cell_store, sheet_id, cell_id);
    if matches!(value, CellValue::Null) {
        return 0.0;
    }

    let effective = get_effective_format(stores, cell_store, settings, sheet_id, cell_id, row, col);
    let format_code = effective.number_format.as_deref().unwrap_or("General");
    let display_text = compute_formats::format_value(&value, format_code, &settings.locale).text;

    if display_text.is_empty() {
        return 0.0;
    }

    let (font_family, font_size) = autofit_font(stores, &effective);
    let bold = effective.bold.unwrap_or(false);
    let italic = effective.italic.unwrap_or(false);
    let wrap_text = effective.wrap_text.unwrap_or(false);
    let rotation = effective.text_rotation.unwrap_or(0).max(0) as u16;

    if rotation != 0 {
        let (_w, h) = text_measure::measure_rotated_cell(
            stores
                .font_db
                .get_or_init(compute_text_measurement::FontDb::with_defaults),
            &font_family,
            font_size,
            bold,
            italic,
            &display_text,
            rotation,
        );
        return h as f64;
    }

    let available_width = stores
        .pixel_layout(sheet_id)
        .as_deref()
        .map(|li| li.get_col_width(col as usize).0 as f32)
        .unwrap_or(stores.layout_metrics.default_column_width_px as f32);

    let height = text_measure::measure_cell_height(
        stores
            .font_db
            .get_or_init(compute_text_measurement::FontDb::with_defaults),
        &font_family,
        font_size,
        bold,
        italic,
        wrap_text,
        &display_text,
        available_width,
    );

    height as f64
}

/// Get cell value: ComputeCore first, cell_store fallback.
fn get_cell_value(
    stores: &EngineStores,
    cell_store: &CellStore,
    sheet_id: &SheetId,
    cell_id: &cell_types::CellId,
) -> CellValue {
    stores
        .compute
        .get_cell_value(cell_store, cell_id)
        .cloned()
        .unwrap_or_else(|| {
            cell_store
                .get_cell_value_in_sheet(sheet_id, cell_id)
                .cloned()
                .unwrap_or(CellValue::Null)
        })
}

/// Get effective format for a cell (resolves col > row > table > cell cascade).
fn get_effective_format(
    stores: &EngineStores,
    cell_store: &CellStore,
    settings: &EngineSettings,
    sheet_id: &SheetId,
    cell_id: &cell_types::CellId,
    row: u32,
    col: u32,
) -> domain_types::CellFormat {
    let table_fmt = super::resolve_structured_format_at_cell(cell_store, sheet_id, row, col);
    let mut effective = properties::get_effective_format_by_id(
        &stores.storage,
        sheet_id,
        Some(&cell_id),
        row,
        col,
        table_fmt.as_ref(),
        stores.grid_indexes.get(sheet_id),
        cell_store.get_sheet(sheet_id),
    );
    domain_types::theme_color::resolve_theme_refs(&mut effective, &settings.theme_palette);
    effective
}
