use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use mp3tool::id3::{self, Comment, Id3Tag};

#[derive(Parser)]
#[command(
    name = "mp3tool",
    version,
    about = "Read and write MP3 ID3 tags (ID3v1 / ID3v2.2 / ID3v2.3 / ID3v2.4)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read and display the ID3 tag of an MP3 file
    Read {
        /// Path to the MP3 file
        file: PathBuf,
        /// Print machine-readable JSON output
        #[arg(long)]
        json: bool,
        /// Save the first embedded picture (cover art) to this file
        #[arg(long, value_name = "PATH")]
        save_cover: Option<PathBuf>,
    },
    /// Write ID3 tags to an MP3 file
    Write {
        /// Path to the MP3 file
        file: PathBuf,
        /// Title
        #[arg(long)]
        title: Option<String>,
        /// Artist
        #[arg(long)]
        artist: Option<String>,
        /// Album
        #[arg(long)]
        album: Option<String>,
        /// Year / recording date
        #[arg(long)]
        year: Option<String>,
        /// Track number, e.g. "2" or "2/12"
        #[arg(long)]
        track: Option<String>,
        /// Genre
        #[arg(long)]
        genre: Option<String>,
        /// Comment text
        #[arg(long)]
        comment: Option<String>,
        /// Read tag fields from a JSON file or from "-" for stdin instead of flags
        #[arg(long, value_name = "JSON|PATH|-")]
        json: Option<String>,
        /// Clear a field instead of setting it (repeatable)
        #[arg(long, value_enum)]
        clear: Vec<ClearField>,
        /// Tag version to write: 4 (ID3v2.4, default) or 3 (ID3v2.3)
        #[arg(long, default_value_t = 4)]
        version: u8,
        /// Start from an empty tag instead of merging with existing tags
        #[arg(long)]
        fresh: bool,
        /// Write a backup of the original file before modifying it (default: on)
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        backup: bool,
        /// Do not write a backup of the original file
        #[arg(long)]
        no_backup: bool,
        /// Backup file name pattern; {name} is replaced by the file stem
        #[arg(long, default_value = "{name}.bak")]
        backup_name: String,
        /// Do not modify the file, just show what would be written
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(clap::ValueEnum, Clone, Copy)]
enum ClearField {
    Title,
    Artist,
    Album,
    Year,
    Track,
    Genre,
    Comment,
    Pictures,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<(), String> {
    match &cli.command {
        Command::Read {
            file,
            json,
            save_cover,
        } => cmd_read(file, *json, save_cover.as_deref()),
        Command::Write { .. } => cmd_write(cli),
    }
}

fn read_tag(file: &Path) -> Result<Option<Id3Tag>, String> {
    let data = fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    id3::parse_tag(&data).map_err(|e| format!("{}: {e}", file.display()))
}

fn cmd_read(file: &Path, json: bool, save_cover: Option<&Path>) -> Result<(), String> {
    match read_tag(file)? {
        None => {
            if let Some(dest) = save_cover {
                return Err(format!(
                    "no tag in {}, cannot save cover art to {}",
                    file.display(),
                    dest.display()
                ));
            }
            if json {
                let value = serde_json::json!({ "file": file.display().to_string(), "tags": [] });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
                );
            } else {
                println!("{}: no ID3 tag found", file.display());
            }
            Ok(())
        }
        Some(tag) => {
            if json {
                print_json(file, &tag)?;
            } else {
                print_human(file, &tag);
            }
            if let Some(dest) = save_cover {
                match tag.pictures.first() {
                    None => {
                        return Err(format!(
                            "no cover art embedded in {}",
                            file.display()
                        ))
                    }
                    Some(pic) => {
                        fs::write(dest, &pic.data)
                            .map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
                        eprintln!(
                            "saved {} bytes of cover art ({}) to {}",
                            pic.data.len(),
                            pic.mime,
                            dest.display()
                        );
                    }
                }
            }
            Ok(())
        }
    }
}

