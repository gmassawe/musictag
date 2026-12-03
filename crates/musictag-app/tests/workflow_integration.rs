//! End-to-end Milestone 3 integration tests exercising `musictag-app`,
//! `musictag-filesystem`, and `musictag-metadata` together on real synthetic audio files.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use musictag_app::{
    AppConfig, BatchFieldPatch, FieldUpdate, LibraryFilter, MusicTagApp, QuickFilter,
    SortDirection, SortField, TextTargetField,
};
use musictag_core::{CaseMode, ReleaseDate, TextTransformOptions, WhitespaceMode};
use musictag_filesystem::{CancellationFlag, LocalFileSystem, PatternTemplate, RenderOptions};
use musictag_metadata::LoftyMetadataEngine;
use tempfile::tempdir;

fn make_flac(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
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
        .expect("ffmpeg must be installed");
    assert!(status.success(), "ffmpeg failed for {}", path.display());
}

#[test]
fn full_workflow_scan_pattern_batch_undo_redo_commit_and_rename() {
    let dir = tempdir().expect("tempdir");
    let album_dir = dir.path().join("the_signals/2026 - northern_lights");
    make_flac(&album_dir.join("01 - opening_sky.flac"));
    make_flac(&album_dir.join("02 - after_hours.flac"));
    make_flac(&album_dir.join("03 - last_horizon.flac"));

    let engine = LoftyMetadataEngine::new();
    let mut app = MusicTagApp::new(engine, engine, LocalFileSystem::new(), AppConfig::default());

    // 1. Parallel directory scan
    let cancel = CancellationFlag::new();
    let scan = app
        .open_directory(dir.path(), &cancel, |_| {})
        .expect("scan directory");
    assert_eq!(scan.files.len(), 3);
    assert_eq!(scan.errors, Vec::new());
    assert_eq!(app.library().dirty_count(), 0);
    assert_eq!(
        app.config().recent_directories,
        vec![dir.path().to_path_buf()]
    );

    let all_ids = app.query_files(
        &LibraryFilter::default(),
        SortField::Filename,
        SortDirection::Ascending,
    );
    assert_eq!(all_ids.len(), 3);

    // 2. Fill tags from path/filename pattern
    let fill_pat = PatternTemplate::parse("%a/%y - %b/%n - %t").expect("parse fill pattern");
    let filled = app
        .apply_tags_from_filenames(
            &all_ids,
            &fill_pat,
            true,
            WhitespaceMode::UnderscoresToSpaces,
        )
        .expect("fill tags");
    assert_eq!(filled, 3);
    assert_eq!(app.library().dirty_count(), 3);

    // 3. Batch text processing (Title Case on Title, Artist, Album)
    let transform_opts = TextTransformOptions {
        case_mode: CaseMode::TitleCase {
            uppercase_prepositions: false,
            preserve_roman_numerals: true,
        },
        trim: true,
        ..TextTransformOptions::default()
    };
    let processed = app
        .apply_text_transform_batch(
            &all_ids,
            &[
                TextTargetField::Title,
                TextTargetField::Artists,
                TextTargetField::Album,
            ],
            &transform_opts,
        )
        .expect("text transform");
    assert_eq!(processed, 3);

    let first = app.library().get(all_ids[0]).expect("first");
    assert_eq!(first.metadata.title.as_deref(), Some("Opening Sky"));
    assert_eq!(first.metadata.artists, vec!["The Signals"]);
    assert_eq!(first.metadata.album.as_deref(), Some("Northern Lights"));
    assert_eq!(
        first.metadata.release_date,
        Some(ReleaseDate::from_year(2026))
    );

    // 4. Auto-number tracks + batch shared genre patch
    let numbered = app.auto_number_tracks(&all_ids, 1, true, true);
    assert_eq!(numbered, 3);

    let patch = BatchFieldPatch {
        genres: FieldUpdate::Set(vec!["Electronic".to_owned()]),
        ..BatchFieldPatch::default()
    };
    assert_eq!(app.apply_batch_patch(&all_ids, &patch, "Set genre"), 3);

    // 5. Undo & Redo atomic batch transactions
    let undone_label = app.undo().expect("undo genre");
    assert_eq!(undone_label, "Set genre");
    assert_eq!(
        app.library()
            .get(all_ids[0])
            .expect("first")
            .metadata
            .genres,
        Vec::<String>::new()
    );
    let redone_label = app.redo().expect("redo genre");
    assert_eq!(redone_label, "Set genre");
    assert_eq!(
        app.library()
            .get(all_ids[0])
            .expect("first")
            .metadata
            .genres,
        vec!["Electronic"]
    );

    // 6. Stage renames from tags & verify before/after diff
    let rename_pat = PatternTemplate::parse("{track} - {title}").expect("rename pattern");
    let preview = app
        .stage_rename_from_tags(&all_ids, &rename_pat, &RenderOptions::default())
        .expect("stage rename");
    assert!(preview.is_safe());
    assert_eq!(preview.operations.len(), 3);

    let diffs = app.pending_diffs(&all_ids);
    assert_eq!(diffs.len(), 3);
    assert!(diffs[0].proposed_path.is_some());

    // 7. Commit tags + renames to disk
    let report = app.commit_files(&all_ids, None);
    assert_eq!(report.saved_tags, 3);
    assert_eq!(report.rename_report.succeeded, 3);
    assert_eq!(report.total_failures(), 0);
    assert_eq!(app.library().dirty_count(), 0);

    let renamed_path = album_dir.join("01 - Opening Sky.flac");
    assert!(renamed_path.exists());

    // 8. Re-scan fresh instance to verify persisted state on disk
    let mut fresh_app =
        MusicTagApp::new(engine, engine, LocalFileSystem::new(), AppConfig::default());
    let rescan = fresh_app
        .open_directory(dir.path(), &cancel, |_| {})
        .expect("rescan");
    assert_eq!(rescan.files.len(), 3);
    let reloaded = fresh_app
        .library()
        .all_files()
        .iter()
        .find(|f| f.path == renamed_path)
        .expect("find renamed file");
    assert_eq!(reloaded.metadata.title.as_deref(), Some("Opening Sky"));
    assert_eq!(reloaded.metadata.track.number, Some(1));
    assert_eq!(reloaded.metadata.track.total, Some(3));
    assert_eq!(reloaded.metadata.genres, vec!["Electronic"]);

    // Verify quick filter finds zero missing tags now
    let missing = fresh_app.query_files(
        &LibraryFilter {
            quick_filter: QuickFilter::MissingTags,
            ..LibraryFilter::default()
        },
        SortField::Filename,
        SortDirection::Ascending,
    );
    assert_eq!(missing, Vec::<musictag_core::FileId>::new());
}

