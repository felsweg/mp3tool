//! Reusable, format-independent binary components.
//!
//! These modules contain no ID3 knowledge; they are used by the `id3` layer
//! (and could serve other binary formats).

pub mod nul_terminated;
pub mod synchsafe;
pub mod text_encoding;