fn print_human(file: &Path, tag: &Id3Tag) {
    println!("File:      {}", file.display());
    match tag.version {
        1 => println!("Tag:       ID3v1"),
        v => println!("Tag:       ID3v2.{}", v),
    }
    let field = |name: &str, v: &Option<String>| match v {
        Some(s) => println!("{name:<11}{s}"),
        None => println!("{name:<11}-"),
    };
    field("Title:", &tag.title);
    field("Artist:", &tag.artist);
    field("Album:", &tag.album);
    field("Year:", &tag.year);
    field("Track:", &tag.track);
    field("Genre:", &tag.genre);
    match &tag.comment {
        Some(c) => println!("{:<11}[{}] {}", "Comment:", c.language, c.text),
        None => println!("{:<11}-", "Comment:"),
    }
    if tag.pictures.is_empty() {
        println!("{:<11}-", "Pictures:");
    } else {
        for (i, p) in tag.pictures.iter().enumerate() {
            println!(
                "{:<11}#{i} {} (type {}, {} bytes){}",
                "Pictures:",
                p.mime,
                p.pic_type,
                p.data.len(),
                if p.description.is_empty() {
                    String::new()
                } else {
                    format!(" \"{}\"", p.description)
                }
            );
        }
    }
}

/// The JSON shape of a tag: file, detected tag version, scalar fields,
/// comment and pictures (picture data reported by size, never inlined).
#[derive(serde::Serialize)]
struct TagJson<'a> {
    file: String,
    version: String,
    title: Option<&'a str>,
    artist: Option<&'a str>,
    album: Option<&'a str>,
    year: Option<&'a str>,
    track: Option<&'a str>,
    genre: Option<&'a str>,
    comment: Option<CommentJson<'a>>,
    pictures: Vec<PictureJson>,
}

#[derive(serde::Serialize)]
struct CommentJson<'a> {
    language: &'a str,
    text: &'a str,
}

#[derive(serde::Serialize)]
struct PictureJson {
    mime: String,
    pic_type: u8,
    size: usize,
    description: String,
}

fn tag_json<'a>(file: &Path, tag: &'a Id3Tag) -> TagJson<'a> {
    TagJson {
        file: file.display().to_string(),
        version: match tag.version {
            1 => "ID3v1".to_string(),
            v => format!("ID3v2.{v}"),
        },
        title: tag.title.as_deref(),
        artist: tag.artist.as_deref(),
        album: tag.album.as_deref(),
        year: tag.year.as_deref(),
        track: tag.track.as_deref(),
        genre: tag.genre.as_deref(),
        comment: tag
            .comment
            .as_ref()
            .map(|c| CommentJson {
                language: &c.language,
                text: &c.text,
            }),
        pictures: tag
            .pictures
            .iter()
            .map(|p| PictureJson {
                mime: p.mime.clone(),
                pic_type: p.pic_type,
                size: p.data.len(),
                description: p.description.clone(),
            })
            .collect(),
    }
}

fn print_json(file: &Path, tag: &Id3Tag) -> Result<(), String> {
    let value = serde_json::to_value(tag_json(file, tag))
        .map_err(|e| format!("json encoding failed: {e}"))?;
    println!(
        "{}",
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
    );
    Ok(())
}

/// The JSON shape accepted by `write --json` (same field names as the read
/// output). Omitted fields are left untouched; a field set to null clears it.
/// Tag version and merge behaviour come from --version and --fresh.
const WRITE_JSON_SAMPLE: &str = r##"{
  "title": "Prophecy At 1420 MHz",
  "artist": "Test Artist",
  "album": "Inferno",
  "year": "2026",
  "track": "2/12",
  "genre": "Ambient",
  "comment": { "language": "eng", "text": "hello" }
}"##;

