//! Headless sheet screenshot — renders a cell range to a PNG buffer.
//!
//! Builds sparse pixel geometry and loads bundled fonts on demand.

use cell_types::SheetId;
use compute_screenshot::ScreenshotOptions;
use compute_screenshot::canvas::CssRect;
use compute_screenshot::charts::ChartOverlay;
use domain_types::domain::floating_object::FloatingObjectData;

use bridge_core as bridge;

use super::ComputeEngine;

/// Largest region (rows x used columns) measured to fit captured rows to
/// wrapped text outside the captured columns. Larger regions fall back to
/// measuring only the captured cells.
const MAX_ROW_FIT_MEASURE_CELLS: u64 = 250_000;

#[bridge::api(
    service = "ComputeEngine",
    key = "doc_id",
    group = "screenshot",
    fn_prefix = "compute",
    crate_path = "compute_core"
)]
impl ComputeEngine {
    /// Capture a PNG screenshot of a cell range.
    ///
    /// Builds `ViewportRenderData` for the requested region, rasterizes it
    /// with the bundled font database, and returns PNG bytes.
    /// `start_row`, `start_col`, `end_row`, `end_col` are **inclusive, 0-based**
    /// (matching the output of `parseCellRange` on the JS side).
    ///
    /// Logically a read — no engine state is authoritatively mutated; the
    /// viewport format palette is an observational cache.
    #[bridge::read]
    pub fn capture_screenshot(
        &self,
        sheet_id: &SheetId,
        start_row: u32,
        start_col: u32,
        end_row: u32,
        end_col: u32,
        dpr: f64,
        show_headers: bool,
        show_gridlines: bool,
        max_width: Option<u32>,
        max_height: Option<u32>,
    ) -> Vec<u8> {
        // parseCellRange returns inclusive bounds; the viewport builder uses
        // exclusive end.  Convert: inclusive end_row/col → exclusive +1.
        let exc_end_row = end_row + 1;
        let exc_end_col = end_col + 1;

        let mut viewport_data = self.build_viewport_render_data(
            sheet_id,
            start_row,
            start_col,
            exc_end_row,
            exc_end_col,
        );

        // Rows without a stored height are sized by Excel on open to fit the
        // wrapped text in any of their cells; draw them that way rather than
        // at the default height. Measure across every used column of the
        // rows so text outside the captured columns still counts, unless
        // that region is too large to build cheaply.
        let grid = self.stores.grid_indexes.get(sheet_id);
        let auto_height: Vec<bool> = (start_row..exc_end_row)
            .map(|row| {
                crate::storage::sheet::dimensions::get_row_height_explicit(
                    &self.stores.storage,
                    sheet_id,
                    row,
                    grid,
                )
                .is_none()
            })
            .collect();
        let font_db = self
            .stores
            .font_db
            .get_or_init(compute_text_measurement::FontDb::with_defaults);
        if auto_height.iter().any(|&auto| auto) {
            let used_cols = grid.map_or(0, |g| g.col_count()).max(exc_end_col);
            let rows = u64::from(exc_end_row - start_row);
            let measure_wider = used_cols > exc_end_col || start_col > 0;
            let heights = if measure_wider
                && rows * u64::from(used_cols) <= MAX_ROW_FIT_MEASURE_CELLS
            {
                let measure =
                    self.build_viewport_render_data(sheet_id, start_row, 0, exc_end_row, used_cols);
                compute_screenshot::fitted_row_heights(&measure, font_db, &auto_height)
            } else {
                compute_screenshot::fitted_row_heights(&viewport_data, font_db, &auto_height)
            };
            compute_screenshot::apply_row_heights(&mut viewport_data, &heights);
        }

        // build_position_array now emits viewport_rows + 1 entries — the
        // trailing entry is the sentinel (top edge of `exc_end_row`), which
        // the renderer needs to know the bottom edge of the last cell. No
        // manual append needed: the wire contract carries it inline.
        let row_origin = viewport_data.row_positions.first().copied().unwrap_or(0.0);
        let col_origin = viewport_data.col_positions.first().copied().unwrap_or(0.0);
        let data_width = viewport_data
            .col_positions
            .last()
            .map(|last| last - col_origin)
            .unwrap_or(0.0);
        let data_height = viewport_data
            .row_positions
            .last()
            .map(|last| last - row_origin)
            .unwrap_or(0.0);
        let chart_overlays = self.build_chart_screenshot_overlays(
            sheet_id,
            col_origin,
            row_origin,
            data_width,
            data_height,
        );

        // Positions from the layout index are absolute (relative to the
        // sheet origin).  Shift them so position[0] = 0, giving the
        // renderer a tight canvas with no blank margin.
        if let Some(&origin) = viewport_data.row_positions.first() {
            for p in &mut viewport_data.row_positions {
                *p -= origin;
            }
        }
        if let Some(&origin) = viewport_data.col_positions.first() {
            for p in &mut viewport_data.col_positions {
                *p -= origin;
            }
        }

        let options = ScreenshotOptions {
            dpr: dpr as f32,
            show_headers,
            show_gridlines,
            max_width,
            max_height,
        };

        compute_screenshot::render_sheet_to_png_with_charts(
            &viewport_data,
            self.stores
                .font_db
                .get_or_init(compute_text_measurement::FontDb::with_defaults),
            &options,
            &chart_overlays,
        )
    }

    fn build_chart_screenshot_overlays(
        &self,
        sheet_id: &SheetId,
        col_origin: f64,
        row_origin: f64,
        data_width: f64,
        data_height: f64,
    ) -> Vec<ChartOverlay> {
        let sheet = self.cell_store.get_sheet(sheet_id);
        let layout = self.stores.pixel_layout(sheet_id);

        super::services::objects::get_all_charts(&self.stores, sheet_id)
            .into_iter()
            .filter(|chart| chart.common.visible && chart.common.printable)
            .filter_map(|chart| {
                let json = serde_json::to_value(&chart).ok()?;
                let bounds = crate::storage::sheet::floating_objects::compute_object_pixel_bounds(
                    sheet,
                    layout.as_deref(),
                    &json,
                )?;
                let x = bounds.x.get();
                let y = bounds.y.get();
                let w = bounds.width.get();
                let h = bounds.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return None;
                }

                let local_x = x - col_origin;
                let local_y = y - row_origin;
                if local_x + w < 0.0
                    || local_y + h < 0.0
                    || local_x > data_width
                    || local_y > data_height
                {
                    return None;
                }

                let FloatingObjectData::Chart(mut chart_data) = chart.data else {
                    return None;
                };

                let series_count = chart_data
                    .series
                    .as_ref()
                    .map(|series| series.len())
                    .unwrap_or(0)
                    .max(1);
                let mut colors = chart_data.colors.take().unwrap_or_default();
                if let Some(series) = &chart_data.series {
                    colors.extend(series.iter().filter_map(|series| series.color.clone()));
                }
                let series_names = chart_data
                    .series
                    .as_ref()
                    .map(|series| {
                        series
                            .iter()
                            .filter_map(|series| series.name.clone())
                            .collect()
                    })
                    .unwrap_or_default();

                Some(ChartOverlay {
                    rect: CssRect::new(local_x as f32, local_y as f32, w as f32, h as f32),
                    chart_type: chart_data.chart_type.as_str().to_string(),
                    title: chart_data.title.take(),
                    colors,
                    series_names,
                    series_count,
                    point_count: 4,
                    z_index: chart.common.z_index,
                })
            })
            .collect()
    }
}