#[test]
fn revert_and_clear_tags_are_undoable() {
    let dir = tempdir().expect("tempdir");
    let track = dir.path().join("track.flac");
    make_flac(&track);

    let engine = LoftyMetadataEngine::new();
    let mut app = MusicTagApp::new(engine, engine, LocalFileSystem::new(), AppConfig::default());
    app.open_directory(dir.path(), &CancellationFlag::new(), |_| {})
        .expect("scan");

    let id = app.library().all_files()[0].id;
    let patch = BatchFieldPatch {
        title: FieldUpdate::Set("Draft Title".to_owned()),
        ..BatchFieldPatch::default()
    };
    app.apply_batch_patch(&[id], &patch, "Set draft title");
    assert_eq!(app.library().dirty_count(), 1);

    assert_eq!(app.clear_tags(&[id]), 1);
    assert_eq!(app.library().get(id).expect("file").metadata.title, None);

    app.undo().expect("undo clear");
    assert_eq!(
        app.library()
            .get(id)
            .expect("file")
            .metadata
            .title
            .as_deref(),
        Some("Draft Title")
    );

    assert_eq!(app.revert_files(&[id]), 1);
    assert_eq!(app.library().dirty_count(), 0);
    let _ = PathBuf::from(&track);
}

#[test]
fn lazy_scan_and_sqlite_cache_preserve_embedded_artwork_on_save() {
    use musictag_app::LibraryCache;
    use musictag_core::{Artwork, ArtworkType, MetadataReader};
    use musictag_filesystem::{ScanOptions, scan_directory_streaming};

    let dir = tempdir().expect("tempdir");
    let cache_dir = tempdir().expect("cache dir");
    let track = dir.path().join("01 - CoverTrack.flac");
    make_flac(&track);

    let engine = LoftyMetadataEngine::new();
    let cancel = CancellationFlag::new();

    // 1. Embed a valid 1x1 PNG artwork and save it to the FLAC.
    let png_bytes = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let mut seed_app =
        MusicTagApp::new(engine, engine, LocalFileSystem::new(), AppConfig::default());
    seed_app
        .open_directory(dir.path(), &cancel, |_| {})
        .expect("seed scan");
    let seed_id = seed_app.library().all_files()[0].id;
    let seed_patch = BatchFieldPatch {
        title: FieldUpdate::Set("Original Title".to_owned()),
        artworks: FieldUpdate::Set(vec![Artwork {
            artwork_type: ArtworkType::FrontCover,
            mime_type: "image/png".to_owned(),
            description: "Front".to_owned(),
            data: png_bytes.clone(),
            width: Some(1),
            height: Some(1),
        }]),
        ..BatchFieldPatch::default()
    };
    seed_app.apply_batch_patch(&[seed_id], &seed_patch, "Embed artwork");
    let seed_commit = seed_app.commit_files(&[seed_id], None);
    assert_eq!(seed_commit.total_failures(), 0);

    // 2. Perform a fast lazy scan (read_cover_art = false) and persist to local SQLite cache.
    let cache = LibraryCache::open_at(cache_dir.path().join("library_cache.db")).expect("cache");
    let lazy_opts = ScanOptions {
        lazy_cover_art: true,
        auto_tune_network_shares: false,
        ..ScanOptions::default()
    };
    let lazy_res = scan_directory_streaming(
        dir.path(),
        &lazy_opts,
        &engine,
        &cancel,
        |_, _, _| None,
        |_| {},
    )
    .expect("lazy scan");
    assert_eq!(lazy_res.files.len(), 1);
    assert!(!lazy_res.files[0].artwork_loaded);
    assert_eq!(lazy_res.files[0].metadata.artworks.len(), 0);
    cache
        .upsert_files(dir.path(), &lazy_res.files)
        .expect("upsert cache");

    // 3. Re-scan using the SQLite cache: must hit cache (100% cache_hits) with artwork_loaded=false.
    let cached_map = cache.load_root_map(dir.path()).expect("load map");
    let mut final_cache_hits = 0usize;
    let cached_res = scan_directory_streaming(
        dir.path(),
        &lazy_opts,
        &engine,
        &cancel,
        |p, snap, id| {
            let s = snap?;
            cached_map.get(p)?.into_audio_file_if_fresh(p, s, id)
        },
        |b| {
            if b.is_final {
                final_cache_hits = b.cache_hits;
            }
        },
    )
    .expect("cached scan");
    assert_eq!(final_cache_hits, 1);
    assert!(!cached_res.files[0].artwork_loaded);

    // 4. Edit ONLY the title on the cached/lazy file and commit -> embedded artwork MUST be preserved!
    let mut app = MusicTagApp::new(engine, engine, LocalFileSystem::new(), AppConfig::default());
    app.replace_library_files(dir.path().to_path_buf(), cached_res.files);
    let id = app.library().all_files()[0].id;
    let edit_patch = BatchFieldPatch {
        title: FieldUpdate::Set("Updated Title Only".to_owned()),
        ..BatchFieldPatch::default()
    };
    app.apply_batch_patch(&[id], &edit_patch, "Edit title only");
    let commit = app.commit_files(&[id], None);
    assert_eq!(commit.total_failures(), 0);
    assert_eq!(commit.saved_tags, 1);

    // 5. Read back fully from disk and verify BOTH new title AND original PNG artwork survived intact!
    let reloaded = engine.read_file(id, &track).expect("full read back");
    assert_eq!(
        reloaded.metadata.title.as_deref(),
        Some("Updated Title Only")
    );
    assert_eq!(reloaded.metadata.artworks.len(), 1);
    assert_eq!(reloaded.metadata.artworks[0].data, png_bytes);
}
