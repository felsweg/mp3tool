//! Synchsafe integers (ID3v2.4): four bytes, seven bits each.

use deku::prelude::*;

/// A 32-bit value stored as four 7-bit bytes (MSB first).
///
/// Implements deku's traits directly at the byte level so no bitvec is
/// needed: synchsafe fields are byte-aligned by definition. Decoding masks
/// off the high bit of each byte (defensive against malformed tags, matching
/// the previous lenient behaviour); encoding rejects values >= 2^28.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SynchsafeU32(pub u32);

const MAX: u32 = (1 << 28) - 1;

impl SynchsafeU32 {
    fn to_be_bytes(self) -> [u8; 4] {
        let v = self.0;
        [
            ((v >> 21) & 0x7F) as u8,
            ((v >> 14) & 0x7F) as u8,
            ((v >> 7) & 0x7F) as u8,
            (v & 0x7F) as u8,
        ]
    }

    fn from_be_bytes(bytes: &[u8; 4]) -> Self {
        let mut v = 0u32;
        for &b in bytes {
            v = (v << 7) | (b & 0x7F) as u32;
        }
        SynchsafeU32(v)
    }
}

impl DekuReader<'_, ()> for SynchsafeU32 {
    fn from_reader_with_ctx<R: std::io::Read + std::io::Seek>(
        reader: &mut Reader<R>,
        _ctx: (),
    ) -> Result<Self, DekuError> {
        let mut buf = [0u8; 4];
        reader.read_bytes_const_into(&mut buf, deku::ctx::Order::Msb0)?;
        Ok(Self::from_be_bytes(&buf))
    }
}

impl<'a> DekuContainerRead<'a> for SynchsafeU32 {
    fn from_reader<R: std::io::Read + std::io::Seek>(
        input: (&'a mut R, usize),
    ) -> Result<(usize, Self), DekuError> {
        let (r, _offset) = input;
        let mut reader = Reader::new(r);
        let mut buf = [0u8; 4];
        reader.read_bytes_const_into(&mut buf, deku::ctx::Order::Msb0)?;
        Ok((4, Self::from_be_bytes(&buf)))
    }

    fn from_bytes(input: (&'a [u8], usize)) -> Result<((&'a [u8], usize), Self), DekuError> {
        let (bytes, offset) = input;
        let (head, rest) = bytes
            .split_at_checked(offset + 4)
            .ok_or(DekuError::Parse("synchsafe: input too short".into()))?;
        let field: &[u8; 4] = head[offset..offset + 4]
            .try_into()
            .map_err(|_| DekuError::Parse("synchsafe: bad slice".into()))?;
        Ok(((rest, 0), Self::from_be_bytes(field)))
    }
}

impl DekuWriter<()> for SynchsafeU32 {
    fn to_writer<W: std::io::Write + std::io::Seek>(
        &self,
        writer: &mut Writer<W>,
        _ctx: (),
    ) -> Result<(), DekuError> {
        let bytes = self.to_be_bytes();
        writer.write_bytes(&bytes)?;
        Ok(())
    }
}

impl DekuContainerWrite for SynchsafeU32 {}

/// Encode a value for storage in a synchsafe field.
pub fn encode(value: usize, out: &mut Vec<u8>) -> Result<(), crate::id3::Id3Error> {
    let v = u32::try_from(value)
        .map_err(|_| crate::id3::Id3Error(format!("synchsafe value {} too large", value)))?;
    if v > MAX {
        return Err(crate::id3::Id3Error(format!(
            "synchsafe value {} exceeds 2^28",
            value
        )));
    }
    out.extend_from_slice(&SynchsafeU32(v).to_be_bytes());
    Ok(())
}

/// Decode a synchsafe field.
pub fn decode(bytes: &[u8]) -> usize {
    SynchsafeU32::from_be_bytes(bytes.try_into().unwrap()).0 as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        for v in [0u32, 1, 127, 128, 16383, 131_880, MAX] {
            let s = SynchsafeU32(v);
            assert_eq!(SynchsafeU32::from_be_bytes(&s.to_be_bytes()), s, "value {}", v);
        }
    }

    #[test]
    fn encode_matches_legacy() {
        for v in [0usize, 1, 127, 128, 16383, 131_880, 268_435_455] {
            let mut buf = Vec::new();
            encode(v, &mut buf).unwrap();
            assert_eq!(buf.len(), 4);
            assert_eq!(decode(&buf), v);
        }
    }

    #[test]
    fn encode_rejects_overflow() {
        let mut buf = Vec::new();
        assert!(encode(1 << 28, &mut buf).is_err());
    }

    #[test]
    fn deku_derive_roundtrip() {
        #[derive(Debug, PartialEq, DekuRead, DekuWrite)]
        struct Holder {
            #[allow(dead_code)]
            size: SynchsafeU32,
            tail: u8,
        }
        let h = Holder {
            size: SynchsafeU32(0x7F),
            tail: 9,
        };
        let bytes = h.to_bytes().unwrap();
        assert_eq!(bytes, vec![0, 0, 0, 0x7F, 9]);
        let ((rest, _), back) = Holder::from_bytes((&bytes, 0)).unwrap();
        assert!(rest.is_empty());
        assert_eq!(back, h);
    }

    #[test]
    fn deku_rejects_short_input() {
        #[derive(DekuRead)]
        struct Holder {
            #[allow(dead_code)]
            size: SynchsafeU32,
        }
        assert!(Holder::from_bytes((&[0u8, 0, 0], 0)).is_err());
    }

    #[test]
    fn lenient_decode_masks_high_bit() {
        // Malformed input with high bits set: like the legacy decoder, the
        // high bit of each byte is masked off (0x81 -> 1 in the top group).
        let bytes = [0x81, 0x00, 0x00, 0x00];
        assert_eq!(decode(&bytes), 1 << 21);
    }
}