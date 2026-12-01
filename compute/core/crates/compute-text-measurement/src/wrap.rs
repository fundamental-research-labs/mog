use rustybuzz::Face;

use crate::font_db;
use crate::shaper::excel_text_width;

/// Wrap text at `max_width` pixels and return the number of resulting lines.
/// Lines are measured at Excel's layout width ([`excel_text_width`]).
///
/// Break rules (Excel's wrap-text behaviour):
/// - Explicit `\n` (and `\r\n`) always start a new line
/// - A line may break after whitespace, and after a hyphen inside a word
/// - CJK characters are individual break opportunities
/// - Trailing whitespace does not count toward the width of a line
/// - A word wider than `max_width` is broken between characters
pub fn wrap_text(face: &Face<'_>, font_size: f32, text: &str, max_width: f32) -> usize {
    if text.is_empty() || max_width <= 0.0 {
        return 1;
    }

    let mut total_lines = 0;

    // First split on explicit newlines
    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        if paragraph.is_empty() {
            total_lines += 1;
            continue;
        }
        total_lines += wrap_paragraph(face, font_size, paragraph, max_width);
    }

    total_lines
}

/// Wrap a single paragraph (no embedded newlines) and return line count.
fn wrap_paragraph(face: &Face<'_>, font_size: f32, text: &str, max_width: f32) -> usize {
    paragraph_line_starts(face, font_size, text, max_width).len()
}

/// Wrap text at `max_width` pixels and return the resulting lines.
///
/// Uses exactly the break rules of [`wrap_text`], so a renderer drawing these
/// lines and an autofit sizing rows from `wrap_text` always agree on the line
/// count. Explicit `\n` (and `\r\n`) breaks are honored. Each returned line
/// keeps any trailing whitespace at its soft break; callers drawing text should
/// trim it before measuring alignment. A non-positive `max_width` returns the
/// explicit lines unwrapped.
pub fn wrap_lines<'a>(
    face: &Face<'_>,
    font_size: f32,
    text: &'a str,
    max_width: f32,
) -> Vec<&'a str> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        if paragraph.is_empty() || max_width <= 0.0 {
            lines.push(paragraph);
            continue;
        }
        let starts = paragraph_line_starts(face, font_size, paragraph, max_width);
        for (index, &start) in starts.iter().enumerate() {
            let end = starts.get(index + 1).copied().unwrap_or(paragraph.len());
            lines.push(&paragraph[start..end]);
        }
    }
    lines
}

/// Byte offsets where each wrapped line of a single paragraph starts.
/// The first entry is always 0.
fn paragraph_line_starts(
    face: &Face<'_>,
    font_size: f32,
    text: &str,
    max_width: f32,
) -> Vec<usize> {
    let fits = |from: usize, to: usize| {
        excel_text_width(face, font_size, text[from..to].trim_end(), None) <= max_width
    };
    let breaks = find_break_opportunities(text);
    let mut starts = vec![0];
    let mut start = 0;

    loop {
        // Last break opportunity that keeps the line within the width. Every
        // scan stops at the first overflow, so a line costs about its own
        // length to measure, never the rest of the paragraph.
        let mut next = None;
        let mut overflowed = false;
        for &bp in breaks.iter().filter(|&&bp| bp > start && bp < text.len()) {
            if fits(start, bp) {
                next = Some(bp);
            } else {
                overflowed = true;
                break;
            }
        }
        // No later break overflowed, so only the final unbreakable stretch can:
        // grow it a character at a time until it overflows or ends.
        let mut last_char_fit = None;
        if !overflowed {
            let from = next.unwrap_or(start);
            let mut rest_fits = true;
            for end in char_ends(text, from) {
                if fits(start, end) {
                    last_char_fit = Some(end);
                } else {
                    rest_fits = false;
                    break;
                }
            }
            if rest_fits {
                break;
            }
        }
        // Prefer the last fitting break. Otherwise the word is wider than the
        // cell, so break between characters, keeping at least one per line.
        let next = next.unwrap_or_else(|| {
            last_char_fit.unwrap_or_else(|| {
                let mut ends = char_ends(text, start);
                let mut end = ends.next().unwrap_or(text.len());
                for candidate in ends {
                    if fits(start, candidate) {
                        end = candidate;
                    } else {
                        break;
                    }
                }
                end
            })
        });
        if next >= text.len() || text[next..].chars().all(char::is_whitespace) {
            break;
        }
        start = next;
        starts.push(start);
    }

    starts
}

