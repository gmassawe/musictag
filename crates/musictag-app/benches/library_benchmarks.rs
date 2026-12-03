#![allow(missing_docs, clippy::expect_used, clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use criterion::{BenchmarkId, Criterion, Throughput, black_box, criterion_group, criterion_main};
use musictag_app::{LibraryFilter, LibraryIndex, QuickFilter, SortDirection, SortField};
use musictag_core::{
    AudioFile, AudioFormat, AudioProperties, DiskSnapshot, FileId, ReleaseDate, TagFormat,
    TrackMetadata, TrackNumber,
};
use musictag_filesystem::{CancellationFlag, ScanOptions, scan_directory_parallel};
use musictag_metadata::LoftyMetadataEngine;
use tempfile::TempDir;

const ARTISTS: &[&str] = &[
    "Aurora Ensemble",
    "Midnight Signals",
    "Velvet Horizon",
    "Solaris Quartet",
    "Northern Echo",
    "Crimson Tide",
    "Glass Harbor",
    "Obsidian Waves",
    "Static Bloom",
    "Cedar & Ash",
    "Neon Drift",
    "Silver Meridian",
    "Cobalt Sky",
    "Paper Lanterns",
    "Winter Archive",
    "Echoes of Kyoto",
    "Amber Circuit",
    "Lunar Foundry",
    "Quiet Telemetry",
    "Parallel Lines",
];

const GENRES: &[&str] = &[
    "Electronic",
    "Ambient",
    "Post-Rock",
    "Jazz",
    "Indie Rock",
    "Classical",
    "Synthwave",
    "Folk",
];

fn build_synthetic_library(count: usize) -> LibraryIndex {
    let mut files = Vec::with_capacity(count);
    for i in 0..count {
        let artist = ARTISTS[i % ARTISTS.len()];
        let album_idx = (i / 12) % 250;
        let track_num = u32::try_from((i % 12) + 1).unwrap_or(1);
        let year = u16::try_from(1985 + (i % 41)).unwrap_or(2020);
        let genre = GENRES[i % GENRES.len()];
        let album = format!("Album {album_idx:03}");
        let title = format!("Track {track_num:02} — Movement {i}");
        let path = PathBuf::from(format!(
            "/music/{artist}/{year} - {album}/{track_num:02} - Track_{i:06}.flac"
        ));

        files.push(AudioFile::new(
            FileId(i as u64 + 1),
            path,
            AudioFormat::Flac,
            Some(TagFormat::VorbisComments),
            AudioProperties {
                duration_ms: 180_000 + ((i as u64 % 180) * 1_000),
                bitrate_kbps: Some(950),
                sample_rate_hz: Some(44_100),
                channels: Some(2),
                bit_depth: Some(16),
                ..AudioProperties::default()
            },
            TrackMetadata {
                title: Some(title),
                artists: vec![artist.to_owned()],
                album_artists: vec![artist.to_owned()],
                album: Some(album),
                track: TrackNumber {
                    number: Some(track_num),
                    total: Some(12),
                },
                release_date: Some(ReleaseDate::from_year(year)),
                genres: vec![genre.to_owned()],
                comment: Some(format!("Synthetic benchmark record #{i}")),
                ..TrackMetadata::default()
            },
            DiskSnapshot {
                modified_unix_secs: Some(1_700_000_000 + i as u64),
                modified_subsec_nanos: Some(0),
                file_size: 28_000_000 + (i as u64 * 17),
                read_only: false,
            },
        ));
    }

    let mut index = LibraryIndex::new();
    index.replace_all(PathBuf::from("/music"), files);
    index
}

fn bench_library_index(c: &mut Criterion) {
    let mut group = c.benchmark_group("library_index");
    group.sample_size(20);
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    for &size in &[100usize, 1_000, 10_000, 100_000] {
        let index = build_synthetic_library(size);
        group.throughput(Throughput::Elements(size as u64));

        group.bench_with_input(
            BenchmarkId::new("sort_by_artist", size),
            &index,
            |b, idx| {
                let filter = LibraryFilter::default();
                b.iter(|| {
                    black_box(idx.query(
                        black_box(&filter),
                        SortField::Artist,
                        SortDirection::Ascending,
                    ))
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("live_search_hit", size),
            &index,
            |b, idx| {
                let filter = LibraryFilter {
                    quick_filter: QuickFilter::All,
                    search_query: "aurora".to_owned(),
                    ..LibraryFilter::default()
                };
                b.iter(|| {
                    black_box(idx.query(
                        black_box(&filter),
                        SortField::Filename,
                        SortDirection::Ascending,
                    ))
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("live_search_miss", size),
            &index,
            |b, idx| {
                let filter = LibraryFilter {
                    quick_filter: QuickFilter::All,
                    search_query: "zzzz_nomatch".to_owned(),
                    ..LibraryFilter::default()
                };
                b.iter(|| {
                    black_box(idx.query(
                        black_box(&filter),
                        SortField::Filename,
                        SortDirection::Ascending,
                    ))
                });
            },
        );

        group.bench_with_input(
            BenchmarkId::new("distinct_artists", size),
            &index,
            |b, idx| {
                b.iter(|| black_box(idx.distinct_artists()));
            },
        );
    }

    group.finish();
}

fn create_flac_library(count: usize) -> Option<TempDir> {
    let tmp = TempDir::new().ok()?;
    let base_flac = tmp.path().join("_seed.flac");

    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.1",
            "-metadata",
            "title=Benchmark Track",
            "-metadata",
            "artist=Aurora Ensemble",
            "-metadata",
            "album=Northern Lights",
            "-metadata",
            "date=2026",
            "-metadata",
            "genre=Electronic",
            "-c:a",
            "flac",
        ])
        .arg(&base_flac)
        .status()
        .ok()?;

    if !status.success() {
        return None;
    }

    let flac_bytes = fs::read(&base_flac).ok()?;
    fs::remove_file(&base_flac).ok()?;

    for i in 0..count {
        let artist_dir = tmp.path().join(format!("Artist_{:02}", i % 10));
        let album_dir = artist_dir.join(format!("Album_{:02}", (i / 10) % 10));
        fs::create_dir_all(&album_dir).ok()?;
        let file_path = album_dir.join(format!("{:02} - Track_{i:04}.flac", (i % 12) + 1));
        fs::write(&file_path, &flac_bytes).ok()?;
    }

    Some(tmp)
}

fn bench_disk_scan_flac(c: &mut Criterion) {
    let mut group = c.benchmark_group("disk_scan_flac");
    group.sample_size(10);
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(3));

    let engine = LoftyMetadataEngine::new();

    for &count in &[100usize, 1_000] {
        let Some(tmp) = create_flac_library(count) else {
            eprintln!("Skipping disk_scan_flac benchmark: ffmpeg unavailable");
            return;
        };
        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(
            BenchmarkId::new("parallel_scan_read", count),
            tmp.path(),
            |b, root| {
                let opts = ScanOptions::default();
                let cancel = CancellationFlag::new();
                b.iter(|| {
                    let res = scan_directory_parallel(
                        black_box(root),
                        black_box(&opts),
                        &engine,
                        &cancel,
                        |_| {},
                    )
                    .expect("scan succeeded");
                    assert_eq!(res.files.len(), count);
                    black_box(res.files.len())
                });
            },
        );
    }

    group.finish();
}

criterion_group!(benches, bench_library_index, bench_disk_scan_flac);
criterion_main!(benches);
