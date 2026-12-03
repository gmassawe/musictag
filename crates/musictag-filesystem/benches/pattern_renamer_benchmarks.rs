#![allow(missing_docs, clippy::expect_used, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use criterion::{BenchmarkId, Criterion, Throughput, black_box, criterion_group, criterion_main};
use musictag_core::{FileId, ReleaseDate, TrackMetadata, TrackNumber, WhitespaceMode};
use musictag_filesystem::{PatternTemplate, RenamePlanItem, RenderOptions, plan_batch_renames};

fn bench_pattern_extraction(c: &mut Criterion) {
    let mut group = c.benchmark_group("pattern_extract");
    group.sample_size(20);
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template = PatternTemplate::parse("%a/%y - %b/%n - %t").expect("valid pattern");
    let base = TrackMetadata::default();

    for &count in &[1_000usize, 10_000] {
        let paths: Vec<PathBuf> = (0..count)
            .map(|i| {
                PathBuf::from(format!(
                    "/music/Artist_{:02}/{:04} - Album_{:03}/{:02} - Track_Name_{i:05}.flac",
                    i % 25,
                    1990 + (i % 35),
                    i / 12,
                    (i % 12) + 1
                ))
            })
            .collect();

        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(
            BenchmarkId::new("extract_from_path", count),
            &paths,
            |b, input| {
                b.iter(|| {
                    let mut matched = 0usize;
                    for path in input {
                        if let Ok(Some(meta)) = template.extract_from_path(
                            black_box(path),
                            &base,
                            true,
                            WhitespaceMode::UnderscoresToSpaces,
                        ) && meta.title.is_some()
                        {
                            matched += 1;
                        }
                    }
                    assert_eq!(matched, count);
                    black_box(matched)
                });
            },
        );
    }

    group.finish();
}

fn bench_render_and_plan_renames(c: &mut Criterion) {
    let mut group = c.benchmark_group("rename_pipeline");
    group.sample_size(20);
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));

    let template = PatternTemplate::parse("{artist}/{year} - {album}/{track} - {title}")
        .expect("valid render template");
    let render_opts = RenderOptions::default();

    for &count in &[1_000usize, 10_000] {
        let records: Vec<(FileId, PathBuf, TrackMetadata)> = (0..count)
            .map(|i| {
                let id = FileId(i as u64 + 1);
                let orig = PathBuf::from(format!("/music/unsorted/raw_file_{i:05}.flac"));
                let meta = TrackMetadata {
                    artists: vec![format!("Artist {:02}", i % 25)],
                    album: Some(format!("Album {:03}", i / 12)),
                    title: Some(format!("Song Title {i:05}")),
                    track: TrackNumber {
                        number: Some(u32::try_from((i % 12) + 1).unwrap_or(1)),
                        total: Some(12),
                    },
                    release_date: Some(ReleaseDate::from_year(
                        u16::try_from(1990 + (i % 35)).unwrap_or(2020),
                    )),
                    ..TrackMetadata::default()
                };
                (id, orig, meta)
            })
            .collect();

        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(
            BenchmarkId::new("render_and_plan_conflicts", count),
            &records,
            |b, input| {
                let root = Path::new("/music");
                b.iter(|| {
                    let mut items = Vec::with_capacity(input.len());
                    for (id, orig, meta) in input {
                        let dest = template
                            .render_destination_path(orig, Some(root), meta, &render_opts)
                            .expect("render");
                        items.push(RenamePlanItem {
                            file_id: *id,
                            from: orig.clone(),
                            to: dest,
                        });
                    }
                    let preview = plan_batch_renames(black_box(&items));
                    assert!(preview.is_safe());
                    black_box(preview.operations.len())
                });
            },
        );
    }

    group.finish();
}

criterion_group!(
    benches,
    bench_pattern_extraction,
    bench_render_and_plan_renames
);
criterion_main!(benches);
