//! Minimal, dependency-free ID3 tag reader/writer.
//!
//! Supports reading ID3v2.2 / ID3v2.3 / ID3v2.4 and ID3v1 tags.
//! Supports writing ID3v2.4 (latest) and ID3v2.3 tags.

use std::fmt;

use serde::Serialize;

use deku::prelude::*;

use crate::binary::text_encoding::TextEncoding;

pub mod frames;
pub mod header;

#[derive(Debug)]
pub struct Id3Error(pub String);

impl fmt::Display for Id3Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

pub type Result<T> = std::result::Result<T, Id3Error>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comment {
    pub language: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Picture {
    pub mime: String,
    pub pic_type: u8,
    pub description: String,
    pub data: Vec<u8>,
}

/// A parsed ID3 tag. `version` is 1 (ID3v1), 2, 3 or 4 for ID3v2.x.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Id3Tag {
    pub version: u8,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<String>,
    pub track: Option<String>,
    pub genre: Option<String>,
    pub comment: Option<Comment>,
    pub pictures: Vec<Picture>,
}

// ---------------------------------------------------------------------------
// Synchsafe integers (ID3v2.4): delegated to the reusable binary component
// ---------------------------------------------------------------------------

pub fn synchsafe_decode(bytes: &[u8]) -> usize {
    crate::binary::synchsafe::decode(bytes)
}

pub fn synchsafe_encode(value: usize, out: &mut Vec<u8>) {
    // Writer path: values come from frame/tag sizes we just built and are
    // well below the 2^28 limit; fall back to truncation only on absurd input.
    let _ = crate::binary::synchsafe::encode(value, out);
}

// ---------------------------------------------------------------------------
// Text helpers (write path; reading goes through frames + binary components)
// ---------------------------------------------------------------------------

/// Encode text for a given ID3 text encoding. For encodings 1/2 the result
/// starts at the encoding position (BOM included for 1).
fn encode_text(encoding: u8, s: &str) -> Vec<u8> {
    // Historical behaviour: everything except UTF-8 was written as UTF-16 with BOM.
    if encoding == 3 {
        TextEncoding::Utf8.encode(s)
    } else {
        TextEncoding::Utf16WithBom.encode(s)
    }
}


/// Returns the version and end offset of a leading ID3v2 tag, if present.
fn parse_id3v2_header(data: &[u8]) -> Option<(u8 /*version*/, usize /*tag end*/)> {
    if data.len() < header::TagHeaderV2::HEADER_LEN {
        return None;
    }
    let ((_, _), hdr) = header::TagHeaderV2::from_bytes((data, 0)).ok()?;
    let tag_len = hdr.total_len();
    if tag_len > data.len() {
        return None;
    }
    Some((hdr.major, tag_len))
}

/// Remove a leading ID3v2 tag; returns the audio portion.
pub fn strip_id3v2(data: &[u8]) -> &[u8] {
    match parse_id3v2_header(data) {
        Some((_, end)) => &data[end..],
        None => data,
    }
}

/// Remove a trailing ID3v1 tag (128 bytes starting with "TAG"); returns audio.
pub fn strip_id3v1(data: &[u8]) -> &[u8] {
    if data.len() >= header::ID3V1_LEN
        && &data[data.len() - header::ID3V1_LEN..data.len() - header::ID3V1_LEN + 3] == b"TAG"
    {
        &data[..data.len() - header::ID3V1_LEN]
    } else {
        data
    }
}

fn unsynchronise_decode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        out.push(data[i]);
        if data[i] == 0xFF && i + 1 < data.len() && data[i + 1] == 0x00 {
            i += 1; // skip the stuffed zero
        }
        i += 1;
    }
    out
}

/// Parse an ID3 tag (v2.2/v2.3/v2.4 or v1) from `data`. Returns None if no
/// tag is present.
pub fn parse_tag(data: &[u8]) -> Result<Option<Id3Tag>> {
    if let Some((version, tag_end)) = parse_id3v2_header(data) {
        return parse_id3v2(data, version, tag_end).map(Some);
    }
    if data.len() >= 128 && &data[data.len() - 128..data.len() - 125] == b"TAG" {
        return Ok(Some(parse_id3v1(data)));
    }
    Ok(None)
}