/// Byte offsets just after each character of `text[from..]`.
fn char_ends(text: &str, from: usize) -> impl Iterator<Item = usize> + '_ {
    text[from..]
        .char_indices()
        .map(move |(i, c)| from + i + c.len_utf8())
}

/// Find byte positions in `text` where a line break is allowed.
/// Returns sorted Vec of byte offsets AFTER which a break can occur.
fn find_break_opportunities(text: &str) -> Vec<usize> {
    let mut breaks = Vec::new();
    let mut last_was_space = false;
    let mut prev: Option<char> = None;
    let mut chars = text.char_indices().peekable();

    while let Some((i, c)) = chars.next() {
        let end = i + c.len_utf8();
        let next = chars.peek().map(|&(_, n)| n);

        if c.is_whitespace() {
            // Break after whitespace
            breaks.push(end);
            last_was_space = true;
        } else if font_db::FontDb::needs_cjk(&text[i..end]) {
            // CJK characters are individual break opportunities
            // Break before and after CJK chars
            if !last_was_space && i > 0 {
                breaks.push(i);
            }
            breaks.push(end);
            last_was_space = false;
        } else {
            // Break after a hyphen between two word characters ("in-network").
            if c == '-'
                && prev.is_some_and(char::is_alphanumeric)
                && next.is_some_and(char::is_alphanumeric)
            {
                breaks.push(end);
            }
            last_was_space = false;
        }
        prev = Some(c);
    }

    breaks.sort_unstable();
    breaks.dedup();
    breaks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font_db::FontDb;

    fn face_for(family: &str) -> rustybuzz::Face<'static> {
        let db = FontDb::with_defaults();
        let (_, entry) = db.resolve(family).unwrap();
        let data = entry.data().to_vec();
        let leaked = Box::leak(data.into_boxed_slice());
        rustybuzz::Face::from_slice(leaked, entry.index()).unwrap()
    }

    #[test]
    fn wrap_empty_text_returns_one_line() {
        let face = face_for("Carlito");
        assert_eq!(wrap_text(&face, 16.0, "", 100.0), 1);
    }

    #[test]
    fn wrap_zero_width_returns_one_line() {
        let face = face_for("Carlito");
        assert_eq!(wrap_text(&face, 16.0, "Hello", 0.0), 1);
        assert_eq!(wrap_text(&face, 16.0, "Hello", -10.0), 1);
    }

    #[test]
    fn wrap_short_text_fits_in_one_line() {
        let face = face_for("Carlito");
        let w = crate::shaper::excel_text_width(&face, 16.0, "Hi", None);
        assert_eq!(wrap_text(&face, 16.0, "Hi", w + 50.0), 1);
    }

    #[test]
    fn wrap_explicit_newlines_produce_lines() {
        let face = face_for("Carlito");

        assert_eq!(
            wrap_text(&face, 16.0, "A\nB", 1000.0),
            2,
            "One newline should produce 2 lines"
        );
        assert_eq!(
            wrap_text(&face, 16.0, "A\nB\nC", 1000.0),
            3,
            "Two newlines should produce 3 lines"
        );
        assert_eq!(
            wrap_text(&face, 16.0, "\n", 1000.0),
            2,
            "Single newline should produce two empty paragraphs"
        );
    }

    #[test]
    fn wrap_two_words_forced_to_two_lines() {
        let face = face_for("Liberation Mono");

        let word_w = crate::shaper::excel_text_width(&face, 16.0, "AAAA", None);
        let space_w = crate::shaper::excel_text_width(&face, 16.0, " ", None);
        let total = word_w * 2.0 + space_w;

        let max_width = word_w + space_w + 1.0;
        assert!(
            max_width < total,
            "Sanity: max_width {max_width} < total {total}"
        );

        let lines = wrap_text(&face, 16.0, "AAAA AAAA", max_width);
        assert_eq!(lines, 2, "Two words exceeding width should wrap to 2 lines");
    }

    #[test]
    fn wrap_force_break_unbreakable_token() {
        let face = face_for("Liberation Mono");

        let char_w = crate::shaper::excel_text_width(&face, 16.0, "A", None);
        let max_width = char_w * 5.0;

        // Excel breaks a word wider than the cell between characters.
        assert_eq!(
            wrap_text(&face, 16.0, "AAAAAAAAAA", max_width),
            2,
            "10-char word in a 5-char cell breaks into 2 lines"
        );
        assert_eq!(
            wrap_text(&face, 16.0, "AAAAAAAAAA AAAAAAAAAA", max_width),
            4,
            "Two overflowing words break into 4 lines"
        );
    }

    #[test]
    fn wrap_cjk_characters_break_individually() {
        let face = face_for("Carlito");

        let cjk_w = crate::shaper::excel_text_width(&face, 16.0, "你", None);
        let max_width = cjk_w * 1.5;

        let lines = wrap_text(&face, 16.0, "你好世", max_width);
        assert_eq!(lines, 3, "3 CJK chars in narrow column should be 3 lines");
    }

    #[test]
    fn wrap_mixed_latin_and_cjk() {
        let face = face_for("Carlito");

        let hi_w = crate::shaper::excel_text_width(&face, 16.0, "Hi", None);
        let cjk_w = crate::shaper::excel_text_width(&face, 16.0, "你", None);
        let max_width = hi_w + cjk_w * 1.5;

        let lines = wrap_text(&face, 16.0, "Hi你好", max_width);
        assert_eq!(lines, 2, "Should break between CJK chars: 'Hi你' + '好'");
    }

    #[test]
    fn wrap_newlines_and_wrapping_combined() {
        let face = face_for("Liberation Mono");

        let char_w = crate::shaper::excel_text_width(&face, 16.0, "A", None);
        let max_width = char_w * 6.5;

        let lines = wrap_text(&face, 16.0, "AAA AAA\nBBB BBB", max_width);
        assert_eq!(lines, 4, "2 paragraphs each wrapping to 2 lines = 4 total");
    }

    #[test]
    fn wrap_multiple_words_counts_lines_correctly() {
        let face = face_for("Liberation Mono");

        let char_w = crate::shaper::excel_text_width(&face, 16.0, "A", None);
        let max_width = char_w * 10.5;

        let lines = wrap_text(&face, 16.0, "AAAA AAAA AAAA AAAA", max_width);
        assert_eq!(lines, 2, "4 words fitting 2-per-line should be 2 lines");
    }

    #[test]
    fn wrap_lines_agree_with_wrap_text_count() {
        let face = face_for("Carlito");
        let samples = [
            "",
            "Hi",
            "Managed care; value-based care",
            "2027 funding is better than the advance notice implied",
            "AAA AAA\nBBB BBB",
            "line one\r\nline two",
            "Hi你好世界",
        ];
        for width in [20.0, 40.0, 63.0, 120.0, 1000.0] {
            for text in samples {
                let lines = wrap_lines(&face, 14.67, text, width);
                assert_eq!(
                    lines.len(),
                    wrap_text(&face, 14.67, text, width),
                    "line count differs for {text:?} at width {width}"
                );
            }
        }
    }

    #[test]
    fn wrap_lines_returns_text_of_each_line() {
        let face = face_for("Liberation Mono");
        let char_w = crate::shaper::excel_text_width(&face, 16.0, "A", None);
        let lines = wrap_lines(&face, 16.0, "AAAA BBBB CCCC\nDD", char_w * 10.5);
        assert_eq!(lines, vec!["AAAA BBBB ", "CCCC", "DD"]);
    }

    #[test]
    fn wrap_lines_strips_carriage_returns_and_keeps_blank_lines() {
        let face = face_for("Carlito");
        assert_eq!(
            wrap_lines(&face, 16.0, "a\r\n\nb", 1000.0),
            vec!["a", "", "b"]
        );
    }

    #[test]
    fn wrap_lines_non_positive_width_keeps_explicit_lines() {
        let face = face_for("Carlito");
        assert_eq!(
            wrap_lines(&face, 16.0, "one two\nthree", 0.0),
            vec!["one two", "three"]
        );
    }

    #[test]
    fn wrap_lines_multibyte_text_splits_on_char_boundaries() {
        let face = face_for("Carlito");
        let text = "café naïve résumé déjà vu 🙂 Zürich–München straße 東京都 千代田区";
        for width in [1.0_f32, 8.0, 20.0, 45.0, 90.0, 400.0] {
            let lines = wrap_lines(&face, 11.0, text, width);
            assert_eq!(
                lines.concat(),
                text,
                "lines must cover the text exactly at {width}"
            );
            assert_eq!(
                lines.len(),
                wrap_text(&face, 11.0, text, width),
                "count at {width}"
            );
        }
    }

    #[test]
    fn wrap_lines_breaks_overlong_words_between_characters() {
        let face = face_for("Liberation Mono");
        let char_w = crate::shaper::excel_text_width(&face, 16.0, "A", None);
        let lines = wrap_lines(&face, 16.0, "Healthcare plans", char_w * 7.5);
        assert_eq!(lines, vec!["Healthc", "are ", "plans"]);
        // A cell narrower than one character still makes progress.
        let lines = wrap_lines(&face, 16.0, "abc", char_w * 0.5);
        assert_eq!(lines, vec!["a", "b", "c"]);
    }

    #[test]
    fn wrap_lines_breaks_after_hyphens_inside_words() {
        let face = face_for("Liberation Mono");
        let char_w = crate::shaper::excel_text_width(&face, 16.0, "A", None);
        assert_eq!(
            wrap_lines(&face, 16.0, "2026-03-31", char_w * 8.5),
            vec!["2026-03-", "31"]
        );
        assert_eq!(
            wrap_lines(&face, 16.0, "in-network care", char_w * 11.5),
            vec!["in-network ", "care"]
        );
        // A leading or spaced dash is not a break point.
        assert_eq!(wrap_lines(&face, 16.0, "-5", char_w * 1.5), vec!["-", "5"]);
    }

    #[test]
    fn trailing_spaces_do_not_force_a_break() {
        let face = face_for("Liberation Mono");
        let char_w = crate::shaper::excel_text_width(&face, 16.0, "A", None);
        // "AAAA " is 5 chars but fits a 4.5-char cell because the space is trailing.
        assert_eq!(wrap_text(&face, 16.0, "AAAA BBBB", char_w * 4.5), 2);
        assert_eq!(wrap_text(&face, 16.0, "AAAA   ", char_w * 4.5), 1);
    }

    #[test]
    fn crlf_and_lf_count_the_same_lines() {
        let face = face_for("Carlito");
        for width in [10.0_f32, 30.0, 60.0, 120.0] {
            assert_eq!(
                wrap_text(&face, 11.0, "word1 word2\r\nword3 word4", width),
                wrap_text(&face, 11.0, "word1 word2\nword3 word4", width),
                "width {width}"
            );
        }
    }

    #[test]
    fn long_text_wraps_in_bounded_time() {
        let face = face_for("Carlito");
        // Excel's 32,767-character cell limit in a narrow column. Debug builds
        // shape text far more slowly, so they check a shorter text.
        let chars = if cfg!(debug_assertions) {
            4_096
        } else {
            32_767
        };
        let words = "funding ".repeat(chars / 8);
        let word = "x".repeat(chars);
        let started = std::time::Instant::now();
        assert!(wrap_text(&face, 11.0, &words, 56.0) > chars / 64);
        assert!(wrap_text(&face, 11.0, &word, 56.0) > chars / 16);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "took {:?}",
            started.elapsed()
        );
    }
}