/// Fields of the `write --json` input. Unknown keys are rejected so typos do
/// not pass silently. `comment` accepts an object or a plain string.
/// Outer Option: key absent from the JSON (leave the field untouched).
/// Inner Option: key present with null (clear the field).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteJson {
    #[serde(default)]
    title: OptField,
    #[serde(default)]
    artist: OptField,
    #[serde(default)]
    album: OptField,
    #[serde(default)]
    year: OptField,
    #[serde(default)]
    track: OptField,
    #[serde(default)]
    genre: OptField,
    comment: Option<CommentInput>,
}

/// A text field of the JSON input. The custom Deserialize maps JSON null to
/// `Some(None)` (clear the field); a bare `Option<Option<String>>` would let
/// serde skip null-valued keys entirely, indistinguishable from absent keys.
#[derive(Debug, Default)]
struct OptField(Option<Option<String>>);

impl<'de> serde::Deserialize<'de> for OptField {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct FieldVisitor;
        impl serde::de::Visitor<'_> for FieldVisitor {
            type Value = OptField;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a string or null")
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<OptField, E> {
                Ok(OptField(Some(None)))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<OptField, E> {
                Ok(OptField(Some(None)))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<OptField, E> {
                Ok(OptField(Some(Some(v.to_owned()))))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<OptField, E> {
                Ok(OptField(Some(Some(v))))
            }
        }
        deserializer.deserialize_any(FieldVisitor)
    }
}

/// A string field: absent (not in the JSON) leaves it as is; null clears it.
/// A JSON string field. The wrapper keeps "key absent" (field untouched) and
/// "key present with null" (field cleared) apart; a bare Option<String> would
/// let serde collapse both into None.
#[derive(Debug, serde::Deserialize)]
#[serde(untagged)]
enum CommentInput {
    Text(String),
    Full {
        #[serde(default = "default_language")]
        language: String,
        text: String,
    },
}

fn default_language() -> String {
    "eng".into()
}

/// Read the JSON input from a path or from stdin ("-").
fn read_write_json(source: &str) -> Result<WriteJson, String> {
    let raw = if source == "-" {
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        buf
    } else {
        fs::read_to_string(source).map_err(|e| format!("cannot read {source}: {e}"))?
    };
    serde_json::from_str(&raw).map_err(|e| format!("invalid JSON in {source}: {e}\n\nsample:\n{WRITE_JSON_SAMPLE}"))
}

fn cmd_write(cli: &Cli) -> Result<(), String> {
    let (
        file,
        title,
        artist,
        album,
        year,
        track,
        genre,
        comment,
        json,
        clear,
        version,
        fresh,
        backup,
        no_backup,
        backup_name,
        dry_run,
    ) = match &cli.command {
        Command::Write {
            file,
            title,
            artist,
            album,
            year,
            track,
            genre,
            comment,
            json,
            clear,
            version,
            fresh,
            backup,
            no_backup,
            backup_name,
            dry_run,
        } => (
            file, title, artist, album, year, track, genre, comment, json, clear, version, fresh,
            backup, no_backup, backup_name, dry_run,
        ),
        Command::Read { .. } => return Err("internal: expected write command".into()),
    };

    if *version != 3 && *version != 4 {
        return Err("only tag versions 3 (ID3v2.3) and 4 (ID3v2.4) can be written".into());
    }

    let data = fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;

    // Merge with the existing tag unless --fresh was given.
    let mut tag = if *fresh {
        Id3Tag::default()
    } else {
        id3::parse_tag(&data)
            .map_err(|e| format!("{}: {e}", file.display()))?
            .unwrap_or_default()
    };
    tag.version = *version;

    // JSON input (if given) supplies field values; flags override it.
    // Tag version and fresh/merge behaviour stay with the --version/--fresh flags.
    if let Some(source) = json {
        let input = read_write_json(source)?;
        apply_json_fields(&mut tag, &input);
    }

    set_field(&mut tag, Field::Title, title);
    set_field(&mut tag, Field::Artist, artist);
    set_field(&mut tag, Field::Album, album);
    set_field(&mut tag, Field::Year, year);
    set_field(&mut tag, Field::Track, track);
    set_field(&mut tag, Field::Genre, genre);
    if let Some(text) = comment {
        tag.comment = Some(Comment {
            language: "eng".into(),
            text: text.clone(),
        });
    }

    for f in clear {
        match f {
            ClearField::Title => tag.title = None,
            ClearField::Artist => tag.artist = None,
            ClearField::Album => tag.album = None,
            ClearField::Year => tag.year = None,
            ClearField::Track => tag.track = None,
            ClearField::Genre => tag.genre = None,
            ClearField::Comment => tag.comment = None,
            ClearField::Pictures => tag.pictures.clear(),
        }
    }

    let out = id3::write_tag(&data, &tag).map_err(|e| e.to_string())?;

    if *dry_run {
        println!(
            "dry-run: would write ID3v2.{version} tag ({} bytes) to {}",
            out.len(),
            file.display()
        );
        return Ok(());
    }

    if *backup && !*no_backup {
        let pattern = backup_name.replace("{name}", &file_name_stem(file));
        let bpath = backup_path(file, &pattern);
        fs::write(&bpath, &data)
            .map_err(|e| format!("cannot write backup {}: {e}", bpath.display()))?;
        println!("backup written to {}", bpath.display());
    }

    // Write via temp file + rename to avoid partial writes.
    let tmp = file.with_extension("mp3tmp");
    fs::write(&tmp, &out).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, file).map_err(|e| format!("cannot replace {}: {e}", file.display()))?;

