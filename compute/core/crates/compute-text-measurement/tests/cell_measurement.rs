use compute_text_measurement::{
    FontDb, cell_measure, excel_text_width, measure_cell_height, measure_cell_width,
    measure_cell_width_with_digit_width, measure_line_height, measure_rotated_cell,
    measure_text_width,
};

#[test]
fn cell_width_empty_text_is_zero() {
    let db = FontDb::with_defaults();
    assert_eq!(
        measure_cell_width(&db, "Carlito", 11.0, false, false, 0, ""),
        0.0
    );
}

#[test]
fn cell_width_is_excel_layout_width_plus_padding() {
    let db = FontDb::with_defaults();
    let (_, entry) = db.resolve_styled("Carlito", false, false).unwrap();
    let face = entry.face().unwrap();
    let size = 11.0 * 96.0 / 72.0;
    let text = excel_text_width(&face, size, "Hello", None);
    let expected = (text
        + cell_measure::EXCEL_AUTOFIT_PADDING
        + 15.0 * cell_measure::AUTOFIT_PADDING_PER_EM_PX)
        .ceil();
    let actual = measure_cell_width(&db, "Carlito", size, false, false, 0, "Hello");
    assert_eq!(actual, expected);
    assert_eq!(actual.fract(), 0.0, "whole pixels");
}

#[test]
fn cell_width_indent_adds_indent_width_per_level() {
    let db = FontDb::with_defaults();
    let w0 = measure_cell_width(&db, "Carlito", 11.0, false, false, 0, "Hello");
    let w1 = measure_cell_width(&db, "Carlito", 11.0, false, false, 1, "Hello");
    let w3 = measure_cell_width(&db, "Carlito", 11.0, false, false, 3, "Hello");

    let indent = cell_measure::INDENT_WIDTH;
    assert!(
        (w1 - w0 - indent).abs() < 0.01,
        "1 indent should add {indent}: got {} difference",
        w1 - w0
    );
    assert!(
        (w3 - w0 - 3.0 * indent).abs() < 0.01,
        "3 indents should add {}: got {} difference",
        3.0 * indent,
        w3 - w0
    );
}

#[test]
fn cell_width_multiline_uses_widest_line() {
    let db = FontDb::with_defaults();
    let narrow = "i";
    let wide = "WWWWWWWW";
    let multiline = format!("{narrow}\n{wide}");

    let w_multi = measure_cell_width(&db, "Carlito", 11.0, false, false, 0, &multiline);
    let w_wide = measure_cell_width(&db, "Carlito", 11.0, false, false, 0, wide);

    assert!(
        (w_multi - w_wide).abs() < 0.01,
        "Multiline ({w_multi}) should equal widest line ({w_wide})"
    );
}

#[test]
fn cell_height_empty_text_is_zero() {
    let db = FontDb::with_defaults();
    assert_eq!(
        measure_cell_height(&db, "Carlito", 11.0, false, false, false, "", 100.0),
        0.0
    );
}

/// Autofit row heights desktop Excel produced (Windows, Excel 16.0 build
/// 20625, 100% zoom) for cells holding 1, 2 and 3 lines, in points. Measured
/// in a workbook whose Normal font is Calibri 6 pt, so the row's empty cells
/// set no floor. Aptos Narrow gave Calibri's heights at 8, 11, 14 and 20 pt.
const EXCEL_ROW_HEIGHTS_PT: [(&str, f32, [f32; 3]); 8] = [
    ("Calibri", 8.0, [11.25, 22.5, 33.75]),
    ("Calibri", 10.0, [12.75, 25.5, 38.25]),
    ("Calibri", 11.0, [15.0, 30.0, 45.0]),
    ("Calibri", 12.0, [15.75, 31.5, 47.25]),
    ("Calibri", 14.0, [18.75, 37.5, 56.25]),
    ("Calibri", 20.0, [26.25, 52.5, 78.75]),
    ("Arial", 10.0, [12.75, 25.5, 38.25]),
    ("Arial", 20.0, [25.5, 51.0, 76.5]),
];

