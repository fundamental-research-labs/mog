//! Grow auto-height rows to fit wrapped text before rendering.
//!
//! Excel sizes a row that has no stored height to fit its wrapped cells when
//! it opens a workbook. A screenshot that kept such rows at the default height
//! would show one clipped line per wrapped cell, so it would look tidy while
//! Excel shows tall rows. This pass applies the same measurement autofit uses
//! (`compute_text_measurement::measure_cell_height`), only grows rows, and
//! leaves rows with a stored height, hidden rows and merged cells unchanged.

use compute_text_measurement::FontDb;
use compute_wire::ViewportRenderData;

/// Excel's maximum row height: 409 pt, in pixels.
const MAX_ROW_HEIGHT: f64 = 409.0 * 96.0 / 72.0;
const DEFAULT_FONT_FAMILY: &str = "Calibri";

/// Grow rows marked auto-height so each holds its wrapped text.
///
/// `auto_height[i]` is true when viewport row `i` (relative to
/// `data.start_row`) has no stored height. Rows beyond the slice are treated as
/// having a stored height. Positions are rebuilt from the adjusted heights, so
/// `data.row_positions` keeps its `viewport_rows + 1` sentinel layout.
pub fn fit_wrapped_rows(data: &mut ViewportRenderData, font_db: &FontDb, auto_height: &[bool]) {
    let heights = fitted_row_heights(data, font_db, auto_height);
    apply_row_heights(data, &heights);
}

/// Height of each viewport row once auto-height rows fit their wrapped text.
///
/// `data` may span more columns than the image (for example every used column
/// of the rows), since Excel sizes a row from all of its cells. Returns an
/// empty vector when `data` has no row positions.
pub fn fitted_row_heights(
    data: &ViewportRenderData,
    font_db: &FontDb,
    auto_height: &[bool],
) -> Vec<f64> {
    let rows = data.row_positions.len().saturating_sub(1);
    if rows == 0 {
        return Vec::new();
    }
    let mut heights: Vec<f64> = data
        .row_positions
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect();

    for cell in &data.cells {
        let Some(local_row) = cell.row.checked_sub(data.start_row).map(|r| r as usize) else {
            continue;
        };
        let Some(local_col) = cell.col.checked_sub(data.start_col).map(|c| c as usize) else {
            continue;
        };
        if local_row >= rows
            || local_col + 1 >= data.col_positions.len()
            || !auto_height.get(local_row).copied().unwrap_or(false)
            || heights[local_row] <= 0.0
            || in_merge(data, cell.row, cell.col)
        {
            continue;
        }
        let Some(text) = cell.formatted.as_deref().filter(|t| !t.is_empty()) else {
            continue;
        };
        let Some(format) = data.format_palette.get(cell.format_idx as usize) else {
            continue;
        };
        if !format.wrap_text.unwrap_or(false) {
            continue;
        }
        let width = (data.col_positions[local_col + 1] - data.col_positions[local_col]) as f32;
        let family = format.font_family.as_deref().unwrap_or(DEFAULT_FONT_FAMILY);
        let size = crate::text::font_px(format.font_size.map(|size| size.points()));
        let bold = format.bold.unwrap_or(false);
        let italic = format.italic.unwrap_or(false);
        // Text that fits on one line leaves the row alone, as in Excel.
        let Some((_, entry)) = font_db.resolve_styled(family, bold, italic) else {
            continue;
        };
        let Some(face) = entry.face() else {
            continue;
        };
        let wrap_width = width - compute_text_measurement::cell_measure::CELL_PADDING * 2.0;
        if wrap_width <= 0.0
            || compute_text_measurement::wrap_text(&face, size, text, wrap_width) < 2
        {
            continue;
        }
        let needed = compute_text_measurement::measure_cell_height(
            font_db, family, size, bold, italic, true, text, width,
        ) as f64;
        let needed = needed.min(MAX_ROW_HEIGHT);
        if needed > heights[local_row] {
            heights[local_row] = needed;
        }
    }
    heights
}

/// Rebuild `data.row_positions` from per-row heights, keeping the trailing
/// sentinel. Does nothing unless there is exactly one height per row.
pub fn apply_row_heights(data: &mut ViewportRenderData, heights: &[f64]) {
    let rows = data.row_positions.len().saturating_sub(1);
    if rows == 0 || heights.len() != rows {
        return;
    }
    let mut position = data.row_positions[0];
    for (index, height) in heights.iter().enumerate() {
        data.row_positions[index] = position;
        position += height;
    }
    data.row_positions[rows] = position;
}

