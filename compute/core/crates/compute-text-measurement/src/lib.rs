//! Rustybuzz-backed text shaping and spreadsheet cell measurement helpers.

pub mod cache;
pub mod cell_measure;
pub mod error;
pub mod font_db;
pub mod shaper;
pub mod wrap;

pub use cache::MeasurementCache;
pub use cell_measure::{
    measure_cell_height, measure_cell_width, measure_cell_width_with_digit_width,
    measure_rotated_cell,
};
pub use error::*;
pub use font_db::FontDb;
pub use shaper::{
    EXCEL_TEXT_SCALE, ExcelLineMetrics, east_asian_fallback_em, excel_east_asian_em,
    excel_line_metrics, excel_text_width, glyph_advance, measure_line_height, measure_text_width,
    pixel_em, pixel_glyph_advance, pixel_text_width, shape_text,
};
pub use wrap::{wrap_lines, wrap_text};
