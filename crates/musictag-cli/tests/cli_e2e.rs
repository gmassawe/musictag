//! End-to-end tests invoking the compiled `musictag` CLI binary on synthetic audio files.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

fn make_flac(path: &Path) {
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.2",
            "-ar",
            "44100",
            "-ac",
            "2",
            "-c:a",
            "flac",
        ])
        .arg(path)
        .status()
        .expect("ffmpeg installed");
    assert!(status.success());
}

fn musictag_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_musictag"))
}

#[test]
fn cli_tag_export_import_rename_and_formats_end_to_end() {
    let dir = tempdir().expect("tempdir");
    let track1 = dir.path().join("01 - first.flac");
    let track2 = dir.path().join("02 - second.flac");
    make_flac(&track1);
    make_flac(&track2);

    // 1. `musictag formats`
    let formats_out = musictag_bin().arg("formats").output().expect("formats");
    assert!(formats_out.status.success());
    let formats_str = String::from_utf8_lossy(&formats_out.stdout);
    assert!(formats_str.contains("FLAC"));
    assert!(formats_str.contains("MP3"));

    // 2. `musictag fill` from filename
    let fill_out = musictag_bin()
        .args(["fill"])
        .arg(dir.path())
        .args(["--pattern", "%n - %t", "--overwrite"])
        .output()
        .expect("fill");
    assert!(fill_out.status.success(), "{fill_out:?}");

    // 3. `musictag tag` batch artist & album
    let tag_out = musictag_bin()
        .args(["tag"])
        .arg(dir.path())
        .args([
            "--artist",
            "The Signals",
            "--album",
            "Northern Lights",
            "--date",
            "2026",
        ])
        .output()
        .expect("tag");
    assert!(tag_out.status.success(), "{tag_out:?}");

    // 4. `musictag export` to CSV + mutate + `musictag import`
    let csv_path = dir.path().join("export.csv");
    let export_out = musictag_bin()
        .args(["export"])
        .arg(dir.path())
        .args(["--format", "csv", "--output"])
        .arg(&csv_path)
        .output()
        .expect("export csv");
    assert!(export_out.status.success(), "{export_out:?}");
    let csv_body = std::fs::read_to_string(&csv_path).expect("read csv");
    assert!(csv_body.contains("The Signals"));
    let edited_csv = csv_body.replace("Northern Lights", "After Hours");
    std::fs::write(&csv_path, edited_csv).expect("write edited csv");

    let import_out = musictag_bin()
        .args(["import"])
        .arg(dir.path())
        .args(["--input"])
        .arg(&csv_path)
        .output()
        .expect("import csv");
    assert!(import_out.status.success(), "{import_out:?}");

    // 5. `musictag inspect --json` confirms imported album persisted on disk
    let inspect_out = musictag_bin()
        .args(["inspect"])
        .arg(dir.path())
        .arg("--json")
        .output()
        .expect("inspect json");
    assert!(inspect_out.status.success());
    let inspect_json = String::from_utf8_lossy(&inspect_out.stdout);
    assert!(inspect_json.contains("After Hours"));

    // 6. `musictag rename` renames files cleanly from tags
    let rename_out = musictag_bin()
        .args(["rename"])
        .arg(dir.path())
        .args(["--pattern", "{track} - {artist} - {title}"])
        .output()
        .expect("rename");
    assert!(rename_out.status.success(), "{rename_out:?}");
    assert!(dir.path().join("01 - The Signals - first.flac").exists());
    assert!(dir.path().join("02 - The Signals - second.flac").exists());
}