#[test]
fn cell_height_matches_excel_row_heights() {
    let db = FontDb::with_defaults();
    for (family, size_pt, heights) in EXCEL_ROW_HEIGHTS_PT {
        let size_px = size_pt * 96.0 / 72.0;
        // Liberation Sans (the Arial stand-in) lacks Arial's hinting data, so
        // Arial 20 pt comes out one pixel (0.75 pt) short a line.
        let per_line_slack = if (family, size_pt) == ("Arial", 20.0) {
            0.75
        } else {
            0.0
        };
        for (lines, excel_pt) in heights.into_iter().enumerate() {
            let text = ["line1", "line1\nline2", "line1\nline2\nline3"][lines];
            for wrap in [false, true] {
                let px = measure_cell_height(&db, family, size_px, false, false, wrap, text, 500.0);
                let pt = px * 72.0 / 96.0;
                assert!(
                    (pt - excel_pt).abs() <= per_line_slack * (lines + 1) as f32 + 0.01,
                    "{family} {size_pt} pt, {} lines, wrap {wrap}: Mog {pt} pt, Excel {excel_pt} pt",
                    lines + 1
                );
            }
        }
    }
}

#[test]
fn cell_height_is_whole_lines_without_padding() {
    let db = FontDb::with_defaults();
    let (_, entry) = db.resolve_styled("Carlito", false, false).unwrap();
    let face = entry.face().unwrap();
    let size_px = 11.0 * 96.0 / 72.0;
    let line = compute_text_measurement::excel_line_metrics(&face, size_px).height;
    assert_eq!(line, 20.0, "Calibri 11 is 20 px a line in Excel");
    for text in ["A", "A\nB", "A\nB\nC", "A\nB\nC\nD\nE"] {
        let lines = text.split('\n').count() as f32;
        let h = measure_cell_height(&db, "Carlito", size_px, false, false, false, text, 500.0);
        assert_eq!(h, line * lines, "{text:?}");
    }
}

#[test]
fn excel_line_metrics_place_baseline_inside_line() {
    let db = FontDb::with_defaults();
    let (_, entry) = db.resolve_styled("Carlito", false, false).unwrap();
    let face = entry.face().unwrap();
    for size_pt in [8.0_f32, 11.0, 14.0, 20.0, 48.0] {
        let m = compute_text_measurement::excel_line_metrics(&face, size_pt * 96.0 / 72.0);
        assert!(
            m.baseline > 0.0 && m.baseline < m.height,
            "{size_pt}: {m:?}"
        );
        assert_eq!(m.height.fract(), 0.0, "whole pixels: {m:?}");
    }
}