    println!(
        "wrote ID3v2.{version} tag to {} ({} bytes)",
        file.display(),
        out.len()
    );
    Ok(())
}

/// A text field of a tag, shared by flag application, JSON input and --clear.
enum Field {
    Title,
    Artist,
    Album,
    Year,
    Track,
    Genre,
}

impl Field {
    fn set(&self, tag: &mut Id3Tag, value: Option<String>) {
        match self {
            Field::Title => tag.title = value,
            Field::Artist => tag.artist = value,
            Field::Album => tag.album = value,
            Field::Year => tag.year = value,
            Field::Track => tag.track = value,
            Field::Genre => tag.genre = value,
        }
    }
}

/// Apply the `write --json` input to a tag. A key present with null clears
/// the field; a key absent leaves it as it is (merge semantics).
fn apply_json_fields(tag: &mut Id3Tag, input: &WriteJson) {
    // A key absent from the JSON leaves the field as it is; a key present with
    // null clears it.
    for (field, value) in [
        (Field::Title, &input.title),
        (Field::Artist, &input.artist),
        (Field::Album, &input.album),
        (Field::Year, &input.year),
        (Field::Track, &input.track),
        (Field::Genre, &input.genre),
    ] {
        if let Some(v) = &value.0 {
            field.set(tag, v.clone());
        }
    }
    if let Some(c) = &input.comment {
        tag.comment = match c {
            CommentInput::Text(text) => Some(Comment {
                language: "eng".into(),
                text: text.clone(),
            }),
            CommentInput::Full { language, text } => Some(Comment {
                language: language.clone(),
                text: text.clone(),
            }),
        };
    }
}

/// Set a text field from a command-line flag. `None` means the flag was not
/// given and leaves the field untouched (JSON or existing tag values stand).
fn set_field(tag: &mut Id3Tag, field: Field, value: &Option<String>) {
    if let Some(v) = value {
        field.set(tag, Some(v.clone()));
    }
}

fn file_name_stem(file: &Path) -> String {
    file.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup".into())
}

fn backup_path(file: &Path, pattern: &str) -> PathBuf {
    let p = Path::new(pattern);
    if p.parent().map(|x| !x.as_os_str().is_empty()).unwrap_or(false) {
        p.to_path_buf()
    } else {
        file.with_file_name(pattern)
    }
}
