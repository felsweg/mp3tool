//! deku structs for the fixed-layout parts of an ID3 tag: the v2 header,
//! footer and frame headers, plus the complete ID3v1 block.

use deku::prelude::*;

use crate::binary::synchsafe::SynchsafeU32;

// ---------------------------------------------------------------------------
// ID3v2 header / footer
// ---------------------------------------------------------------------------

/// The 10-byte ID3v2 tag header. `size` is synchsafe and covers the frames
/// (plus an optional footer for v2.4 when the footer flag is set).
#[derive(Debug, Clone, PartialEq, Eq, DekuRead)]
pub struct TagHeaderV2 {
    #[deku(assert = "*magic == [b'I', b'D', b'3']")]
    pub magic: [u8; 3],
    pub major: u8,
    pub revision: u8,
    pub flags: u8,
    pub size: SynchsafeU32,
}

impl TagHeaderV2 {
    /// Flag bits (header byte 5).
    pub const FLAG_UNSYNC: u8 = 0x80;
    pub const FLAG_EXTENDED: u8 = 0x40;
    pub const FLAG_FOOTER: u8 = 0x10;

    pub const HEADER_LEN: usize = 10;

    /// Total tag length in bytes (header + frames + optional footer).
    pub fn total_len(&self) -> usize {
        let mut len = Self::HEADER_LEN + self.size.0 as usize;
        if self.major >= 4 && (self.flags & Self::FLAG_FOOTER) != 0 {
            len += Self::HEADER_LEN;
        }
        len
    }

    pub fn has_footer(&self) -> bool {
        self.major >= 4 && (self.flags & Self::FLAG_FOOTER) != 0
    }

    pub fn has_extended_header(&self) -> bool {
        (self.flags & Self::FLAG_EXTENDED) != 0
    }

    pub fn is_unsynchronised(&self) -> bool {
        self.major >= 4 && (self.flags & Self::FLAG_UNSYNC) != 0
    }
}

/// The 10-byte ID3v2.4 footer: same shape as the header but with the magic
/// "3DI" and no synchsafe size field of its own (the header's size covers it).
#[derive(Debug, Clone, PartialEq, Eq, DekuRead)]
pub struct TagFooterV24 {
    #[deku(assert = "*magic == [b'3', b'D', b'I']")]
    pub magic: [u8; 3],
    pub major: u8,
    pub revision: u8,
    pub flags: u8,
}

// ---------------------------------------------------------------------------
// Frame headers
// ---------------------------------------------------------------------------

/// v2.3 frame header: 4-byte ID, 4-byte big-endian size, two flag bytes.
#[derive(Debug, Clone, PartialEq, Eq, DekuRead)]
#[deku(endian = "big")]
pub struct FrameHeaderV23 {
    pub id: [u8; 4],
    pub size: u32,
    pub flags1: u8,
    pub flags2: u8,
}

impl FrameHeaderV23 {
    pub const HEADER_LEN: usize = 10;
}

/// v2.2 frame header: 3-byte ID, 3-byte size (no flag bytes).
#[derive(Debug, Clone, PartialEq, Eq, DekuRead)]
pub struct FrameHeaderV22 {
    pub id: [u8; 3],
    pub size: [u8; 3],
}

impl FrameHeaderV22 {
    pub const HEADER_LEN: usize = 6;

    pub fn size(&self) -> usize {
        ((self.size[0] as usize) << 16) | ((self.size[1] as usize) << 8) | self.size[2] as usize
    }
}

/// v2.4 frame header: 4-byte ID, synchsafe size, two flag bytes.
#[derive(Debug, Clone, PartialEq, Eq, DekuRead)]
pub struct FrameHeaderV24 {
    pub id: [u8; 4],
    pub size: SynchsafeU32,
    pub flags1: u8,
    pub flags2: u8,
}

impl FrameHeaderV24 {
    pub const HEADER_LEN: usize = 10;
}

// ---------------------------------------------------------------------------
// ID3v1 / v1.1 (fixed 128-byte block)
// ---------------------------------------------------------------------------