/// Column autofit widths desktop Excel 16.0 (Windows, build 20625, 100%)
/// produced in a workbook whose Normal font is Calibri 11 pt, in pixels:
/// (font, size pt, bold, text, Excel width).
const EXCEL_COLUMN_WIDTHS_PX: [(&str, f32, bool, &str, f32); 96] = [
    ("Calibri", 8.0, false, "Hello", 32.0),
    ("Calibri", 8.0, false, "Quarterly revenue by", 107.0),
    (
        "Calibri",
        8.0,
        false,
        "Quarterly consolidated revenue summary",
        208.0,
    ),
    (
        "Calibri",
        8.0,
        false,
        "Operating expenses excluding one-off gain",
        210.0,
    ),
    (
        "Calibri",
        8.0,
        false,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        406.0,
    ),
    ("Calibri", 8.0, false, "1234567890", 67.0),
    ("Calibri", 8.0, false, "1,234,567.89", 70.0),
    ("Calibri", 8.0, false, "QUARTERLY REVENUE SUMMARY", 154.0),
    ("Calibri", 8.0, false, "iiiiiiiiiiiiiiiiiiii", 67.0),
    ("Calibri", 8.0, false, "WWWWWWWWWWWWWWWWWWWW", 212.0),
    ("Calibri", 8.0, false, "你好世界", 55.0),
    ("Calibri", 8.0, false, "日本語のテキストです", 129.0),
    ("Calibri", 10.0, false, "Hello", 36.0),
    ("Calibri", 10.0, false, "Quarterly revenue by", 124.0),
    (
        "Calibri",
        10.0,
        false,
        "Quarterly consolidated revenue summary",
        241.0,
    ),
    (
        "Calibri",
        10.0,
        false,
        "Operating expenses excluding one-off gain",
        246.0,
    ),
    (
        "Calibri",
        10.0,
        false,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        474.0,
    ),
    ("Calibri", 10.0, false, "1234567890", 77.0),
    ("Calibri", 10.0, false, "1,234,567.89", 79.0),
    ("Calibri", 10.0, false, "QUARTERLY REVENUE SUMMARY", 182.0),
    ("Calibri", 10.0, false, "iiiiiiiiiiiiiiiiiiii", 87.0),
    ("Calibri", 10.0, false, "WWWWWWWWWWWWWWWWWWWW", 253.0),
    ("Calibri", 10.0, false, "你好世界", 63.0),
    ("Calibri", 10.0, false, "日本語のテキストです", 150.0),
    ("Calibri", 11.0, false, "Hello", 40.0),
    ("Calibri", 11.0, false, "Quarterly revenue by", 141.0),
    (
        "Calibri",
        11.0,
        false,
        "Quarterly consolidated revenue summary",
        271.0,
    ),
    (
        "Calibri",
        11.0,
        false,
        "Operating expenses excluding one-off gain",
        280.0,
    ),
    (
        "Calibri",
        11.0,
        false,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        532.0,
    ),
    ("Calibri", 11.0, false, "1234567890", 77.0),
    ("Calibri", 11.0, false, "1,234,567.89", 82.0),
    ("Calibri", 11.0, false, "QUARTERLY REVENUE SUMMARY", 210.0),
    ("Calibri", 11.0, false, "iiiiiiiiiiiiiiiiiiii", 87.0),
    ("Calibri", 11.0, false, "WWWWWWWWWWWWWWWWWWWW", 274.0),
    ("Calibri", 11.0, false, "你好世界", 71.0),
    ("Calibri", 11.0, false, "日本語のテキストです", 170.0),
    ("Calibri", 14.0, false, "Hello", 48.0),
    ("Calibri", 14.0, false, "Quarterly revenue by", 176.0),
    (
        "Calibri",
        14.0,
        false,
        "Quarterly consolidated revenue summary",
        338.0,
    ),
    (
        "Calibri",
        14.0,
        false,
        "Operating expenses excluding one-off gain",
        343.0,
    ),
    (
        "Calibri",
        14.0,
        false,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        663.0,
    ),
    ("Calibri", 14.0, false, "1234567890", 110.0),
    ("Calibri", 14.0, false, "1,234,567.89", 115.0),
    ("Calibri", 14.0, false, "QUARTERLY REVENUE SUMMARY", 270.0),
    ("Calibri", 14.0, false, "iiiiiiiiiiiiiiiiiiii", 89.0),
    ("Calibri", 14.0, false, "WWWWWWWWWWWWWWWWWWWW", 359.0),
    ("Calibri", 14.0, false, "你好世界", 89.0),
    ("Calibri", 14.0, false, "日本語のテキストです", 214.0),
    ("Calibri", 20.0, false, "Hello", 67.0),
    ("Calibri", 20.0, false, "Quarterly revenue by", 246.0),
    (
        "Calibri",
        20.0,
        false,
        "Quarterly consolidated revenue summary",
        476.0,
    ),
    (
        "Calibri",
        20.0,
        false,
        "Operating expenses excluding one-off gain",
        487.0,
    ),
    (
        "Calibri",
        20.0,
        false,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        937.0,
    ),
    ("Calibri", 20.0, false, "1234567890", 154.0),
    ("Calibri", 20.0, false, "1,234,567.89", 161.0),
    ("Calibri", 20.0, false, "QUARTERLY REVENUE SUMMARY", 387.0),
    ("Calibri", 20.0, false, "iiiiiiiiiiiiiiiiiiii", 133.0),
    ("Calibri", 20.0, false, "WWWWWWWWWWWWWWWWWWWW", 506.0),
    ("Calibri", 20.0, false, "你好世界", 125.0),
    ("Calibri", 20.0, false, "日本語のテキストです", 299.0),
    ("Calibri", 11.0, true, "Hello", 40.0),
    ("Calibri", 11.0, true, "Quarterly revenue by", 141.0),
    (
        "Calibri",
        11.0,
        true,
        "Quarterly consolidated revenue summary",
        271.0,
    ),
    (
        "Calibri",
        11.0,
        true,
        "Operating expenses excluding one-off gain",
        280.0,
    ),
    (
        "Calibri",
        11.0,
        true,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        532.0,
    ),
    ("Calibri", 11.0, true, "1234567890", 77.0),
    ("Calibri", 11.0, true, "1,234,567.89", 82.0),
    ("Calibri", 11.0, true, "QUARTERLY REVENUE SUMMARY", 217.0),
    ("Calibri", 11.0, true, "iiiiiiiiiiiiiiiiiiii", 87.0),
    ("Calibri", 11.0, true, "WWWWWWWWWWWWWWWWWWWW", 295.0),
    ("Calibri", 11.0, true, "你好世界", 75.0),
    ("Calibri", 11.0, true, "日本語のテキストです", 181.0),
    ("Aptos Narrow", 11.0, false, "Hello", 39.0),
    ("Aptos Narrow", 11.0, false, "Quarterly revenue by", 134.0),
    (
        "Aptos Narrow",
        11.0,
        false,
        "Quarterly consolidated revenue summary",
        267.0,
    ),
    (
        "Aptos Narrow",
        11.0,
        false,
        "Operating expenses excluding one-off gain",
        274.0,
    ),
    (
        "Aptos Narrow",
        11.0,
        false,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        525.0,
    ),
    ("Aptos Narrow", 11.0, false, "1234567890", 77.0),
    ("Aptos Narrow", 11.0, false, "1,234,567.89", 82.0),
    (
        "Aptos Narrow",
        11.0,
        false,
        "QUARTERLY REVENUE SUMMARY",
        204.0,
    ),
    ("Aptos Narrow", 11.0, false, "iiiiiiiiiiiiiiiiiiii", 87.0),
    ("Aptos Narrow", 11.0, false, "WWWWWWWWWWWWWWWWWWWW", 253.0),
    ("Aptos Narrow", 11.0, false, "你好世界", 71.0),
    ("Aptos Narrow", 11.0, false, "日本語のテキストです", 170.0),
    ("Arial", 10.0, false, "Hello", 36.0),
    ("Arial", 10.0, false, "Quarterly revenue by", 128.0),
    (
        "Arial",
        10.0,
        false,
        "Quarterly consolidated revenue summary",
        249.0,
    ),
    (
        "Arial",
        10.0,
        false,
        "Operating expenses excluding one-off gain",
        258.0,
    ),
    (
        "Arial",
        10.0,
        false,
        "Elevated procedure and acute-care use remains above plan for the third quarter ok",
        492.0,
    ),
    ("Arial", 10.0, false, "1234567890", 77.0),
    ("Arial", 10.0, false, "1,234,567.89", 82.0),
    ("Arial", 10.0, false, "QUARTERLY REVENUE SUMMARY", 228.0),
    ("Arial", 10.0, false, "iiiiiiiiiiiiiiiiiiii", 67.0),
    ("Arial", 10.0, false, "WWWWWWWWWWWWWWWWWWWW", 274.0),
    ("Arial", 10.0, false, "你好世界", 63.0),
    ("Arial", 10.0, false, "日本語のテキストです", 150.0),
];