fn trim_nul(s: &str) -> String {
    s.trim_matches('\0').to_string()
}

fn parse_id3v2(data: &[u8], version: u8, tag_end: usize) -> Result<Id3Tag> {
    let flags = data[5];
    let mut body: &[u8] = &data[10..tag_end];
    let unsynced;
    if version >= 4 && (flags & 0x80) != 0 {
        unsynced = unsynchronise_decode(body);
        body = &unsynced;
    }

    // Skip extended header
    let mut pos = 0;
    if (flags & 0x40) != 0 && body.len() >= 4 {
        let ext_size = if version >= 4 {
            synchsafe_decode(&body[0..4])
        } else {
            u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize
        };
        pos = 4 + ext_size;
        if pos > body.len() {
            return Err(Id3Error("corrupt extended header".into()));
        }
    }

    // v2.2 frames: 3-byte id + 3-byte size (no flags).
    // v2.3/v2.4 frames: 4-byte id + 4-byte size + 2 flag bytes.
    let mut tag = Id3Tag {
        version,
        ..Default::default()
    };

    let mut pos = pos; // shadow: continue after the extended header
    while pos < body.len() {
        // Parse the per-version frame header with deku; the body follows as
        // an opaque slice (length-prefixed, heterogeneous).
        let (header_len, frame_size, id) = if version == 2 {
            let ((_, _), h) = match header::FrameHeaderV22::from_bytes((&body[pos..], 0)) {
                Ok(v) => v,
                Err(_) => break, // padding or garbage: stop
            };
            if !is_frame_id(&h.id) {
                break;
            }
            (header::FrameHeaderV22::HEADER_LEN, h.size(), frames::decode_latin1(&h.id))
        } else if version >= 4 {
            let ((_, _), h) = match header::FrameHeaderV24::from_bytes((&body[pos..], 0)) {
                Ok(v) => v,
                Err(_) => break,
            };
            if !is_frame_id(&h.id) {
                break;
            }
            (header::FrameHeaderV24::HEADER_LEN, h.size.0 as usize, frames::decode_latin1(&h.id))
        } else {
            let ((_, _), h) = match header::FrameHeaderV23::from_bytes((&body[pos..], 0)) {
                Ok(v) => v,
                Err(_) => break,
            };
            if !is_frame_id(&h.id) {
                break;
            }
            (header::FrameHeaderV23::HEADER_LEN, h.size as usize, frames::decode_latin1(&h.id))
        };

        let data_start = pos + header_len;
        let data_end = data_start + frame_size;
        if data_end > body.len() {
            break; // truncated frame
        }
        let frame_body = &body[data_start..data_end];

        match id.as_str() {
            "TT2" | "TIT2" => tag.title = Some(frames::join_frame_values(frame_body)),
            "TP1" | "TPE1" => tag.artist = Some(frames::join_frame_values(frame_body)),
            "TAL" | "TALB" => tag.album = Some(frames::join_frame_values(frame_body)),
            "TYE" | "TYER" | "TDRC" => tag.year = Some(frames::join_frame_values(frame_body)),
            "TRK" | "TRCK" => tag.track = Some(frames::join_frame_values(frame_body)),
            "TCO" | "TCON" => tag.genre = Some(frames::join_frame_values(frame_body)),
            "COM" | "COMM" => tag.comment = frames::parse_comm(frame_body),
            "PIC" | "APIC" => {
                if let Some(pic) = frames::parse_apic(version, frame_body) {
                    tag.pictures.push(pic);
                }
            }
            _ => {} // ignore unknown frames
        }
        pos = data_end;
    }

    Ok(tag)
}

