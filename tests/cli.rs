//! End-to-end tests for the mp3tool CLI binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mp3tool")
}

fn run(args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("failed to execute mp3tool")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Create a fake "mp3" file: no tags, just some bytes.
fn make_file(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, content).unwrap();
    p
}

/// A minimal MPEG frame sync + payload used as "audio".
fn fake_audio() -> Vec<u8> {
    let mut v = vec![0xFF, 0xFB, 0x90, 0x00];
    v.extend(std::iter::repeat(0xA5).take(64));
    v
}

#[test]
fn read_file_without_tag() {
    let dir = testdir("read_none");
    let f = make_file(&dir, "untagged.mp3", &fake_audio());
    let out = run(&["read", f.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let s = stdout(&out);
    assert!(s.contains("no ID3 tag found"), "got: {s}");
}

#[test]
fn read_json_without_tag() {
    let dir = testdir("read_json_none");
    let f = make_file(&dir, "untagged.mp3", &fake_audio());
    let out = run(&["read", "--json", f.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = json_of(&out);
    assert_eq!(v["tags"], serde_json::json!([]), "got: {v}");
}

#[test]
fn write_then_read_roundtrip_v24() {
    let dir = testdir("roundtrip_v24");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    let out = run(&[
        "write",
        f.to_str().unwrap(),
        "--title",
        "Prophesy",
        "--artist",
        "Test Artist",
        "--album",
        "Inferno",
        "--year",
        "2026",
        "--track",
        "2/12",
        "--genre",
        "Ambient",
        "--comment",
        "hello world",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let s = stdout(&out);
    assert!(s.contains("wrote ID3v2.4"), "got: {s}");
    assert!(s.contains(".bak"), "backup not mentioned: {s}");

    // Backup exists and equals the original content.
    let backup = dir.join("song.bak");
    assert!(backup.exists(), "backup missing");
    assert_eq!(fs::read(&backup).unwrap(), fake_audio());

    // Read back.
    let out = run(&["read", f.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let s = stdout(&out);
    assert!(s.contains("ID3v2.4"), "got: {s}");
    assert!(s.contains("Prophesy"), "got: {s}");
    assert!(s.contains("Test Artist"), "got: {s}");
    assert!(s.contains("Inferno"), "got: {s}");
    assert!(s.contains("2026"), "got: {s}");
    assert!(s.contains("2/12"), "got: {s}");
    assert!(s.contains("Ambient"), "got: {s}");
    assert!(s.contains("hello world"), "got: {s}");

    // Audio bytes preserved after the tag.
    let data = fs::read(&f).unwrap();
    assert!(data.starts_with(b"ID3"));
    assert!(data.ends_with(&fake_audio()), "audio payload damaged");
}

#[test]
fn write_then_read_roundtrip_v23_and_json() {
    let dir = testdir("roundtrip_v23");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    let out = run(&[
        "write",
        "--version",
        "3",
        f.to_str().unwrap(),
        "--title",
        "Ünicode Tëst — ÄÖÜ",
        "--artist",
        "Artist",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let out = run(&["read", "--json", f.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = json_of(&out);
    assert_eq!(v["version"], "ID3v2.3", "got: {v}");
    assert_eq!(v["title"], "Ünicode Tëst — ÄÖÜ", "unicode lost: {v}");

    // Human output too.
    let out = run(&["read", f.to_str().unwrap()]);
    let s = stdout(&out);
    assert!(s.contains("ID3v2.3"), "got: {s}");
    assert!(s.contains("Ünicode Tëst — ÄÖÜ"), "got: {s}");
}

#[test]
fn write_merges_with_existing_tags() {
    let dir = testdir("merge");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    run(&[
        "write",
        f.to_str().unwrap(),
        "--title",
        "Old Title",
        "--artist",
        "Old Artist",
    ]);
    let out = run(&[
        "write",
        f.to_str().unwrap(),
        "--title",
        "New Title",
        "--no-backup",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let out = run(&["read", "--json", f.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["title"], "New Title", "got: {v}");
    assert_eq!(v["artist"], "Old Artist", "merge lost artist: {v}");
}

#[test]
fn write_fresh_replaces_tags() {
    let dir = testdir("fresh");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    run(&[
        "write",
        f.to_str().unwrap(),
        "--title",
        "Old Title",
        "--artist",
        "Old Artist",
    ]);
    let out = run(&[
        "write",
        "--fresh",
        "--no-backup",
        f.to_str().unwrap(),
        "--title",
        "Only",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let out = run(&["read", "--json", f.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["title"], "Only", "got: {v}");
    assert_eq!(v["artist"], serde_json::Value::Null, "--fresh did not clear: {v}");
}

#[test]
fn write_clear_field() {
    let dir = testdir("clear");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    run(&[
        "write",
        f.to_str().unwrap(),
        "--title",
        "T",
        "--artist",
        "A",
    ]);
    let out = run(&[
        "write",
        "--no-backup",
        f.to_str().unwrap(),
        "--clear",
        "artist",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let out = run(&["read", "--json", f.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["artist"], serde_json::Value::Null, "got: {v}");
    assert_eq!(v["title"], "T", "got: {v}");
}

#[test]
fn write_no_backup_skips_backup_file() {
    let dir = testdir("no_backup");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    let out = run(&[
        "write",
        "--no-backup",
        f.to_str().unwrap(),
        "--title",
        "X",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(!dir.join("song.bak").exists(), "backup created despite --no-backup");
}

#[test]
fn write_custom_backup_name() {
    let dir = testdir("custom_backup");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    let out = run(&[
        "write",
        "--backup-name",
        "{name}.original.mp3",
        f.to_str().unwrap(),
        "--title",
        "X",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(dir.join("song.original.mp3").exists(), "custom backup missing");
}

#[test]
fn write_dry_run_does_not_modify() {
    let dir = testdir("dry_run");
    let f = make_file(&dir, "song.mp3", &fake_audio());
    let before = fs::read(&f).unwrap();

    let out = run(&[
        "write",
        "--dry-run",
        f.to_str().unwrap(),
        "--title",
        "X",
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("dry-run"), "got: {}", stdout(&out));
    assert_eq!(fs::read(&f).unwrap(), before, "file modified despite --dry-run");
    assert!(!dir.join("song.bak").exists());
}

#[test]
fn write_rejects_invalid_version() {
    let dir = testdir("bad_version");
    let f = make_file(&dir, "song.mp3", &fake_audio());
    let out = run(&[
        "write",
        "--version",
        "2",
        f.to_str().unwrap(),
        "--title",
        "X",
    ]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("only tag versions 3"), "got: {}", stderr(&out));
}

#[test]
fn write_missing_file_fails() {
    let out = run(&["write", "/nonexistent/path/song.mp3", "--title", "X"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("cannot read"), "got: {}", stderr(&out));
}

#[test]
fn read_sample_mp3_has_tags() {
    // The repository ships a sample MP3 with an ID3v2.3 tag.
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("sample.mp3");
    if !sample.exists() {
        eprintln!("sample.mp3 not present, skipping");
        return;
    }
    let out = run(&["read", "--json", sample.to_str().unwrap()]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let v = json_of(&out);
    assert_eq!(v["version"], "ID3v2.3", "got: {v}");
    assert!(v["title"].is_string(), "sample title not read: {v}");
    assert!(v["artist"].is_string(), "sample artist not read: {v}");
    let pics = v["pictures"].as_array().expect("pictures array");
    assert_eq!(pics.len(), 1, "sample cover art missing: {v}");
    assert_eq!(pics[0]["mime"], "image/jpeg");
    assert!(pics[0]["size"].as_u64().unwrap() > 10_000);
}

/// Parse the CLI's --json output; panics with the raw output on failure.
fn json_of(output: &Output) -> serde_json::Value {
    let s = stdout(output);
    serde_json::from_str(&s).unwrap_or_else(|e| panic!("invalid JSON ({e}):\n{s}"))
}

fn testdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mp3tool_test_{}", name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
#[test]
fn save_cover_from_sample() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("sample.mp3");
    if !sample.exists() {
        eprintln!("sample.mp3 not present, skipping");
        return;
    }
    let dir = testdir("save_cover");
    let dest = dir.join("cover.jpg");
    let out = run(&[
        "read",
        sample.to_str().unwrap(),
        "--save-cover",
        dest.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let data = fs::read(&dest).unwrap();
    // JPEG magic bytes
    assert_eq!(&data[0..3], &[0xFF, 0xD8, 0xFF], "not a JPEG");
    assert!(data.len() > 10_000, "suspiciously small cover: {}", data.len());
}

#[test]
fn save_cover_without_tag_fails() {
    let dir = testdir("save_cover_none");
    let f = make_file(&dir, "untagged.mp3", &fake_audio());
    let out = run(&[
        "read",
        f.to_str().unwrap(),
        "--save-cover",
        dir.join("cover.jpg").to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("no tag"), "got: {}", stderr(&out));
}

#[test]
fn write_from_json_file() {
    let dir = testdir("json_write");
    let f = make_file(&dir, "song.mp3", &fake_audio());
    let json = dir.join("tags.json");
    fs::write(
        &json,
        r#"{
  "title": "JSON Title",
  "artist": "JSON Artist",
  "album": "JSON Album",
  "year": "2026",
  "track": "7/9",
  "genre": "Techno",
  "comment": { "language": "ger", "text": "Hallo Welt" }
}"#,
    )
    .unwrap();

    let out = run(&[
        "write",
        "--json",
        json.to_str().unwrap(),
        "--no-backup",
        f.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let out = run(&["read", "--json", f.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["title"], "JSON Title");
    assert_eq!(v["artist"], "JSON Artist");
    assert_eq!(v["album"], "JSON Album");
    assert_eq!(v["year"], "2026");
    assert_eq!(v["track"], "7/9");
    assert_eq!(v["genre"], "Techno");
    assert_eq!(v["comment"]["language"], "ger");
    assert_eq!(v["comment"]["text"], "Hallo Welt");
}

#[test]
fn write_json_null_clears_and_flag_overrides() {
    let dir = testdir("json_clear_override");
    let f = make_file(&dir, "song.mp3", &fake_audio());

    // Set title and artist via JSON.
    let j1 = dir.join("set.json");
    fs::write(&j1, r#"{"title": "A", "artist": "B"}"#).unwrap();
    let out = run(&[
        "write",
        "--json",
        j1.to_str().unwrap(),
        "--no-backup",
        f.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    // A flag overrides the JSON value.
    let out = run(&[
        "write",
        "--json",
        j1.to_str().unwrap(),
        "--title",
        "FromFlag",
        "--no-backup",
        f.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let out = run(&["read", "--json", f.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["title"], "FromFlag");
    assert_eq!(v["artist"], "B", "untouched JSON field was lost");

    // null in the JSON clears the field.
    let j2 = dir.join("clear.json");
    fs::write(&j2, r#"{"title": null}"#).unwrap();
    let out = run(&[
        "write",
        "--json",
        j2.to_str().unwrap(),
        "--no-backup",
        f.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let out = run(&["read", "--json", f.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["title"], serde_json::Value::Null, "null did not clear");
    assert_eq!(v["artist"], "B");
}

#[test]
fn write_json_comment_as_plain_string() {
    let dir = testdir("json_comment_string");
    let f = make_file(&dir, "song.mp3", &fake_audio());
    let json = dir.join("tags.json");
    fs::write(&json, r#"{"comment": "plain text"}"#).unwrap();

    let out = run(&[
        "write",
        "--json",
        json.to_str().unwrap(),
        "--no-backup",
        f.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let out = run(&["read", "--json", f.to_str().unwrap()]);
    let v = json_of(&out);
    assert_eq!(v["comment"]["text"], "plain text");
    assert_eq!(v["comment"]["language"], "eng");
}

#[test]
fn write_json_error_renders_sample() {
    let dir = testdir("json_error");
    let f = make_file(&dir, "song.mp3", &fake_audio());
    let bad = dir.join("bad.json");
    fs::write(&bad, r#"{"titel": "typo"}"#).unwrap();

    let out = run(&[
        "write",
        "--json",
        bad.to_str().unwrap(),
        "--no-backup",
        f.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("invalid JSON"), "got: {err}");
    // The sample JSON must be rendered on error.
    assert!(err.contains("\"title\""), "no sample JSON in error: {err}");
    assert!(err.contains("sample"), "no sample marker in error: {err}");
    // The file must be untouched.
    assert_eq!(fs::read(&f).unwrap(), fake_audio());
}

#[test]
fn write_json_unknown_field_rejected() {
    let dir = testdir("json_unknown");
    let f = make_file(&dir, "song.mp3", &fake_audio());
    let bad = dir.join("bad.json");
    fs::write(&bad, r#"{"title": "X", "bogus": 1}"#).unwrap();

    let out = run(&[
        "write",
        "--json",
        bad.to_str().unwrap(),
        "--no-backup",
        f.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("sample"), "got: {}", stderr(&out));
}