/// Rows allowed to come out more than one digit wider than Excel, with the
/// reason. No row may come out narrower than Excel: that clips the text.
fn wider_exception(font: &str, size: f32, text: &str) -> Option<&'static str> {
    let repeated = |c: char| text.chars().all(|t| t == c);
    match (font, size) {
        ("Aptos Narrow", _) => Some(
            "Aptos Narrow can't be bundled; Carlito stands in and is wider, so columns come out wider than Excel's",
        ),
        ("Calibri", 11.0) if repeated('W') => Some(
            "glyphs of 12 px or more round up to cover Arial's hinting; Calibri hints its W (13.33 px) down to 13 px",
        ),
        _ if text.chars().count() > 40 => Some(
            "per-glyph rounding, which keeps text from measuring narrower, adds up over 40+ characters",
        ),
        _ => None,
    }
}

/// Measure as Mog's autofit does in a Calibri 11 pt workbook: text in the
/// Normal font's face at its size draws digits at the 7 px column unit.
fn autofit_width(db: &FontDb, font: &str, size_pt: f32, bold: bool, text: &str) -> f32 {
    let size = size_pt * 96.0 / 72.0;
    let normal_face = |family: &str| db.resolve_styled(family, bold, false).map(|r| r.0);
    let digit_width =
        (size_pt == 11.0 && normal_face(font) == normal_face("Calibri")).then_some(7.0);
    measure_cell_width_with_digit_width(db, font, size, bold, false, 0, text, digit_width)
}