/// The trailing 128-byte ID3v1 tag. Fields are ISO-8859-1, NUL-padded.
#[derive(Debug, Clone, PartialEq, Eq, DekuRead)]
pub struct Id3v1Tag {
    #[deku(assert = "*magic == [b'T', b'A', b'G']")]
    pub magic: [u8; 3],
    pub title: [u8; 30],
    pub artist: [u8; 30],
    pub album: [u8; 30],
    pub year: [u8; 4],
    pub comment: [u8; 28],
    /// ID3v1.1 marker byte (0 when the track variant is not used).
    pub zero: u8,
    /// ID3v1.1 track number.
    pub track: u8,
    pub genre: u8,
}

pub const ID3V1_LEN: usize = 128;

#[cfg(test)]
mod tests {
    use super::*;

    fn v2_header_bytes() -> Vec<u8> {
        let mut b = b"ID3".to_vec();
        b.push(4); // major
        b.push(0); // revision
        b.push(0); // flags
        b.extend_from_slice(&[0, 0, 0x02, 0x04]); // synchsafe 260
        b
    }

    #[test]
    fn parse_tag_header() {
        let bytes = v2_header_bytes();
        let ((rest, _), hdr) = TagHeaderV2::from_bytes((&bytes, 0)).unwrap();
        assert_eq!(hdr.major, 4);
        assert_eq!(hdr.size.0, 260);
        assert_eq!(hdr.total_len(), 10 + 260);
        assert!(!hdr.has_footer());
        assert!(rest.is_empty());
    }

    #[test]
    fn footer_flag_adds_ten_bytes() {
        let mut bytes = v2_header_bytes();
        bytes[5] = TagHeaderV2::FLAG_FOOTER;
        let ((_, _), hdr) = TagHeaderV2::from_bytes((&bytes, 0)).unwrap();
        assert!(hdr.has_footer());
        assert_eq!(hdr.total_len(), 10 + 260 + 10);
    }

    #[test]
    fn wrong_magic_rejected() {
        let mut bytes = v2_header_bytes();
        bytes[0] = b'X';
        assert!(TagHeaderV2::from_bytes((&bytes, 0)).is_err());
    }

    #[test]
    fn parse_footer() {
        let bytes = b"3DI\x04\x00\x00".to_vec();
        let ((_, _), f) = TagFooterV24::from_bytes((&bytes, 0)).unwrap();
        assert_eq!(f.major, 4);
    }

    #[test]
    fn parse_frame_headers() {
        let mut b = b"TIT2".to_vec();
        b.extend_from_slice(&0x12u32.to_be_bytes());
        b.extend_from_slice(&[0, 0]);
        let ((_, _), h) = FrameHeaderV23::from_bytes((&b, 0)).unwrap();
        assert_eq!(&h.id, b"TIT2");
        assert_eq!(h.size as usize, 0x12);

        let b2 = vec![b'T', b'I', b'T', 0, 0, 0x0A];
        let ((_, _), h2) = FrameHeaderV22::from_bytes((&b2, 0)).unwrap();
        assert_eq!(h2.size(), 10);

        let mut b3 = b"TDRC".to_vec();
        b3.extend_from_slice(&[0, 0, 0x01, 0x04]); // synchsafe 132
        b3.extend_from_slice(&[0, 0]);
        let ((_, _), h3) = FrameHeaderV24::from_bytes((&b3, 0)).unwrap();
        assert_eq!(h3.size.0, 132);
    }

    #[test]
    fn parse_id3v1_block() {
        let mut d = b"TAG".to_vec();
        d.extend_from_slice(&[b'T'; 30]); // title
        d.extend_from_slice(&[b'A'; 30]); // artist
        d.extend_from_slice(&[b'l'; 30]); // album
        d.extend_from_slice(b"2026"); // year
        let mut comment = b"x".to_vec();
        comment.resize(28, 0);
        d.extend_from_slice(&comment);
        d.push(0); // zero (v1.1 marker)
        d.push(3); // track
        d.push(0); // genre
        assert_eq!(d.len(), ID3V1_LEN);

        let ((_, _), t) = Id3v1Tag::from_bytes((&d, 0)).unwrap();
        assert_eq!(&t.title, &[b'T'; 30]);
        assert_eq!(t.year, *b"2026");
        assert_eq!(t.track, 3);
    }

    #[test]
    fn id3v1_wrong_magic_rejected() {
        let d = vec![0u8; ID3V1_LEN];
        assert!(Id3v1Tag::from_bytes((&d, 0)).is_err());
    }
}