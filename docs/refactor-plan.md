# Refactor Plan: Reusable Components + deku for Binary I/O

Status: Proposal (deku not yet added to Cargo.toml)
Date: 2026-12-06

## Current State

`mp3tool` is a dependency-free ID3 reader/writer. All binary parsing/serialisation
is hand-written in `src/id3.rs` (~600 lines): synchsafe integers, tag headers,
frame headers, per-version frame walks, text encodings (ISO-8859-1, UTF-16 with/without
BOM, UTF-8), COMM/APIC field splitting with code-unit-aligned NUL scanning, and a
fixed-layout ID3v1 block. The CLI layer (`src/main.rs`) additionally duplicates
field access through string-keyed helpers (`set_field_raw`, `apply_json_fields`).

Pain points the refactor targets:

1. Hand-rolled byte indexing everywhere — no single place defines "the wire format".
2. Duplicated terminator/scan logic (`find_text_end` vs `find_text_end_fwd` vs
   `split_text` — three near-identical scanners).
3. Stringly-typed field dispatch in the CLI (`set_field_raw(tag, "title", …)`).
4. Version conditionals (`if version >= 4`) scattered instead of modelled per layout.

## Dependency Boundary (checked before pulling in deku)

`cargo tree` was unavailable in this environment; the graph below was resolved from
the crates.io API for **deku 0.20.3** (latest). Re-verify with `cargo tree -p deku`
before merging.

Default features (`std`, `bits`, `descriptive-errors`) pull 18 crates:

Runtime (compiled into the binary):

| Crate | Pulled in by |
|---|---|
| deku | — |
| no_std_io2 -> memchr | deku |
| bitvec -> funty, radium, tap, wyz | deku `bits` feature |

Build-time only (proc-macro chain):

| Crate | Pulled in by |
|---|---|
| deku_derive | deku |
| darling -> darling_core, darling_macro | deku_derive |
| fnv, ident_case | darling_core |
| proc-macro2, quote, syn 2.x | deku_derive / darling / darling_macro |
| rustversion | deku (cfg detection) |

Not pulled: `log` (non-default `logging` feature).

Using `deku = { version = "0.20", default-features = false, features = ["std"] }`
drops bitvec/funty/radium/tap/wyz (12 crates total). Synchsafe integers are then a
~15-line manual `DekuIO`/`DekuWrite` impl over `[u8; 4]` — recommended, since bit
slicing is the only reason for bitvec and ID3 synchsafe is byte-aligned anyway.