#[test]
fn column_widths_match_excel() {
    let db = FontDb::with_defaults();
    let mut report = Vec::new();
    let mut failures = Vec::new();
    for (font, size, bold, text, excel) in EXCEL_COLUMN_WIDTHS_PX {
        let mog = autofit_width(&db, font, size, bold, text);
        let (_, entry) = db.resolve_styled(font, bold, false).unwrap();
        let face = entry.face().unwrap();
        // One digit of this font at Excel's layout width.
        let one_char = excel_text_width(&face, size * 96.0 / 72.0, "0", None).ceil();
        let line = format!(
            "{font} {size} bold={bold} {text:?}: Excel {excel} px, Mog {mog} px ({:+})",
            mog - excel
        );
        report.push(line.clone());
        if mog < excel {
            failures.push(format!("narrower than Excel: {line}"));
        } else if mog > excel + one_char {
            // Still bounded: three digits, six for the Aptos stand-in.
            let bound = if font == "Aptos Narrow" { 6.0 } else { 3.0 };
            match wider_exception(font, size, text) {
                Some(_) if mog <= excel + bound * one_char => {}
                _ => failures.push(format!("more than one digit ({one_char} px) wider: {line}")),
            }
        }
    }
    println!("{}", report.join("\n"));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn long_text_is_not_narrower_than_excel() {
    // Calibri 11 "Quarterly consolidated revenue summary": Excel autofits it
    // to 271 px (203.25 pt); fractional design widths gave 257 px (192.75 pt).
    let db = FontDb::with_defaults();
    let mog = autofit_width(
        &db,
        "Calibri",
        11.0,
        false,
        "Quarterly consolidated revenue summary",
    );
    assert!((271.0..=280.0).contains(&mog), "{mog}");
}

#[test]
fn cjk_characters_are_wider_than_latin_letters() {
    let db = FontDb::with_defaults();
    let (_, entry) = db.resolve("Carlito").unwrap();
    let face = entry.face().unwrap();
    let size = 11.0 * 96.0 / 72.0;
    // 15 px em: ideographs draw 16 px (1.06 em), Hangul 15 px (1 em).
    let width = |t| compute_text_measurement::pixel_text_width(&face, size, t, None);
    assert_eq!(width("你"), 16.0);
    assert_eq!(width("한"), 15.0);
    assert!(width("M") < 16.0, "{}", width("M"));
    // Other characters the font lacks keep the .notdef advance.
    assert!(width("\u{0F00}") < 10.0, "{}", width("\u{0F00}"));
}

#[test]
fn cell_height_with_wrap_exceeds_without_wrap() {
    let db = FontDb::with_defaults();
    let text = "Hello World this is a long sentence that should wrap";

    let h_nowrap = measure_cell_height(&db, "Carlito", 11.0, false, false, false, text, 100.0);
    let h_wrap = measure_cell_height(&db, "Carlito", 11.0, false, false, true, text, 100.0);

    assert!(
        h_wrap > h_nowrap,
        "Wrapped ({h_wrap}) should be taller than unwrapped ({h_nowrap})"
    );
}

#[test]
fn cell_height_wrap_narrow_width_produces_more_lines() {
    let db = FontDb::with_defaults();
    let text = "Hello World foo bar baz";

    let h_wide = measure_cell_height(&db, "Carlito", 11.0, false, false, true, text, 500.0);
    let h_narrow = measure_cell_height(&db, "Carlito", 11.0, false, false, true, text, 50.0);

    assert!(
        h_narrow > h_wide,
        "Narrow ({h_narrow}) should be taller than wide ({h_wide})"
    );
}

#[test]
fn cell_width_missing_font_returns_zero() {
    let db = FontDb::default();
    assert_eq!(
        measure_cell_width(&db, "Nonexistent", 11.0, false, false, 0, "Hello"),
        0.0
    );
}

#[test]
fn cell_height_missing_font_returns_fallback() {
    let db = FontDb::default();
    let font_size_pt = 11.0;
    let font_size_px = font_size_pt;
    let expected = font_size_px * cell_measure::DEFAULT_LINE_HEIGHT_FACTOR;

    let h = measure_cell_height(
        &db,
        "Nonexistent",
        font_size_pt,
        false,
        false,
        false,
        "Hello",
        100.0,
    );
    assert!(
        (h - expected).abs() < 0.01,
        "Missing font height {h} should be fallback {expected}"
    );
}

#[test]
fn rotated_cell_zero_degrees_matches_standard() {
    let db = FontDb::with_defaults();
    let text = "Hello";
    let (rw, rh) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 0);
    let w = measure_cell_width(&db, "Carlito", 11.0, false, false, 0, text);
    let h = measure_cell_height(&db, "Carlito", 11.0, false, false, false, text, 0.0);

    assert!((rw - w).abs() < 0.01, "rot0 width {rw} != cell width {w}");
    assert!((rh - h).abs() < 0.01, "rot0 height {rh} != cell height {h}");
}

