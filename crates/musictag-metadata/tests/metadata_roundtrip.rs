//! End-to-end multi-format metadata round-trip, audio-payload integrity,
//! unknown-field preservation, and file-safety integration tests.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::{DynamicImage, ImageFormat as ImgFormat, RgbImage};
use lofty::config::WriteOptions as LoftyWriteOptions;
use lofty::file::{AudioFile as LoftyAudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::ItemKey;
use musictag_core::{
    Artwork, ArtworkType, AudioFormat, CoreError, CustomField, DiscNumber, FileId, Id3v2Version,
    ImageFormat, MetadataReader, MetadataWriter, MusicBrainzIds, ReleaseDate, TrackMetadata,
    TrackNumber, WriteOptions,
};
use musictag_metadata::LoftyMetadataEngine;
use sha2::{Digest, Sha256};
use tempfile::tempdir;

/// Returns the output of `ffmpeg -hide_banner -encoders` so tests can pick
/// built-in fallbacks when a platform's `ffmpeg` build omits external libraries
/// (for example Homebrew's default macOS `ffmpeg` omitting `libvorbis`/`libspeex`).
fn ffmpeg_encoders() -> String {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .expect("ffmpeg must be installed to query available encoders");
    assert!(output.status.success(), "ffmpeg -encoders failed");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn has_ffmpeg_encoder(encoders: &str, name: &str) -> bool {
    encoders
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(name))
}

/// Generates a short synthetic 0.25-second 440Hz sine-wave audio file via `ffmpeg`.
fn generate_fixture(dir: &Path, filename: &str, codec_args: &[&str]) -> PathBuf {
    let out = dir.join(filename);
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.25",
            "-ar",
            "44100",
            "-ac",
            "2",
        ])
        .args(codec_args)
        .arg(&out)
        .status()
        .expect("ffmpeg must be installed to generate synthetic audio fixtures");
    assert!(
        status.success(),
        "ffmpeg failed generating fixture {filename}"
    );
    out
}

/// Decodes an audio file to raw signed 16-bit PCM via `ffmpeg` and returns its SHA-256 hex digest.
/// Used to verify that metadata-only writes do not alter the decoded audio payload.
fn decoded_pcm_sha256(path: &Path) -> String {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-f", "s16le", "-acodec", "pcm_s16le", "-"])
        .output()
        .expect("ffmpeg decode failed");
    assert!(
        output.status.success(),
        "ffmpeg failed decoding {}",
        path.display()
    );
    assert!(
        !output.stdout.is_empty(),
        "decoded PCM stream was unexpectedly empty for {}",
        path.display()
    );
    let digest = Sha256::digest(&output.stdout);
    format!("{digest:x}")
}

fn synthetic_png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |_, _| image::Rgb(color)));
    let mut bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut bytes), ImgFormat::Png)
        .expect("encode png");
    bytes
}

fn rich_metadata() -> TrackMetadata {
    TrackMetadata {
        title: Some("Northern Lights — 星の夜 (Straße)".to_owned()),
        artists: vec!["The Signals".to_owned(), "Élodie".to_owned()],
        album: Some("After Hours".to_owned()),
        album_artists: vec!["The Signals".to_owned()],
        track: TrackNumber {
            number: Some(2),
            total: Some(10),
        },
        disc: DiscNumber {
            number: Some(1),
            total: Some(2),
        },
        genres: vec!["Electronic".to_owned(), "Ambient".to_owned()],
        release_date: Some(ReleaseDate {
            year: 2026,
            month: Some(11),
            day: Some(28),
        }),
        composers: vec!["A. Composer".to_owned()],
        original_artist: Some("Original Ensemble".to_owned()),
        copyright: Some("2026 MusicTag Test".to_owned()),
        publisher: Some("Independent Records".to_owned()),
        url: Some("https://example.invalid/after-hours".to_owned()),
        encoded_by: Some("MusicTag Test Suite".to_owned()),
        comment: Some("Synthetic CC0 round-trip fixture with Unicode: 日本語 / العربية".to_owned()),
        lyrics: Some("Line one of test lyrics\n".repeat(120)),
        bpm: Some(124),
        isrc: Some("USRC12600001".to_owned()),
        musicbrainz: MusicBrainzIds {
            recording_id: Some("11111111-2222-3333-4444-555555555555".to_owned()),
            track_id: Some("22222222-3333-4444-5555-666666666666".to_owned()),
            album_id: Some("33333333-4444-5555-6666-777777777777".to_owned()),
            artist_id: Some("44444444-5555-6666-7777-888888888888".to_owned()),
            album_artist_id: Some("55555555-6666-7777-8888-999999999999".to_owned()),
            release_group_id: Some("66666666-7777-8888-9999-aaaaaaaaaaaa".to_owned()),
        },
        custom_fields: vec![CustomField {
            key: "MOOD".to_owned(),
            value: "Nocturnal".to_owned(),
        }],
        artworks: vec![
            Artwork {
                artwork_type: ArtworkType::FrontCover,
                mime_type: "image/png".to_owned(),
                description: "Front".to_owned(),
                data: synthetic_png(32, 32, [40, 120, 90]),
                width: Some(32),
                height: Some(32),
            },
            Artwork {
                artwork_type: ArtworkType::BackCover,
                mime_type: "image/png".to_owned(),
                description: "Back".to_owned(),
                data: synthetic_png(24, 24, [120, 60, 40]),
                width: Some(24),
                height: Some(24),
            },
        ],
    }
}