/// Frame ids are ASCII uppercase letters plus digits (e.g. "TIT2").
fn is_frame_id(id: &[u8]) -> bool {
    !id.is_empty() && id.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn parse_id3v1(data: &[u8]) -> Id3Tag {
    let t = &data[data.len() - header::ID3V1_LEN..];
    let Ok(((_, _), v1)) = header::Id3v1Tag::from_bytes((t, 0)) else {
        return Id3Tag {
            version: 1,
            ..Default::default()
        };
    };
    let field = |bytes: &[u8; 30]| {
        let s = trim_nul(&frames::decode_latin1(bytes));
        let s = s.trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    };
    let mut tag = Id3Tag {
        version: 1,
        title: field(&v1.title),
        artist: field(&v1.artist),
        album: field(&v1.album),
        year: {
            let s = trim_nul(&frames::decode_latin1(&v1.year));
            let s = s.trim().to_string();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        },
        comment: None,
        ..Default::default()
    };
    let comment_raw = trim_nul(&frames::decode_latin1(&v1.comment));
    // ID3v1.1: zero byte == 0, track byte holds the track number
    if v1.zero == 0 && v1.track != 0 {
        tag.comment = Some(Comment {
            language: "eng".into(),
            text: if comment_raw.is_empty() {
                format!("track {}", v1.track)
            } else {
                format!("{} (track {})", comment_raw, v1.track)
            },
        });
        tag.track = Some(v1.track.to_string());
    } else if !comment_raw.is_empty() {
        tag.comment = Some(Comment {
            language: "eng".into(),
            text: comment_raw,
        });
    }
    tag
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

fn make_frame(id: &[u8; 4], body: &[u8], version: u8) -> Vec<u8> {
    let mut out = id.to_vec();
    if version >= 4 {
        synchsafe_encode(body.len(), &mut out);
    } else {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    }
    out.push(0); // format flags byte 1 (frame header is 10 bytes for v2.3/v2.4)
    out.push(0); // format flags byte 2
    out.extend_from_slice(body);
    out
}

fn text_frame(id: &[u8; 4], version: u8, s: &str) -> Vec<u8> {
    // UTF-8 for v2.4, UTF-16 with BOM for v2.3 (maximum compatibility)
    let enc = if version >= 4 { 3 } else { 1 };
    let mut body = vec![enc];
    body.extend_from_slice(&encode_text(enc, s));
    make_frame(id, &body, version)
}

/// Build an ID3v2 tag (version 3 or 4) from `tag`.
pub fn build_tag(tag: &Id3Tag) -> Result<Vec<u8>> {
    if tag.version != 3 && tag.version != 4 {
        return Err(Id3Error(
            "only ID3v2.3 and ID3v2.4 can be written".to_string(),
        ));
    }
    let version = tag.version;
    let mut frames: Vec<u8> = Vec::new();

    if let Some(s) = &tag.title {
        frames.extend(text_frame(b"TIT2", version, s));
    }
    if let Some(s) = &tag.artist {
        frames.extend(text_frame(b"TPE1", version, s));
    }
    if let Some(s) = &tag.album {
        frames.extend(text_frame(b"TALB", version, s));
    }
    if let Some(s) = &tag.track {
        frames.extend(text_frame(b"TRCK", version, s));
    }
    if let Some(s) = &tag.genre {
        frames.extend(text_frame(b"TCON", version, s));
    }
    if let Some(s) = &tag.year {
        let id: &[u8; 4] = if version >= 4 { b"TDRC" } else { b"TYER" };
        frames.extend(text_frame(id, version, s));
    }
    if let Some(c) = &tag.comment {
        let enc = if version >= 4 { 3u8 } else { 1 };
        let lang = c.language.as_bytes();
        let mut body = vec![enc];
        body.push(if lang.len() >= 3 { lang[0] } else { b'e' });
        body.push(if lang.len() >= 3 { lang[1] } else { b'n' });
        body.push(if lang.len() >= 3 { lang[2] } else { b'g' });
        // Empty short-language-description, then the comment text.
        match enc {
            1 => body.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x00]), // BOM + NUL
            _ => body.push(0),
        }
        match enc {
            1 => {
                for u in c.text.encode_utf16() {
                    body.extend_from_slice(&u.to_le_bytes());
                }
            }
            _ => body.extend_from_slice(c.text.as_bytes()),
        }
        frames.extend(make_frame(b"COMM", &body, version));
    }
    for pic in &tag.pictures {
        let enc = if version >= 4 { 3u8 } else { 1 };
        let mut body = vec![enc];
        body.extend_from_slice(pic.mime.as_bytes());
        body.push(0); // MIME terminator (always latin-1)
        body.push(pic.pic_type);
        // Description: encoding byte already written; for UTF-16 add a BOM,
        // then the text, then a NUL terminator sized for the encoding.
        match enc {
            1 => {
                body.extend_from_slice(&[0xFF, 0xFE]);
                for u in pic.description.encode_utf16() {
                    body.extend_from_slice(&u.to_le_bytes());
                }
                body.extend_from_slice(&[0x00, 0x00]);
            }
            _ => {
                body.extend_from_slice(pic.description.as_bytes());
                body.push(0);
            }
        }

        body.extend_from_slice(&pic.data);
        frames.extend(make_frame(b"APIC", &body, version));
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"ID3");
    out.push(version);
    out.push(0); // revision
    out.push(0); // flags: no unsynchronisation, no extended header, no footer
    synchsafe_encode(frames.len(), &mut out);
    out.extend_from_slice(&frames);
    Ok(out)
}