fn in_merge(data: &ViewportRenderData, row: u32, col: u32) -> bool {
    data.merges.iter().any(|merge| {
        row >= merge.start_row
            && row <= merge.end_row
            && col >= merge.start_col
            && col <= merge.end_col
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use compute_wire::{RenderViewportMerge, ViewportRenderCell};
    use domain_types::CellFormat;

    const LONG: &str = "2027 funding is better than the advance notice implied";

    fn cell(row: u32, col: u32, text: &str, format_idx: u16) -> ViewportRenderCell {
        ViewportRenderCell {
            row,
            col,
            format_idx,
            flags: 0,
            number_value: f64::NAN,
            formatted: Some(text.to_string()),
            error: None,
            bg_color_override: 0,
            font_color_override: 0,
            cf_extras: None,
        }
    }

    fn data(cells: Vec<ViewportRenderCell>) -> ViewportRenderData {
        let wrapped = CellFormat {
            wrap_text: Some(true),
            ..CellFormat::default()
        };
        ViewportRenderData {
            cells,
            format_palette: vec![CellFormat::default(), wrapped],
            merges: vec![],
            row_dimensions: vec![],
            col_dimensions: vec![],
            viewport_rows: 3,
            viewport_cols: 2,
            start_row: 0,
            start_col: 0,
            row_positions: vec![0.0, 20.0, 40.0, 60.0],
            col_positions: vec![0.0, 48.0, 112.0],
        }
    }

    fn heights_of(data: &ViewportRenderData) -> Vec<f64> {
        data.row_positions.windows(2).map(|p| p[1] - p[0]).collect()
    }

    #[test]
    fn auto_height_row_grows_to_fit_wrapped_text() {
        let db = FontDb::with_defaults();
        let mut d = data(vec![cell(0, 0, LONG, 1), cell(1, 0, "short", 1)]);
        fit_wrapped_rows(&mut d, &db, &[true, true, true]);
        let h = heights_of(&d);
        assert!(h[0] > 60.0, "wrapped row should hold several lines: {h:?}");
        assert_eq!(h[1], 20.0, "one-line wrapped cell keeps default height");
        assert_eq!(h[2], 20.0);
        assert_eq!(d.row_positions.len(), 4);
        assert_eq!(d.row_positions[0], 0.0);
        assert_eq!(*d.row_positions.last().unwrap(), h.iter().sum::<f64>());
    }

    #[test]
    fn stored_height_unwrapped_hidden_and_merged_rows_are_unchanged() {
        let db = FontDb::with_defaults();
        let mut d = data(vec![
            cell(0, 0, LONG, 1), // stored height
            cell(1, 0, LONG, 0), // wrap off
            cell(2, 0, LONG, 1), // merged
        ]);
        d.merges.push(RenderViewportMerge {
            start_row: 2,
            start_col: 0,
            end_row: 2,
            end_col: 1,
        });
        fit_wrapped_rows(&mut d, &db, &[false, true, true]);
        assert_eq!(heights_of(&d), vec![20.0, 20.0, 20.0]);

        let mut hidden = data(vec![cell(1, 0, LONG, 1)]);
        hidden.row_positions = vec![0.0, 20.0, 20.0, 40.0];
        fit_wrapped_rows(&mut hidden, &db, &[true, true, true]);
        assert_eq!(heights_of(&hidden), vec![20.0, 0.0, 20.0]);
    }

    #[test]
    fn rows_never_shrink_and_are_capped() {
        let db = FontDb::with_defaults();
        let mut d = data(vec![
            cell(0, 0, "a", 1),
            cell(1, 0, &"word ".repeat(400), 1),
        ]);
        d.row_positions = vec![0.0, 90.0, 110.0, 130.0];
        fit_wrapped_rows(&mut d, &db, &[true, true, true]);
        let h = heights_of(&d);
        assert_eq!(h[0], 90.0);
        assert!(
            (h[1] - 545.333).abs() < 0.01,
            "409 pt cap in pixels: {}",
            h[1]
        );
    }

    #[test]
    fn empty_positions_are_left_alone() {
        let db = FontDb::with_defaults();
        let mut d = data(vec![cell(0, 0, LONG, 1)]);
        d.row_positions.clear();
        fit_wrapped_rows(&mut d, &db, &[true]);
        assert!(d.row_positions.is_empty());
    }

    #[test]
    fn heights_measured_on_wider_data_apply_to_narrow_capture() {
        let db = FontDb::with_defaults();
        // Long wrapped text sits in column B; the capture only shows column A.
        let wide = data(vec![cell(0, 0, "a", 1), cell(0, 1, LONG, 1)]);
        let mut narrow = data(vec![cell(0, 0, "a", 1)]);
        narrow.col_positions = vec![0.0, 48.0];
        narrow.viewport_cols = 1;
        let heights = fitted_row_heights(&wide, &db, &[true, true, true]);
        apply_row_heights(&mut narrow, &heights);
        let h = heights_of(&narrow);
        assert!(h[0] > 60.0, "row sized from its off-capture cell: {h:?}");
        assert_eq!(&h[1..], &[20.0, 20.0]);
    }

    #[test]
    fn wrapped_rows_are_whole_excel_lines() {
        // Excel gives Calibri 11 20 px (15 pt) a line, so an autofit row of N
        // lines is N * 20 px. Font line metrics alone give 17.9 px a line.
        let db = FontDb::with_defaults();
        let mut d = data(vec![cell(0, 0, LONG, 1)]);
        fit_wrapped_rows(&mut d, &db, &[true, true, true]);
        let (_, entry) = db.resolve("Carlito").unwrap();
        let face = entry.face().unwrap();
        let lines = compute_text_measurement::wrap_text(
            &face,
            crate::text::font_px(None),
            LONG,
            48.0 - 2.0 * compute_text_measurement::cell_measure::CELL_PADDING,
        );
        assert!(lines >= 3, "{lines}");
        assert_eq!(heights_of(&d)[0], 20.0 * lines as f64);
    }

    #[test]
    fn apply_row_heights_ignores_mismatched_lengths() {
        let mut d = data(vec![]);
        apply_row_heights(&mut d, &[50.0]);
        assert_eq!(d.row_positions, vec![0.0, 20.0, 40.0, 60.0]);
    }
}