#[test]
fn round_trip_and_audio_payload_integrity_across_formats() {
    let engine = LoftyMetadataEngine::new();
    let dir = tempdir().expect("tempdir");
    let encoders = ffmpeg_encoders();

    let vorbis_args: &[&str] = if has_ffmpeg_encoder(&encoders, "libvorbis") {
        &["-c:a", "libvorbis"]
    } else {
        &["-c:a", "vorbis", "-strict", "-2"]
    };
    let opus_args: &[&str] = if has_ffmpeg_encoder(&encoders, "libopus") {
        &["-ar", "48000", "-c:a", "libopus"]
    } else {
        &["-ar", "48000", "-c:a", "opus", "-strict", "-2"]
    };

    // Columns: (filename, ffmpeg args, expected format, supports_artwork, supports_bpm)
    let mut cases: Vec<(&str, &[&str], AudioFormat, bool, bool)> = vec![
        (
            "sample.mp3",
            &["-c:a", "libmp3lame"],
            AudioFormat::Mp3,
            true,
            true,
        ),
        ("sample.mp2", &["-c:a", "mp2"], AudioFormat::Mp2, true, true),
        (
            "sample.flac",
            &["-c:a", "flac"],
            AudioFormat::Flac,
            true,
            true,
        ),
        (
            "sample.ogg",
            vorbis_args,
            AudioFormat::OggVorbis,
            true,
            true,
        ),
        ("sample.opus", opus_args, AudioFormat::Opus, true, true),
        ("sample.m4a", &["-c:a", "aac"], AudioFormat::Mp4, true, true),
        (
            "sample.wav",
            &["-c:a", "pcm_s16le"],
            AudioFormat::Wav,
            true,
            true,
        ),
        (
            "sample.aiff",
            &["-c:a", "pcm_s16be"],
            AudioFormat::Aiff,
            true,
            true,
        ),
        (
            "sample.wv",
            &["-c:a", "wavpack"],
            AudioFormat::WavPack,
            true,
            true,
        ),
        (
            "sample.aac",
            &["-c:a", "aac", "-f", "adts"],
            AudioFormat::Aac,
            true,
            true,
        ),
    ];

    if has_ffmpeg_encoder(&encoders, "libspeex") {
        cases.push((
            "sample.spx",
            &["-ar", "16000", "-ac", "1", "-c:a", "libspeex"],
            AudioFormat::Speex,
            true,
            true,
        ));
    } else {
        eprintln!("Skipping sample.spx round-trip: ffmpeg build lacks libspeex encoder");
    }

    let target_meta = rich_metadata();

    for &(filename, codec_args, expected_format, check_art, check_bpm) in &cases {
        let path = generate_fixture(dir.path(), filename, codec_args);
        assert_eq!(
            engine.probe_format(&path).expect("probe format"),
            expected_format,
            "probed format mismatch for {filename}"
        );

        let pcm_before = decoded_pcm_sha256(&path);
        let loaded = engine.read_file(FileId(1), &path).expect("initial read");
        assert_eq!(loaded.format, expected_format);
        assert!(
            loaded.properties.duration_ms > 0,
            "duration missing for {filename}"
        );

        let write_result = engine.write_file(
            &path,
            &target_meta,
            &loaded.snapshot,
            &WriteOptions::default(),
        );
        assert!(
            write_result.is_ok(),
            "write failed for {filename}: {:?}",
            write_result.err()
        );
        let new_snapshot = write_result.expect("write ok");
        assert!(new_snapshot.file_size > 0);

        // Verify audio payload remained bit-for-bit identical after tag mutation!
        let pcm_after = decoded_pcm_sha256(&path);
        assert_eq!(
            pcm_before, pcm_after,
            "audio payload changed after tag write for {filename}!"
        );

        let reloaded = engine
            .read_file(FileId(1), &path)
            .expect("reload after write");
        assert_eq!(
            reloaded.metadata.title, target_meta.title,
            "title mismatch for {filename}"
        );
        assert_eq!(
            reloaded.metadata.album, target_meta.album,
            "album mismatch for {filename}"
        );
        assert_eq!(
            reloaded.metadata.track.number,
            Some(2),
            "track number mismatch for {filename}"
        );
        assert_eq!(
            reloaded.metadata.release_date.map(|d| d.year),
            Some(2026),
            "year mismatch for {filename}"
        );
        if check_bpm {
            assert_eq!(
                reloaded.metadata.bpm,
                Some(124),
                "bpm mismatch for {filename}"
            );
        }
        let artist_display = reloaded.metadata.artist_display();
        assert!(
            artist_display.contains("The Signals") && artist_display.contains("Élodie"),
            "multi-artist values did not survive round-trip for {filename}: got '{artist_display}'"
        );
        if check_art {
            assert!(
                !reloaded.metadata.artworks.is_empty(),
                "embedded artwork missing after round-trip for {filename}"
            );
            assert_eq!(
                reloaded.metadata.artworks[0].detected_format(),
                ImageFormat::Png,
                "artwork format mismatch for {filename}"
            );
            assert_eq!(reloaded.metadata.artworks[0].width, Some(32));
        }

        // Verify clearing fields back to empty works cleanly too.
        let cleared = TrackMetadata::default();
        let _ = engine
            .write_file(
                &path,
                &cleared,
                &reloaded.snapshot,
                &WriteOptions::default(),
            )
            .expect("clear tags");
        let after_clear = engine
            .read_file(FileId(1), &path)
            .expect("read after clear");
        assert_eq!(
            after_clear.metadata.title, None,
            "title not cleared for {filename}"
        );
    }
}