#[test]
fn rotated_cell_90_degrees_swaps_dimensions() {
    let db = FontDb::with_defaults();
    let (_, entry) = db.resolve_styled("Carlito", false, false).unwrap();
    let face = entry.face().unwrap();

    let font_size_px = 11.0;
    let text_w = measure_text_width(&face, font_size_px, "Hello");
    let line_h = measure_line_height(&face, font_size_px);
    let pad2 = cell_measure::CELL_PADDING * 2.0;

    let expected_w = line_h + pad2 + cell_measure::AUTOFIT_PADDING;
    let expected_h = text_w + pad2;

    let (rw, rh) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, "Hello", 90);

    assert!(
        (rw - expected_w).abs() < 0.1,
        "90 degree width: {rw} vs expected {expected_w}"
    );
    assert!(
        (rh - expected_h).abs() < 0.1,
        "90 degree height: {rh} vs expected {expected_h}"
    );
}

#[test]
fn rotated_cell_45_degrees_symmetric() {
    let db = FontDb::with_defaults();
    let (rw, rh) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, "Hello", 45);

    let diff = rw - rh;
    assert!(
        (diff - cell_measure::AUTOFIT_PADDING).abs() < 0.1,
        "At 45 degrees, width-height diff ({diff}) should equal AUTOFIT_PADDING ({})",
        cell_measure::AUTOFIT_PADDING
    );
}

#[test]
fn rotated_cell_255_vertical_stacking() {
    let db = FontDb::with_defaults();
    let (_, entry) = db.resolve_styled("Carlito", false, false).unwrap();
    let face = entry.face().unwrap();

    let text = "Hello";
    let font_size_px = 11.0;
    let line_h = measure_line_height(&face, font_size_px);
    let pad2 = cell_measure::CELL_PADDING * 2.0;

    let expected_w = font_size_px + pad2;
    let expected_h = 5.0 * line_h + pad2;

    let (rw, rh) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 255);

    assert!(
        (rw - expected_w).abs() < 0.1,
        "255 width: {rw} vs expected {expected_w}"
    );
    assert!(
        (rh - expected_h).abs() < 0.1,
        "255 height: {rh} vs expected {expected_h}"
    );
}

#[test]
fn rotated_cell_empty_text_zero_rotation() {
    let db = FontDb::with_defaults();
    let (rw, _rh) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, "", 90);
    assert_eq!(rw, 0.0, "Empty text width should be 0");
}

#[test]
fn rotated_cell_complementary_angles_swap() {
    let db = FontDb::with_defaults();
    let text = "Test";
    let (w30, h30) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 30);
    let (w60, h60) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 60);

    let autofit = cell_measure::AUTOFIT_PADDING;
    assert!(
        ((w30 - autofit) - h60).abs() < 0.5,
        "w(30)-autofit={} should approximate h(60)={h60}",
        w30 - autofit
    );
    assert!(
        (h30 - (w60 - autofit)).abs() < 0.5,
        "h(30)={h30} should approximate w(60)-autofit={}",
        w60 - autofit
    );
}

#[test]
fn rotated_cell_missing_font_returns_zero() {
    let db = FontDb::default();
    let (w, h) = measure_rotated_cell(&db, "Nonexistent", 11.0, false, false, "Hello", 90);
    assert_eq!(
        (w, h),
        (0.0, 0.0),
        "Missing font in rotation should return (0,0)"
    );
}

#[test]
fn rotated_cell_clockwise_rotation_over_90() {
    let db = FontDb::with_defaults();
    let text = "Hello";
    let (w45, h45) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 45);
    let (w135, h135) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 135);

    assert!(
        (w45 - w135).abs() < 0.1,
        "rotation 45 width ({w45}) should match 135 width ({w135})"
    );
    assert!(
        (h45 - h135).abs() < 0.1,
        "rotation 45 height ({h45}) should match 135 height ({h135})"
    );
}

#[test]
fn rotated_cell_180_degrees_is_horizontal() {
    let db = FontDb::with_defaults();
    let text = "Hello";
    let (w90, h90) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 90);
    let (w180, h180) = measure_rotated_cell(&db, "Carlito", 11.0, false, false, text, 180);

    assert!(
        (w90 - w180).abs() < 0.1,
        "rotation 90 width ({w90}) should match 180 width ({w180})"
    );
    assert!(
        (h90 - h180).abs() < 0.1,
        "rotation 90 height ({h90}) should match 180 height ({h180})"
    );
}
