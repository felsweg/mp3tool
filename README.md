# mp3tool

A small Rust CLI to read and write ID3 tags of MP3 files, implemented from
scratch with no third-party tag library. Dependencies: `clap` (CLI),
`deku` (binary layout parsing) and `serde`/`serde_json` (JSON I/O).

Supported formats:

| Direction | Formats |
| --- | --- |
| Read | ID3v2.2, ID3v2.3, ID3v2.4, ID3v1 / ID3v1.1 |
| Write | ID3v2.4 (latest) and ID3v2.3 (previous relevant version) |

## Build

From a checkout:

```sh
cargo build --release
# binary: target/release/mp3tool
```

Or install straight from the crate source without keeping a checkout around:

```sh
cargo install --path .          # from a local clone
cargo install --git <repo-url>  # directly from a git repository
```

Both place the `mp3tool` binary in `~/.cargo/bin` (add that to your `PATH`
if it isn't there yet).

## Usage

### Read tags

```sh
mp3tool read song.mp3                 # human-readable
mp3tool read --json song.mp3          # machine-readable JSON on stdout
mp3tool read song.mp3 --save-cover cover.jpg   # extract the first embedded picture
```

Example:

```
$ mp3tool read sample.mp3
File:      sample.mp3
Tag:       ID3v2.3
Title:     Prophecy At 1420 MHz
Artist:    Example Artist
Album:     Inferno
Year:      2026
Track:     2
Genre:     -
Comment:   [eng] Visit https://example.com
Pictures:  #0 image/jpeg (type 3, 120985 bytes) "cover"
```

### Write tags

```sh
mp3tool write song.mp3 --title "New Title" --artist "Someone"
mp3tool write song.mp3 --version 3 ...        # write ID3v2.3 instead of v2.4
mp3tool write song.mp3 --fresh ...            # start from an empty tag (no merge)
mp3tool write song.mp3 --clear artist ...     # clear a field
mp3tool write song.mp3 --dry-run ...          # show what would be written, touch nothing
```

Fields: `--title`, `--artist`, `--album`, `--year`, `--track` (e.g. `"2/12"`),
`--genre`, `--comment`. `--clear` accepts any field plus `pictures`.

By default the **original file is backed up** before writing
(`song.bak` next to it); use `--no-backup` to skip, or `--backup-name` to
change the pattern (`{name}` is replaced by the file stem).

### Write tags from JSON

```sh
mp3tool write --json tags.json song.mp3
echo '{"title": "X"}' | mp3tool write --json - song.mp3   # stdin
```

```json
{
  "title": "Prophecy At 1420 MHz",
  "artist": "Test Artist",
  "album": "Inferno",
  "year": "2026",
  "track": "2/12",
  "genre": "Ambient",
  "comment": { "language": "eng", "text": "hello" }
}
```

- Omitted fields leave existing tag values untouched (merge semantics).
- A field set to `null` clears it.
- Command-line flags override the JSON values.
- `comment` accepts an object (`language` optional, defaults to `eng`) or a plain string.
- Unknown keys are rejected; on any JSON error a sample document is printed.

Tag version and merge behaviour come from `--version` / `--fresh`, not from the JSON.

## Implementation

```
src/
  lib.rs              — library root
  binary/             — reusable, format-independent binary components
    synchsafe.rs      — SynchsafeU32 with deku DekuRead/DekuWrite impls
    nul_terminated.rs — single NUL/wide-NUL field scanner (BOM-aware)
    text_encoding.rs  — TextEncoding enum: the four ID3 text encodings
  id3/                — ID3 domain layer
    (id3.rs)          — public API: parse_tag, build_tag, write_tag, strips
    header.rs         — deku structs: tag header/footer, frame headers, ID3v1
    frames.rs         — frame body parsers (T*/COMM/APIC/PIC)
  main.rs             — CLI (clap), JSON I/O (serde_json), Field enum
tests/
  cli.rs              — end-to-end tests spawning the built binary
```

Binary layout parsing uses [`deku`](https://crates.io/crates/deku) (std only,
no bitvec): fixed-layout records (ID3v2 header/footer, frame headers, the
complete ID3v1 block, synchsafe integers) are deku derive structs or manual
byte-level trait impls. Frame *bodies* stay hand-parsed from opaque,
length-prefixed slices through the reusable components in `binary/`.

### Binary components (`src/binary/`)

- **SynchsafeU32**: 7-bit-per-byte integer implementing deku's reader/writer
  traits at byte level; rejects values >= 2^28 on encode, masks high bits on
  decode (lenient, like most players).
- **NulScanner** (`find_field_end`): one scanner for single- and double-byte
  NUL terminators with optional BOM skip; replaces three near-duplicate
  scanners that used to live in the ID3 layer.
- **TextEncoding**: ISO-8859-1, UTF-16 with BOM, UTF-16BE, UTF-8 — decode,
  encode and BOM detection in one place.

### ID3 layer (`src/id3/`)

- **Header parsing** (`header.rs`, deku): synchsafe tag size incl. optional
  v2.4 footer, magic asserted via deku attributes, per-version frame headers
  (v2.2: 3+3 bytes; v2.3/v2.4: 4+4 bytes + two flag bytes).
- **Frame walking**: header structs parsed with deku, then each body read as
  an opaque slice; unsynchronisation decoding (v2.4 flag 0x80) and extended
  header skip applied before the walk. Frame IDs validated as uppercase
  letters plus digits (`TIT2`, `APIC`, ...).
- **Frame bodies** (`frames.rs`): all four text encodings decoded via
  `TextEncoding`; multi-valued (NUL-separated) content joined for display.
  COMM/APIC description terminators are found by the code-unit-aligned
  scanner, so a character's high byte (e.g. the `00` in UTF-16 `r`) cannot be
  mistaken for a terminator. Writing uses UTF-8 for v2.4 and UTF-16-with-BOM
  for v2.3 for maximum player compatibility.
- **ID3v1/v1.1** (`header.rs`, deku): fixed 128-byte layout including the
  track-in-comment variant.
- **Writing** (`build_tag` / `write_tag`): old v2 *and* trailing v1 tags are
  stripped, the audio bytes are preserved verbatim, and the new tag is placed
  in front. The CLI additionally writes via a temp file and rename to avoid
  partial writes.

### CLI layer (`src/main.rs`)

- `clap` derive API: `read` / `write` subcommands.
- `read --json` renders the tag with `serde_json` (pretty-printed); picture
  data is reported by size, never inlined.
- `read --save-cover PATH` dumps the first APIC/PIC frame; the notice goes to
  stderr so stdout stays pure JSON.
- `write` merges with the existing tag unless `--fresh`; field precedence is
  JSON < flags; a `Field` enum (not string keys) drives flag/JSON/clear
  dispatch; backup, `--dry-run` and atomic replace as described above.
- Errors exit non-zero with a message on stderr (exit code 1).

### Tests

- 38 unit tests: component tests (synchsafe round-trips incl. deku derive
  integration, all text encodings, NUL scanner edge cases), header struct
  tests (v2 header/footer/frame headers/ID3v1 via deku), frame body tests
  (APIC UTF-16 terminator case, COMM, multi-value), plus v2.3/v2.4 full
  round-trips, tag replacement with audio preservation, strip helpers,
  unsynchronisation and invalid-version rejection.
- 20 integration tests in `tests/cli.rs` spawning the real binary: read/write
  round-trips for both tag versions, JSON output and input (incl. null-clear,
  flag override, comment variants, error sample rendering), merge vs. fresh,
  backup creation/name/skip, dry-run immutability, cover extraction from the
  shipped `sample.mp3`, and error paths.

Run everything with:

```sh
cargo test
```

## License

MIT or Apache-2.0, at your option.