#[test]
fn preserves_unknown_and_unmapped_metadata_frames_across_edits() {
    let engine = LoftyMetadataEngine::new();
    let dir = tempdir().expect("tempdir");

    for (filename, codec_args) in [
        ("unknown.flac", &["-c:a", "flac"][..]),
        ("unknown.mp3", &["-c:a", "libmp3lame"][..]),
        ("unknown.m4a", &["-c:a", "aac"][..]),
    ] {
        let path = generate_fixture(dir.path(), filename, codec_args);

        // Seed an unmapped/format-specific field (ReplayGainTrackGain + InitialKey) directly via lofty.
        let mut tagged = Probe::open(&path)
            .expect("open")
            .guess_file_type()
            .expect("guess")
            .read()
            .expect("read");
        let primary = tagged.primary_tag_type();
        if tagged.tag(primary).is_none() {
            tagged.insert_tag(lofty::tag::Tag::new(primary));
        }
        let tag = tagged.tag_mut(primary).expect("primary tag");
        assert!(tag.insert_text(ItemKey::ReplayGainTrackGain, "-6.25 dB".to_owned()));
        tagged
            .save_to_path(&path, LoftyWriteOptions::new())
            .expect("seed replaygain");

        // Now load with MusicTag, edit ONLY title, and save with preserve_unknown_fields = true.
        let mut audio_file = engine.read_file(FileId(1), &path).expect("read seeded");
        audio_file.metadata.title = Some("Edited Title Only".to_owned());
        let _ = engine
            .write_file(
                &path,
                &audio_file.metadata,
                &audio_file.snapshot,
                &WriteOptions::default(),
            )
            .expect("save edited title");

        // Verify ReplayGainTrackGain survived untouched!
        let verify = Probe::open(&path)
            .expect("open verify")
            .guess_file_type()
            .expect("guess verify")
            .read()
            .expect("read verify");
        let verify_tag = verify.primary_tag().expect("primary tag verify");
        assert_eq!(
            verify_tag.get_string(ItemKey::ReplayGainTrackGain),
            Some("-6.25 dB"),
            "unknown/unmapped ReplayGain field was lost in {filename}"
        );
        assert_eq!(
            verify_tag.get_string(ItemKey::TrackTitle),
            Some("Edited Title Only")
        );
    }
}

