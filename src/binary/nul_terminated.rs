//! NUL-terminated text field scanning for multi-field binary bodies.
//!
//! A single scanner replaces the three near-identical scanners that used to
//! live in the ID3 layer: it finds the end of a text field whose terminator
//! is one NUL byte (single-byte encodings) or one wide NUL code unit at
//! even offsets (UTF-16), optionally skipping a leading BOM.

/// End offset (exclusive, past the terminator) and start offset of the data
/// following a NUL-terminated text field within `data`.
///
/// `wide` means the field is UTF-16: terminators are only recognised at
/// even offsets relative to the text start. `bom_offset` is the length (0 or
/// 2) of a leading BOM that should be skipped while scanning; the returned
/// ranges still cover the BOM so the caller can hand the whole field to the
/// decoder.
///
/// Returns `(text_end, data_start)` where `text_end` is the offset after the
/// terminator (or the end of `data` if none was found) and `data_start` is
/// where the following field begins (equal to `text_end`).
pub fn find_field_end(wide: bool, bom_offset: usize, data: &[u8]) -> (usize, usize) {
    let unit = if wide { 2 } else { 1 };
    let mut i = bom_offset;
    while i + unit <= data.len() {
        let aligned = wide && (i - bom_offset) % 2 != 0;
        if aligned {
            i += 1;
            continue;
        }
        let all_zero = data[i..i + unit].iter().all(|&b| b == 0);
        if all_zero {
            return (i + unit, i + unit);
        }
        i += unit;
    }
    (data.len(), data.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_byte_terminator() {
        let data = b"cover\0payload";
        let (end, start) = find_field_end(false, 0, data);
        assert_eq!(&data[..end], b"cover\0");
        assert_eq!(start, end);
        assert_eq!(&data[start..], b"payload");
    }

    #[test]
    fn wide_terminator_aligned() {
        // "r\0" in UTF-16LE: the 0x00 of 'r' must not count as a terminator.
        let mut data = Vec::new();
        data.extend_from_slice(&0x0072u16.to_le_bytes()); // 'r' in UTF-16LE
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(b"img");
        let (end, start) = find_field_end(true, 0, &data);
        assert_eq!(end, 4);
        assert_eq!(&data[start..], b"img");
    }

    #[test]
    fn bom_is_skipped_not_scanned() {
        // LE BOM followed by NUL terminator (empty description).
        let data = [0xFF, 0xFE, 0x00, 0x00, b'x'];
        let (end, start) = find_field_end(true, 2, &data);
        assert_eq!(end, 4);
        assert_eq!(&data[start..], b"x");
    }

    #[test]
    fn no_terminator_returns_end() {
        let data = b"tail";
        assert_eq!(find_field_end(false, 0, data), (4, 4));
        assert_eq!(find_field_end(true, 0, data), (4, 4));
    }

    #[test]
    fn trailing_nul_at_end() {
        let data = b"abc\0";
        let (end, _) = find_field_end(false, 0, data);
        assert_eq!(end, 4);
    }
}