No conflicts with the existing tree: proc-macro2/quote/syn/memchr are already in it
via clap/serde; serde interplay is nil (deku's serde usage is optional/dev only).

MSRV: deku requires Rust 1.82 — fine for edition 2024.

## Target Architecture

```
src/
  lib.rs
  binary/               # reusable, ID3-agnostic binary components
    mod.rs
    synchsafe.rs        # SynchsafeU32 newtype + deku DekuIO/DekuWrite impl
    nul_terminated.rs   # byte-unit & code-unit NUL scanning (one scanner, not three)
    text_encoding.rs    # TextEncoding enum (Latin1/Utf16LeBom/Utf16Be/Utf8):
                        #   decode(&[u8]) -> String, encode(&str) -> Vec<u8>
  id3/                  # ID3 domain layer (uses binary/* and deku structs)
    mod.rs              # public API unchanged: parse_tag, build_tag, write_tag,
                        # strip_id3v2/v1, Id3Tag, Comment, Picture
    header.rs           # deku structs: TagHeaderV2, FrameHeaderV23/V24, Footer
    frames.rs           # FrameBody dispatch (T*/COMM/APIC/PIC), per-version mapping
    v1.rs               # deku struct: Id3v1Tag (fixed 128-byte layout)
  main.rs               # CLI; field access via a Field enum instead of strings
```

### Reusable components (binary/*)

These are format-independent and unit-testable in isolation:

- **SynchsafeU32** — newtype wrapping `u32`; implements deku's `DekuIO`/`DekuWrite`
  (deku supports custom bit-widths only via bitvec, so we implement the byte-level
  trait directly). Replaces `synchsafe_decode`/`synchsafe_encode`. Public functions
  kept as thin wrappers for test compatibility.
- **NulScanner** — single scanner parameterised by unit size (1 or 2 bytes) and an
  optional BOM offset; replaces `find_text_end`, `find_text_end_fwd`, `split_text`.
  Returns `(text_range, rest)` so callers never index manually again.
- **TextEncoding** — enum with `from_byte(u8)`/`to_byte()` plus decode/encode.
  Centralises the four encodings; removes the per-version "enc = 3 if v4 else 1"
  sprinkling (each version's default encoding becomes one method).

### deku structs (id3/*)

Only the *fixed-layout, self-delimiting* parts go through deku:

```rust
#[derive(DekuRead)]
struct TagHeaderV2 { /* magic "ID3", major, revision, flags, SynchsafeU32 size */ }

#[derive(DekuWrite)]
struct FrameHeaderV24 { id: [u8; 4], size: SynchsafeU32, flags1: u8, flags2: u8 }

#[derive(DekuRead, DekuWrite)]
struct Id3v1Tag { /* magic TAG, title[30], …, genre u8 — #[deku(len = "…")] fixed */ }
```

Deliberately **not** modelled with deku derives: frame *bodies*. They are length-
prefixed, heterogeneous, and version-dependent; the clean pattern is: parse a header
struct with deku, then read `frame_size` bytes as an opaque slice into hand-written
body parsers (which use binary/* components). Modelled bodies would require large
enums and buy nothing for unknown-frame pass-through.

ID3v1 gets full deku treatment because it is a flat, fixed layout — the best fit.

### Domain model

`Id3Tag`, `Comment`, `Picture` stay as-is (public API + serde unchanged).
`main.rs` gains a `Field` enum (`Title/Artist/Album/Year/Track/Genre/Comment/Pictures`)
with an accessor pair `get(&Id3Tag)/set_mut(&mut Id3Tag)`; `--clear`, JSON apply and
flag application all iterate over it. Kills `set_field_raw`'s string matching.

## Migration Steps (each step is a separate commit, tests green in between)

1. **Extract binary/text_encoding.rs + binary/nul_terminated.rs** from id3.rs;
   unify the three scanners behind NulScanner; rewire existing call sites.
   No behaviour change; all 31 existing tests must pass untouched.
2. **Add deku dependency** (`default-features = false, features = ["std"]`),
   run `cargo tree` and diff against the boundary table above; abort if drift.
3. **binary/synchsafe.rs**: SynchsafeU32 with DekuIO/DekuWrite; port
   header/frame-size parsing to the deku struct path; keep old functions as
   wrappers until step 5 removes them.
4. **id3/header.rs + id3/v1.rs**: TagHeaderV2, FrameHeader, Id3v1Tag via deku;
   `parse_id3v2_header`, `parse_id3v1` become thin fns over deku reads.
   Footer (v2.4 flag 0x10) gets its own 10-byte struct.
5. **id3/frames.rs**: frame walk driven by FrameHeader structs; per-version body
   parsers using NulScanner/TextEncoding; delete the legacy scan helpers.
6. **main.rs Field enum** refactor; drop `set_field_raw`.
7. **Tests**: keep all existing unit/integration tests as the compatibility
   net; add unit tests for SynchsafeU32 round-trip via deku read/write, and for
   NulScanner edge cases (BOM skip, wide terminator alignment). Update README.

## Risks / Notes

- Synchsafe without bitvec: SynchsafeU32 must reject values with any high bit set
  on input (> 0x0FFFFFFF in the 7-bit encoding) — add an explicit check + error,
  matching current lenient behaviour or tightening it deliberately.
- deku's `DekuRead` on `[u8; N]` fixed arrays works for ID3v1 fields; strings are
  `&[u8]`-decoded afterwards with TextEncoding::Latin1 (no deku string magic).
- Public API of the library (`mp3tool::id3::*`) is kept stable so tests/cli.rs
  and any users are unaffected.
- If the dependency audit above changes (new deku release), re-run the boundary
  check before bumping.