/// Produce the new file content: old ID3v2/ID3v1 tags stripped, `tag` written
/// in front of the audio data.
pub fn write_tag(audio: &[u8], tag: &Id3Tag) -> Result<Vec<u8>> {
    let mut out = build_tag(tag)?;
    let audio = strip_id3v2(audio);
    let audio = strip_id3v1(audio);
    out.extend_from_slice(audio);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synchsafe_roundtrip() {
        for v in [0usize, 1, 127, 128, 16383, 131_880, 268_435_455] {
            let mut buf = Vec::new();
            synchsafe_encode(v, &mut buf);
            assert_eq!(buf.len(), 4);
            assert_eq!(synchsafe_decode(&buf), v, "value {}", v);
        }
    }

    #[test]
    fn text_encodings_roundtrip() {
        let s = "Prophesy At 1420 MHz — ÄÖÜ";
        // UTF-16 with BOM (LE)
        let bytes = encode_text(1, s);
        assert_eq!(TextEncoding::from_byte(1).decode(&bytes), s);
        // UTF-8
        let bytes = encode_text(3, s);
        assert_eq!(TextEncoding::from_byte(3).decode(&bytes), s);
        // UTF-16BE without BOM (hand-built)
        let mut be = Vec::new();
        for u in s.encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(TextEncoding::from_byte(2).decode(&be), s);
    }

    fn sample_tag(version: u8) -> Id3Tag {
        Id3Tag {
            version,
            title: Some("Prophesy".into()),
            artist: Some("Test Artist".into()),
            album: Some("Inferno".into()),
            year: Some("2026".into()),
            track: Some("2/12".into()),
            genre: Some("Ambient".into()),
            comment: Some(Comment {
                language: "eng".into(),
                text: "Visit https://example.com".into(),
            }),
            pictures: vec![Picture {
                mime: "image/jpeg".into(),
                pic_type: 3,
                description: "cover".into(),
                data: vec![0xFF, 0xD8, 0xFF, 0x00, 0x42],
            }],
        }
    }

    fn check_roundtrip(version: u8) {
        let bytes = build_tag(&sample_tag(version)).unwrap();
        assert_eq!(&bytes[0..3], b"ID3");
        assert_eq!(bytes[3], version);
        let parsed = parse_tag(&bytes).unwrap().unwrap();
        assert_eq!(parsed.version, version);
        assert_eq!(parsed.title.as_deref(), Some("Prophesy"));
        assert_eq!(parsed.artist.as_deref(), Some("Test Artist"));
        assert_eq!(parsed.album.as_deref(), Some("Inferno"));
        assert_eq!(parsed.year.as_deref(), Some("2026"));
        assert_eq!(parsed.track.as_deref(), Some("2/12"));
        assert_eq!(parsed.genre.as_deref(), Some("Ambient"));
        assert_eq!(
            parsed.comment.as_ref().unwrap().text,
            "Visit https://example.com"
        );
        let pic = &parsed.pictures[0];
        assert_eq!(pic.mime, "image/jpeg");
        assert_eq!(pic.pic_type, 3);
        assert_eq!(pic.description, "cover");
        assert_eq!(pic.data, vec![0xFF, 0xD8, 0xFF, 0x00, 0x42]);
    }

    #[test]
    fn roundtrip_v24() {
        check_roundtrip(4);
    }

    #[test]
    fn roundtrip_v23() {
        check_roundtrip(3);
    }

    #[test]
    fn write_replaces_old_tags_and_keeps_audio() {
        let old = build_tag(&sample_tag(4)).unwrap();
        let audio: &[u8] = b"\xff\xfb\x90\x00some-audio-bytes\xff\xfb\x90\x00";
        let mut file = Vec::new();
        file.extend_from_slice(&old);
        file.extend_from_slice(audio);
        // Append a bogus ID3v1 tail to ensure it gets stripped as well.
        let mut v1 = b"TAG".to_vec();
        v1.extend_from_slice(&[b'x'; 125]);
        file.extend_from_slice(&v1);

        let new_tag = Id3Tag {
            version: 4,
            title: Some("New".into()),
            ..Default::default()
        };
        let out = write_tag(&file, &new_tag).unwrap();
        // Audio preserved at the end.
        assert!(out.ends_with(audio));
        // Exactly one ID3 header (the old one was stripped).
        let count = out.windows(3).filter(|w| *w == b"ID3").count();
        assert_eq!(count, 1);
        let parsed = parse_tag(&out).unwrap().unwrap();
        assert_eq!(parsed.title.as_deref(), Some("New"));
        assert_eq!(parsed.artist, None);
    }

    #[test]
    fn strip_helpers() {
        let data = b"hello world";
        assert_eq!(strip_id3v2(data), data);
        assert_eq!(strip_id3v1(data), data);

        let mut d = build_tag(&sample_tag(4)).unwrap();
        d.extend_from_slice(b"AUDIO");
        assert_eq!(strip_id3v2(&d), b"AUDIO");

        let mut d2 = b"AUDIO".to_vec();
        let mut v1 = b"TAG".to_vec();
        v1.extend_from_slice(&[0; 125]);
        d2.extend_from_slice(&v1);
        assert_eq!(strip_id3v1(&d2), b"AUDIO");
    }

    #[test]
    fn unsynchronise_decode_removes_stuffed_zeros() {
        let encoded = [0xFF, 0x00, 0xE0, 0xFF, 0x00, 0x01];
        assert_eq!(
            unsynchronise_decode(&encoded),
            vec![0xFF, 0xE0, 0xFF, 0x01]
        );
    }

    #[test]
    fn parse_id3v1_tag() {
        let mut d = b"TAG".to_vec();
        let field30 = |v: &[u8], d: &mut Vec<u8>| {
            let mut f = v.to_vec();
            f.resize(30, b' ');
            d.extend_from_slice(&f);
        };
        field30(b"Title", &mut d);
        field30(b"Artist", &mut d);
        field30(b"Album", &mut d);
        d.extend_from_slice(b"2026"); // year (4)
        let mut comment = b"A comment".to_vec();
        comment.resize(28, 0);
        d.extend_from_slice(&comment);
        d.push(0); // ID3v1.1 marker
        d.push(3); // track
        d.push(0); // genre
        assert_eq!(d.len(), 128);

        let tag = parse_tag(&d).unwrap().unwrap();
        assert_eq!(tag.version, 1);
        assert_eq!(tag.title.as_deref(), Some("Title"));
        assert_eq!(tag.artist.as_deref(), Some("Artist"));
        assert_eq!(tag.album.as_deref(), Some("Album"));
        assert_eq!(tag.year.as_deref(), Some("2026"));
        assert_eq!(tag.track.as_deref(), Some("3"));
        assert!(tag.comment.as_ref().unwrap().text.contains("A comment"));
    }

    #[test]
    fn no_tag_returns_none() {
        let data = b"\xff\xfb\x90\x00audio only";
        assert!(parse_tag(data).unwrap().is_none());
    }

    #[test]
    fn build_rejects_v1_and_v2() {
        let tag = Id3Tag {
            version: 1,
            ..Default::default()
        };
        assert!(build_tag(&tag).is_err());
        let tag = Id3Tag {
            version: 2,
            ..Default::default()
        };
        assert!(build_tag(&tag).is_err());
    }

    #[test]
    fn multivalue_frame_joined() {
        // Two artists separated by NUL (ID3v2.4 style, UTF-8)
        let mut body = vec![3u8];
        body.extend_from_slice(b"Artist A\0Artist B");
        assert_eq!(frames::join_frame_values(&body), "Artist A / Artist B");
    }
}

