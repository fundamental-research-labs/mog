use rustybuzz::ttf_parser::{GlyphId, Tag};
use rustybuzz::{Face, Feature, GlyphBuffer, UnicodeBuffer, shape};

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

/// Excel's layout width of text is the width Windows draws it at (whole-pixel
/// glyph advances at a whole-pixel em), scaled by this factor. Measured with
/// desktop Excel 16.0 on Windows: column autofit of Calibri, Arial and bold
/// text at 8 to 20 pt is 1.035 to 1.04 times the GDI text extent, and wrapping
/// with this scale reproduces Excel's line breaks.
pub const EXCEL_TEXT_SCALE: f32 = 1.038;

/// Rounding of a glyph's design advance to the whole pixels Windows draws it
/// at. Windows hinting rounds most advances to the nearest pixel but widens
/// some, and the bundled stand-in fonts can't reproduce the real fonts'
/// hinting. Text must never measure narrower than Excel (that clips it), so:
/// - inked glyphs under 4 px round up (Calibri `i` is 2.98 px at a 13 px em,
///   drawn as 4; 3.44 px at 15, drawn as 4);
/// - glyphs of 12 px or more round up from .25 (Arial `W` is 12.27 px at a
///   13 px em, drawn as 13);
/// - others round up from .43.
fn pixel_advance(design_px: f32, c: Option<char>) -> f32 {
    let inked = c.is_some_and(|c| !c.is_whitespace());
    if design_px <= 0.0 {
        0.0
    } else if inked && design_px < 4.0 {
        (design_px + 0.05).ceil()
    } else if design_px >= 12.0 {
        (design_px + 0.75).floor()
    } else {
        (design_px + 0.57).floor()
    }
}

/// Whole-pixel em Windows draws a font at (11 pt at 96 dpi: 14.67 px -> 15).
pub fn pixel_em(font_size: f32) -> f32 {
    font_size.round().max(1.0)
}

/// Width in ems Excel on Windows gives an East Asian character the face has
/// no glyph for (Excel draws it with a fallback font), or `None` for other
/// characters. Measured with desktop Excel's column autofit at 8 to 20 pt:
/// Hangul is 1 em; CJK ideographs, kana and fullwidth forms are 1.01 to 1.06
/// em, and about 1.12 em in bold.
pub fn excel_east_asian_em(c: char, bold: bool) -> Option<f32> {
    match c as u32 {
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7AF | 0xD7B0..=0xD7FF => {
            Some(1.0)
        }
        _ if east_asian_fallback_em(c).is_some() => Some(if bold { 1.12 } else { 1.06 }),
        _ => None,
    }
}

/// Whole-pixel advance Windows draws one shaped glyph with at `em` pixels.
/// Kerning is not applied, as in GDI. `digit_width` replaces the advance of
/// ASCII digits (see [`excel_text_width`]).
pub fn pixel_glyph_advance(
    face: &Face<'_>,
    em: f32,
    text: &str,
    cluster: u32,
    glyph_id: u32,
    digit_width: Option<f32>,
) -> f32 {
    let upem = face.units_per_em() as f32;
    if upem == 0.0 {
        return 0.0;
    }
    let c = text
        .get(cluster as usize..)
        .and_then(|rest| rest.chars().next());
    if let (Some(width), Some(c)) = (digit_width, c)
        && c.is_ascii_digit()
    {
        return width;
    }
    if glyph_id == 0
        && let Some(em_ratio) = c.and_then(|c| excel_east_asian_em(c, face.is_bold()))
    {
        return (em_ratio * em).round();
    }
    let advance = face
        .glyph_hor_advance(GlyphId(glyph_id as u16))
        .unwrap_or(0) as f32;
    pixel_advance(advance * em / upem, c)
}

/// Shape `text` for drawing and measuring as Windows does for Excel: glyph
/// selection only, without the optional ligatures GDI doesn't apply (advances
/// come from [`pixel_glyph_advance`]).
pub fn shape_text(face: &Face<'_>, text: &str) -> GlyphBuffer {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    let features = [
        Feature::new(Tag::from_bytes(b"liga"), 0, ..),
        Feature::new(Tag::from_bytes(b"clig"), 0, ..),
    ];
    shape(face, &features, buffer)
}

/// Width Windows draws `text` at: the sum of whole-pixel glyph advances at a
/// whole-pixel em.
pub fn pixel_text_width(
    face: &Face<'_>,
    font_size: f32,
    text: &str,
    digit_width: Option<f32>,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let em = pixel_em(font_size);
    let output = shape_text(face, text);
    output
        .glyph_infos()
        .iter()
        .map(|info| pixel_glyph_advance(face, em, text, info.cluster, info.glyph_id, digit_width))
        .sum()
}

/// Width Excel lays `text` out at, for column autofit and wrapping:
/// [`pixel_text_width`] times [`EXCEL_TEXT_SCALE`].
///
/// `digit_width`: Excel's column unit is the Normal font's maximum digit width
/// as Windows draws it (Calibri 11 pt: 7 px), so text in the Normal font at
/// its size draws its digits that wide. Pass the layout's maximum digit width
/// for such text; the bundled stand-in fonts measure digits slightly wider
/// (Carlito 11 pt: 7.6 px).
pub fn excel_text_width(
    face: &Face<'_>,
    font_size: f32,
    text: &str,
    digit_width: Option<f32>,
) -> f32 {
    EXCEL_TEXT_SCALE * pixel_text_width(face, font_size, text, digit_width)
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
