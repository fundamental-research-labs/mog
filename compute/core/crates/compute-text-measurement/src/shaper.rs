use rustybuzz::{Face, UnicodeBuffer, shape};

/// Measure the width of `text` in pixels when rendered at `font_size` using `face`.
///
/// This uses HarfBuzz-level shaping via rustybuzz, so it handles:
/// - Ligatures (fi, fl, ffi)
/// - Kerning (AV, To, etc.)
/// - Complex scripts (Arabic, Devanagari, Thai)
/// - CJK full-width glyphs
pub fn measure_text_width(face: &Face<'_>, font_size: f32, text: &str) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let upem = face.units_per_em() as f32;
    if upem == 0.0 {
        return 0.0;
    }
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    let output = shape(face, &[], buffer);
    let total: i32 = output
        .glyph_infos()
        .iter()
        .zip(output.glyph_positions())
        .map(|(info, pos)| glyph_advance(text, info.cluster, info.glyph_id, pos.x_advance, upem))
        .sum();
    total as f32 * font_size / upem
}

/// Advance of one shaped glyph in font units. A character the face has no
/// glyph for shapes to `.notdef` (glyph 0), whose advance is about half an em
/// in the bundled Latin fonts. Excel draws East Asian characters with a
/// fallback font instead, so those get the width Excel gives them.
pub fn glyph_advance(text: &str, cluster: u32, glyph_id: u32, x_advance: i32, upem: f32) -> i32 {
    if glyph_id != 0 {
        return x_advance;
    }
    text.get(cluster as usize..)
        .and_then(|rest| rest.chars().next())
        .and_then(east_asian_fallback_em)
        .map_or(x_advance, |em| (em * upem).round() as i32)
}

/// Width in ems that Excel on Windows gives an East Asian character drawn
/// with a fallback font, or `None` for other characters. Measured with
/// desktop Excel's column autofit at 11 and 14 pt: Hangul is about 1 em;
/// CJK ideographs, kana and fullwidth forms are 1.04 to 1.09 em. 1.1 em keeps
/// columns from coming out narrower than Excel's.
pub fn east_asian_fallback_em(c: char) -> Option<f32> {
    match c as u32 {
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7AF | 0xD7B0..=0xD7FF => {
            Some(1.0)
        }
        0x2E80..=0x2FDF
        | 0x3000..=0x303E
        | 0x3040..=0x312F
        | 0x3190..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x20000..=0x2FFFD
        | 0x30000..=0x3FFFD => Some(1.1),
        _ => None,
    }
}

/// Vertical layout of one line of text in an Excel row, in 96-dpi pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExcelLineMetrics {
    /// Height one line adds to an autofit row.
    pub height: f32,
    /// Distance from the top of the line to its baseline.
    pub baseline: f32,
}

/// Line metrics as Excel lays out rows: the font's Windows ascent, descent and
/// external leading at a whole-pixel em, each rounded to whole pixels, plus one
/// pixel above and below. An autofit row holding `n` lines is `n * height`.
/// Checked against desktop Excel's autofit rows: Calibri 8/10/11/12/14/20 pt
/// and Arial 10 pt match exactly (15/17/20/21/25/35 and 17 px a line); Arial
/// 20 pt is one pixel short a line (33 vs 34 px), from hinting data in Arial
/// that its bundled stand-in lacks.
pub fn excel_line_metrics(face: &Face<'_>, font_size: f32) -> ExcelLineMetrics {
    let upem = face.units_per_em() as f32;
    let em = font_size.round().max(1.0);
    if upem == 0.0 {
        let height = (em * 1.2).round() + 2.0;
        return ExcelLineMetrics {
            height,
            baseline: (em * 0.9).round() + 1.0,
        };
    }
    let hhea_ascent = face.ascender() as f32;
    let hhea_descent = -(face.descender() as f32);
    let (ascent, descent) = match face.tables().os2 {
        Some(os2) if os2.windows_ascender() > 0 => (
            os2.windows_ascender() as f32,
            -(os2.windows_descender() as f32),
        ),
        _ => (hhea_ascent, hhea_descent),
    };
    // Windows' external leading: the part of the font's line spacing beyond
    // its ascent and descent (none for Calibri, about 1 px for Arial at 20 pt).
    let leading = (hhea_ascent + hhea_descent + face.line_gap() as f32 - ascent - descent).max(0.0);
    let ascent_px = (ascent * em / upem).round();
    let descent_px = (descent.max(0.0) * em / upem).round();
    let leading_px = (leading * em / upem).round();
    ExcelLineMetrics {
        height: ascent_px + descent_px + leading_px + 2.0,
        baseline: leading_px + ascent_px + 1.0,
    }
}

/// Measure the height of a single line of text (ascent + descent + line gap).
/// Returns the line height in pixels at the given font size.
pub fn measure_line_height(face: &Face<'_>, font_size: f32) -> f32 {
    let upem = face.units_per_em() as f32;
    if upem == 0.0 {
        return font_size * 1.2; // fallback
    }
    let ascender = face.ascender() as f32;
    let descender = face.descender() as f32; // negative
    let line_gap = face.line_gap() as f32;
    (ascender - descender + line_gap) * font_size / upem
}
