//! ID3 text encodings (ISO-8859-1, UTF-16 with/without BOM, UTF-8).

/// One of the four ID3v2 text encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    /// ISO-8859-1 (single byte)
    Latin1 = 0,
    /// UTF-16 with LE/BE BOM; defaults to LE when the BOM is absent
    Utf16WithBom = 1,
    /// UTF-16BE without BOM
    Utf16Be = 2,
    /// UTF-8 (also the fallback for unknown encoding bytes)
    Utf8 = 3,
}

impl TextEncoding {
    pub fn from_byte(b: u8) -> Self {
        match b {
            0 => TextEncoding::Latin1,
            1 => TextEncoding::Utf16WithBom,
            2 => TextEncoding::Utf16Be,
            _ => TextEncoding::Utf8, // 3 = UTF-8, also fallback
        }
    }

    pub fn to_byte(self) -> u8 {
        self as u8
    }

    /// Width of one code unit in bytes (0 or 1 = single-byte characters).
    pub fn unit_size(self) -> usize {
        match self {
            TextEncoding::Latin1 | TextEncoding::Utf8 => 0,
            TextEncoding::Utf16WithBom | TextEncoding::Utf16Be => 2,
        }
    }

    /// Decode a text block. For `Utf16WithBom`, `bytes` must start at the
    /// BOM position when a BOM is present (it is detected and skipped).
    pub fn decode(self, bytes: &[u8]) -> String {
        match self {
            TextEncoding::Latin1 => decode_latin1(bytes),
            TextEncoding::Utf16WithBom => {
                if bytes.is_empty() {
                    return String::new();
                }
                let (le, body) = if bytes[0] == 0xFF && bytes.get(1) == Some(&0xFE) {
                    (true, &bytes[2..])
                } else if bytes[0] == 0xFE && bytes.get(1) == Some(&0xFF) {
                    (false, &bytes[2..])
                } else {
                    (true, bytes)
                };
                decode_utf16(body, le)
            }
            TextEncoding::Utf16Be => decode_utf16(bytes, false),
            TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        }
    }

    /// Encode text. For `Utf16WithBom` the result starts with an LE BOM
    /// (encoding position included); `Utf16Be` produces BOM-less UTF-16BE.
    pub fn encode(self, s: &str) -> Vec<u8> {
        match self {
            TextEncoding::Latin1 => s.chars().map(|c| c as u8).collect(),
            TextEncoding::Utf16WithBom => {
                let mut out = vec![0xFF, 0xFE];
                for u in s.encode_utf16() {
                    out.extend_from_slice(&u.to_le_bytes());
                }
                out
            }
            TextEncoding::Utf16Be => {
                let mut out = Vec::new();
                for u in s.encode_utf16() {
                    out.extend_from_slice(&u.to_be_bytes());
                }
                out
            }
            TextEncoding::Utf8 => s.as_bytes().to_vec(),
        }
    }

    /// Offset of the text body after an optional BOM at the start of `bytes`.
    pub fn bom_offset(self, bytes: &[u8]) -> usize {
        match self {
            TextEncoding::Utf16WithBom if has_bom(bytes) => 2,
            _ => 0,
        }
    }
}

fn has_bom(bytes: &[u8]) -> bool {
    bytes.len() >= 2
        && ((bytes[0] == 0xFF && bytes[1] == 0xFE) || (bytes[0] == 0xFE && bytes[1] == 0xFF))
}

fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn decode_utf16(bytes: &[u8], le: bool) -> String {
    let units: Vec<u16> = if le {
        bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect()
    } else {
        bytes
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect()
    };
    units
        .into_iter()
        .flat_map(|u| char::decode_utf16([u]))
        .filter_map(|r| r.ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_latin1_and_utf8() {
        let s = "hello";
        assert_eq!(TextEncoding::Latin1.decode(&TextEncoding::Latin1.encode(s)), s);
        assert_eq!(TextEncoding::Utf8.decode(&TextEncoding::Utf8.encode(s)), s);
    }

    #[test]
    fn roundtrip_utf16_with_bom() {
        let s = "Prophesy — ÄÖÜ";
        let bytes = TextEncoding::Utf16WithBom.encode(s);
        assert_eq!(bytes[0], 0xFF);
        assert_eq!(bytes[1], 0xFE);
        assert_eq!(TextEncoding::Utf16WithBom.decode(&bytes), s);
    }

    #[test]
    fn roundtrip_utf16_be_without_bom() {
        let s = "Prophesy — ÄÖÜ";
        let bytes = TextEncoding::Utf16Be.encode(s);
        assert_eq!(TextEncoding::Utf16Be.decode(&bytes), s);
    }

    #[test]
    fn bom_offset_detects_bom() {
        let with = [0xFF, 0xFE, b'a', 0];
        assert_eq!(TextEncoding::Utf16WithBom.bom_offset(&with), 2);
        let without = [b'a', 0, 0, 0];
        assert_eq!(TextEncoding::Utf16WithBom.bom_offset(&without), 0);
    }

    #[test]
    fn unknown_encoding_falls_back_to_utf8() {
        assert_eq!(TextEncoding::from_byte(7), TextEncoding::Utf8);
    }
}