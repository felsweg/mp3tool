//! Frame body parsers: the length-prefixed, heterogeneous payloads behind
//! frame headers. These are intentionally hand-written (not deku-derived):
//! bodies are version-dependent, NUL-terminated field soups with embedded
//! binary data — opaque slices fed to the reusable binary components fit
//! better than derive enums here.

use crate::binary::{nul_terminated, text_encoding::TextEncoding};

use super::{Comment, Picture};

/// Decode a text frame body (first byte = encoding). Multi-valued content is
/// NUL-separated; values are joined with " / ".
pub fn join_frame_values(body: &[u8]) -> String {
    if body.is_empty() {
        return String::new();
    }
    let enc = TextEncoding::from_byte(body[0]);
    let text = enc.decode(&body[1..]);
    let mut parts: Vec<String> = Vec::new();
    for p in text.split('\0') {
        let p = p.trim();
        if !p.is_empty() {
            parts.push(p.to_string());
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        parts.join(" / ")
    }
}

pub fn decode_latin1(bytes: &[u8]) -> String {
    TextEncoding::Latin1.decode(bytes)
}

/// Split a text field that starts after the encoding byte. Returns
/// (text bytes, remaining data). For wide encodings the returned text keeps
/// any leading BOM so that decoding can handle it uniformly.
fn split_text(encoding: u8, data: &[u8]) -> (&[u8], &[u8]) {
    let enc = TextEncoding::from_byte(encoding);
    let wide = enc.unit_size() == 2;
    let bom = if wide { enc.bom_offset(data) } else { 0 };
    let (text_end, data_start) = nul_terminated::find_field_end(wide, bom, data);
    (&data[..text_end], &data[data_start..])
}

/// Strip BOM and trailing NUL padding from a decoded description.
fn clean_desc(s: String) -> String {
    s.trim_matches('\0')
        .trim_start_matches('\u{feff}')
        .to_string()
}

pub fn parse_apic(version: u8, body: &[u8]) -> Option<Picture> {
    if body.is_empty() {
        return None;
    }
    let enc = body[0];
    if version == 2 {
        // PIC: enc, 3-char format, pic type, description, data
        if body.len() < 6 {
            return None;
        }
        let fmt = decode_latin1(&body[1..4]);
        let mime = match fmt.as_str() {
            "PNG" => "image/png",
            "JPG" | "JPEG" => "image/jpeg",
            "GIF" => "image/gif",
            other => match other.parse::<u8>() {
                Ok(3) => "image/png",
                Ok(2) => "image/jpeg",
                _ => "application/octet-stream",
            },
        };
        let pic_type = body[4];
        let (text, data) = split_text(enc, &body[5..]);
        Some(Picture {
            mime: mime.to_string(),
            pic_type,
            description: clean_desc(TextEncoding::from_byte(enc).decode(text)),
            data: data.to_vec(),
        })
    } else {
        // APIC: enc, MIME (latin-1, NUL-terminated), pic type, description, data
        let rest = &body[1..];
        let (mime_bytes, rest) = split_text(0, rest);
        let mime = decode_latin1(mime_bytes).trim_end_matches('\0').to_string();
        if rest.is_empty() {
            return None;
        }
        let pic_type = rest[0];
        let (text, data) = split_text(enc, &rest[1..]);
        Some(Picture {
            mime,
            pic_type,
            description: clean_desc(TextEncoding::from_byte(enc).decode(text)),
            data: data.to_vec(),
        })
    }
}

pub fn parse_comm(body: &[u8]) -> Option<Comment> {
    if body.len() < 5 {
        return None;
    }
    let enc = body[0];
    let language = decode_latin1(&body[1..4]);
    // The comment text follows the (empty or not) short-language-description.
    let (_, text_bytes) = split_text(enc, &body[4..]);
    Some(Comment {
        language,
        text: clean_desc(TextEncoding::from_byte(enc).decode(text_bytes)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apic_v23_roundtrip_fields() {
        let enc = 3u8;
        let mut body = vec![enc];
        body.extend_from_slice(b"image/jpeg");
        body.push(0);
        body.push(3);
        body.extend_from_slice(b"cover");
        body.push(0);
        body.extend_from_slice(&[0xFF, 0xD8, 0x00]);
        let pic = parse_apic(3, &body).unwrap();
        assert_eq!(pic.mime, "image/jpeg");
        assert_eq!(pic.pic_type, 3);
        assert_eq!(pic.description, "cover");
        assert_eq!(pic.data, vec![0xFF, 0xD8, 0x00]);
    }

    #[test]
    fn apic_utf16_description_not_split_on_high_byte() {
        // 'r' in UTF-16LE is 72 00: the 00 must not look like a terminator.
        let enc = 1u8;
        let mut body = vec![enc];
        body.extend_from_slice(b"image/png");
        body.push(0);
        body.push(3);
        body.extend_from_slice(&[0xFF, 0xFE]); // BOM
        for u in "pr".encode_utf16().chain([0u16]) {
            body.extend_from_slice(&u.to_le_bytes());
        }
        body.extend_from_slice(&[0xDE, 0xAD]);
        let pic = parse_apic(4, &body).unwrap();
        assert_eq!(pic.description, "pr");
        assert_eq!(pic.data, vec![0xDE, 0xAD]);
    }

    #[test]
    fn comm_parses_language_and_text() {
        let enc = 3u8;
        let mut body = vec![enc];
        body.extend_from_slice(b"eng");
        body.push(0); // empty short-language-description
        body.extend_from_slice(b"hello");
        let c = parse_comm(&body).unwrap();
        assert_eq!(c.language, "eng");
        assert_eq!(c.text, "hello");
    }

    #[test]
    fn multivalue_joined() {
        let mut body = vec![3u8];
        body.extend_from_slice(b"Artist A\0Artist B");
        assert_eq!(join_frame_values(&body), "Artist A / Artist B");
    }
}