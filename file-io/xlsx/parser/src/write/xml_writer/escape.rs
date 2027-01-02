use std::io::Write;

/// Appends `text`, with each byte that `escape` handles written by it and the rest copied in runs.
#[inline]
fn append_escaped(
    buffer: &mut Vec<u8>,
    text: &str,
    special: impl Fn(u8) -> bool,
    escape: impl Fn(&mut Vec<u8>, u8),
) {
    let bytes = text.as_bytes();
    let mut written = 0;
    for (at, &byte) in bytes.iter().enumerate() {
        if special(byte) {
            buffer.extend_from_slice(&bytes[written..at]);
            escape(buffer, byte);
            written = at + 1;
        }
    }
    buffer.extend_from_slice(&bytes[written..]);
}

#[inline]
pub(super) fn append_escaped_text(buffer: &mut Vec<u8>, text: &str) {
    append_escaped(
        buffer,
        text,
        |byte| matches!(byte, b'&' | b'<' | b'>'),
        |buffer, byte| {
            buffer.extend_from_slice(match byte {
                b'&' => b"&amp;".as_slice(),
                b'<' => b"&lt;",
                _ => b"&gt;",
            });
        },
    );
}

#[inline]
pub(super) fn append_escaped_attr(buffer: &mut Vec<u8>, value: &str) {
    append_escaped(
        buffer,
        value,
        |byte| matches!(byte, b'&' | b'<' | b'>' | b'"' | b'\'' | 0x00..=0x1F),
        |buffer, byte| match byte {
            b'&' => buffer.extend_from_slice(b"&amp;"),
            b'<' => buffer.extend_from_slice(b"&lt;"),
            b'>' => buffer.extend_from_slice(b"&gt;"),
            b'"' => buffer.extend_from_slice(b"&quot;"),
            b'\'' => buffer.extend_from_slice(b"&apos;"),
            _ => {
                write!(buffer, "&#{byte};").ok();
            }
        },
    );
}

#[inline]
pub(super) fn normalize_cdata(content: &str) -> String {
    content.replace("]]>", "]]]]><![CDATA[>")
}

#[inline]
pub(super) fn normalize_comment(content: &str) -> String {
    content.replace("--", "- -")
}