#[test]
fn id3v23_and_id3v1_write_options_work_on_mp3() {
    let engine = LoftyMetadataEngine::new();
    let dir = tempdir().expect("tempdir");
    let path = generate_fixture(dir.path(), "id3_opts.mp3", &["-c:a", "libmp3lame"]);

    let loaded = engine.read_file(FileId(1), &path).expect("read");
    let meta = TrackMetadata {
        title: Some("Classic Track".to_owned()),
        artists: vec!["Retro Artist".to_owned()],
        album: Some("Classic Album".to_owned()),
        release_date: Some(ReleaseDate::from_year(1999)),
        track: TrackNumber {
            number: Some(4),
            total: Some(12),
        },
        genres: vec!["Rock".to_owned()],
        ..TrackMetadata::default()
    };

    let opts = WriteOptions {
        id3v2_version: Id3v2Version::V23,
        write_id3v1: true,
        preserve_unknown_fields: true,
        preserve_mtime: true,
        force_overwrite_external_changes: false,
    };

    let orig_secs = loaded.snapshot.modified_unix_secs;
    let new_snap = engine
        .write_file(&path, &meta, &loaded.snapshot, &opts)
        .expect("write id3v2.3 + id3v1");
    assert_eq!(
        new_snap.modified_unix_secs, orig_secs,
        "preserve_mtime should keep modification time unchanged"
    );

    let verify = Probe::open(&path)
        .expect("open")
        .guess_file_type()
        .expect("guess")
        .read()
        .expect("read");
    assert!(
        verify.contains_tag_type(lofty::tag::TagType::Id3v2),
        "expected ID3v2 tag"
    );
    assert!(
        verify.contains_tag_type(lofty::tag::TagType::Id3v1),
        "expected ID3v1 tag when write_id3v1=true"
    );
    let id3v1 = verify
        .tag(lofty::tag::TagType::Id3v1)
        .expect("id3v1 present");
    assert_eq!(id3v1.get_string(ItemKey::TrackTitle), Some("Classic Track"));
}

#[test]
fn detects_external_modifications_read_only_malformed_and_preserves_symlinks() {
    let engine = LoftyMetadataEngine::new();
    let dir = tempdir().expect("tempdir");

    // 1. Malformed / unsupported file handling
    let bogus = dir.path().join("not_audio.mp3");
    fs::write(&bogus, b"this is definitely not valid audio").expect("write bogus");
    assert!(engine.read_file(FileId(1), &bogus).is_err());

    let unsupported = dir.path().join("notes.txt");
    fs::write(&unsupported, b"plain text").expect("write txt");
    assert!(matches!(
        engine.read_file(FileId(2), &unsupported),
        Err(CoreError::UnsupportedFormat { .. })
    ));

    // 2. External modification detection + explicit force override
    let path = generate_fixture(dir.path(), "conflict.flac", &["-c:a", "flac"]);
    let loaded = engine.read_file(FileId(3), &path).expect("read");

    // Simulate an external application updating the file's mtime.
    let bumped = std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(
            loaded.snapshot.modified_unix_secs.unwrap_or(1_700_000_000) + 10,
        );
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open for mtime")
        .set_modified(bumped)
        .expect("bump mtime");

    let mut updated = loaded.metadata.clone();
    updated.title = Some("Conflict Title".to_owned());

    let err = engine
        .write_file(&path, &updated, &loaded.snapshot, &WriteOptions::default())
        .expect_err("must reject externally modified file");
    assert!(matches!(err, CoreError::ExternallyModified { .. }));

    let forced_opts = WriteOptions {
        force_overwrite_external_changes: true,
        ..WriteOptions::default()
    };
    let forced_snap = engine
        .write_file(&path, &updated, &loaded.snapshot, &forced_opts)
        .expect("forced overwrite should succeed");

    // 3. Read-only file handling
    let mut perms = fs::metadata(&path).expect("meta").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms).expect("set readonly");

    let ro_err = engine
        .write_file(&path, &updated, &forced_snap, &WriteOptions::default())
        .expect_err("must reject read-only file");
    assert!(matches!(ro_err, CoreError::ReadOnlyFile { .. }));

    // Restore writable permission for cleanup
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("restore perms");
    }

    // 4. Symlink target update without breaking the symlink
    #[cfg(unix)]
    {
        let target = generate_fixture(dir.path(), "real_target.flac", &["-c:a", "flac"]);
        let link = dir.path().join("linked_track.flac");
        std::os::unix::fs::symlink(&target, &link).expect("create symlink");

        let link_loaded = engine
            .read_file(FileId(4), &link)
            .expect("read via symlink");
        let mut link_meta = link_loaded.metadata.clone();
        link_meta.title = Some("Updated Through Symlink".to_owned());

        let _ = engine
            .write_file(
                &link,
                &link_meta,
                &link_loaded.snapshot,
                &WriteOptions::default(),
            )
            .expect("write through symlink");

        assert!(
            fs::symlink_metadata(&link)
                .expect("lstat link")
                .file_type()
                .is_symlink(),
            "symlink must remain a symlink after atomic update"
        );
        let reloaded_target = engine.read_file(FileId(5), &target).expect("read target");
        assert_eq!(
            reloaded_target.metadata.title.as_deref(),
            Some("Updated Through Symlink")
        );
    }
}
