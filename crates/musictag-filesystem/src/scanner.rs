//! Parallel network-aware directory scanner with single-`stat` reuse, cache hooks,
//! cooperative cancellation, and progressive batch streaming.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use jwalk::{Parallelism, WalkDir};
use musictag_core::{
    AudioFile, AudioFormat, CoreError, DiskSnapshot, FileId, MetadataReader, ReadOptions,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::network::{StorageProfile, detect_storage_profile};

/// Lightweight lock-free cancellation flag shared between UI/caller and background scan workers.
#[derive(Debug, Clone, Default)]
pub struct CancellationFlag {
    cancelled: Arc<AtomicBool>,
}

impl CancellationFlag {
    /// Creates a new non-cancelled flag.
    pub fn new() -> Self {
        Self::default()
    }

    /// Signals all workers holding a clone of this flag to stop cooperatively.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Returns `true` if cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Configuration for directory scanning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ScanOptions {
    /// Traverse subdirectories recursively when `true`.
    pub recursive: bool,
    /// Include hidden files and directories (leading `.` on Unix) when `true`.
    pub include_hidden: bool,
    /// Follow symbolic links during directory traversal when `true`.
    pub follow_symlinks: bool,
    /// Optional maximum traversal depth (`1` = immediate children only).
    pub max_depth: Option<usize>,
    /// Optional explicit worker thread cap (`None` adapts automatically to local vs. network storage).
    pub max_concurrency: Option<usize>,
    /// Defer embedded cover art loading during initial scan (auto-enabled on SMB/NFS shares).
    pub lazy_cover_art: bool,
    /// Automatically detect SMB/NFS/FUSE mounts and apply latency-optimized buffer & concurrency tuning.
    pub auto_tune_network_shares: bool,
    /// `BufReader` buffer size in bytes (`0` uses profile default: `64 KiB` local / `128 KiB` network).
    pub buffer_size_bytes: usize,
    /// Batch size for progressive streaming callbacks (`scan_directory_streaming`).
    pub batch_size: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            include_hidden: false,
            follow_symlinks: false,
            max_depth: None,
            max_concurrency: None,
            lazy_cover_art: false,
            auto_tune_network_shares: true,
            buffer_size_bytes: 0,
            batch_size: 128,
        }
    }
}

/// Discovered candidate audio file paired with its pre-fetched filesystem snapshot (single `stat`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredEntry {
    /// Candidate audio file path.
    pub path: PathBuf,
    /// Pre-captured [`DiskSnapshot`] from directory traversal metadata, when available.
    pub snapshot: Option<DiskSnapshot>,
}

/// Incremental progress snapshot emitted during parallel directory scans.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// Total candidate audio paths discovered.
    pub discovered: usize,
    /// Number of files loaded successfully so far.
    pub loaded: usize,
    /// Number of candidate files that failed to parse/read.
    pub failed: usize,
    /// Whether the scan was aborted via [`CancellationFlag`].
    pub cancelled: bool,
}

/// Individual file read failure reported during a scan without aborting the batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanErrorEntry {
    /// File path that could not be read.
    pub path: PathBuf,
    /// Actionable diagnostic message.
    pub message: String,
}

/// Incremental batch emitted by [`scan_directory_streaming`] for live UI population.
#[derive(Debug, Clone)]
pub struct ScanBatch {
    /// Audio files loaded or served from cache in this batch.
    pub files: Vec<AudioFile>,
    /// Non-fatal per-file read failures in this batch.
    pub errors: Vec<ScanErrorEntry>,
    /// Cumulative directories visited during traversal so far.
    pub dirs_visited: usize,
    /// Total candidate audio files discovered so far.
    pub discovered: usize,
    /// Cumulative files processed so far (`loaded + failed`).
    pub processed: usize,
    /// Cumulative files served directly from cache (zero network/file reads).
    pub cache_hits: usize,
    /// Detected storage backend for the scanned root.
    pub storage_profile: StorageProfile,
    /// `true` once directory traversal has completed (making `processed / discovered` exact).
    pub discovery_done: bool,
    /// `true` on the final batch completing (or cancelling) the scan.
    pub is_final: bool,
    /// `true` if cancelled before finishing.
    pub cancelled: bool,
}

/// Aggregated result of scanning a directory.
#[derive(Debug, Clone)]
pub struct ScanResult {
    /// Successfully loaded audio files in deterministic path order.
    pub files: Vec<AudioFile>,
    /// Per-file read/parse failures encountered during the scan.
    pub errors: Vec<ScanErrorEntry>,
    /// Total candidate audio paths discovered before cancellation/errors.
    pub discovered_count: usize,
    /// Whether the scan was cancelled before finishing.
    pub cancelled: bool,
}

/// Walks `root` in parallel using `jwalk` and returns candidate audio entries with pre-captured snapshots.
pub fn discover_audio_entries(
    root: &Path,
    options: &ScanOptions,
    cancel: &CancellationFlag,
    walk_threads: Option<usize>,
) -> Result<Vec<DiscoveredEntry>, CoreError> {
    if !root.exists() {
        return Err(CoreError::Filesystem {
            path: root.to_path_buf(),
            message: "directory does not exist".to_owned(),
        });
    }

    let parallelism = match walk_threads {
        Some(n) if n > 0 => Parallelism::RayonNewPool(n),
        _ => Parallelism::RayonDefaultPool {
            busy_timeout: std::time::Duration::from_secs(1),
        },
    };

    let include_hidden = options.include_hidden;
    let cancel_clone = cancel.clone();

    let mut walker = WalkDir::new(root)
        .skip_hidden(!include_hidden)
        .follow_links(options.follow_symlinks)
        .parallelism(parallelism)
        .sort(true)
        .process_read_dir(move |_depth, _path, _state, children| {
            if cancel_clone.is_cancelled() {
                children.clear();
            }
        });

    if !options.recursive {
        walker = walker.max_depth(1);
    } else if let Some(depth) = options.max_depth {
        walker = walker.max_depth(depth);
    }

    let mut entries = Vec::new();
    for entry_res in walker {
        if cancel.is_cancelled() {
            break;
        }
        let Ok(entry) = entry_res else {
            continue;
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_candidate_audio_path(&path) {
            continue;
        }
        let snapshot = entry
            .metadata()
            .ok()
            .map(|meta| snapshot_from_fs_meta(&meta));
        entries.push(DiscoveredEntry { path, snapshot });
    }

    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

/// Walks `root` and returns candidate audio file paths in deterministic sorted order.
pub fn discover_audio_paths(
    root: &Path,
    options: &ScanOptions,
    cancel: &CancellationFlag,
) -> Result<Vec<PathBuf>, CoreError> {
    Ok(
        discover_audio_entries(root, options, cancel, options.max_concurrency)?
            .into_iter()
            .map(|e| e.path)
            .collect(),
    )
}

/// Discovers audio files under `root` and streams batches live while walking directories.
///
/// - Pipelined discovery + parallel reading: batches of `batch_size` files are parsed and
///   emitted to `on_batch` immediately as folders are walked (no waiting for the entire SMB
///   tree walk to finish before showing progress or rows).
/// - Emits discovery heartbeat updates (`dirs_visited`, `discovered`) every ~180 ms when
///   traversing large folder hierarchies so the UI always reflects live activity.
/// - Automatically detects SMB/NFS/FUSE mounts via [`detect_storage_profile`] when
///   `options.auto_tune_network_shares` is `true`, applying 128 KiB buffered reads, bounded
///   network concurrency (`12`), and lazy cover-art loading.
/// - Queries `cache_lookup(path, snapshot, id)` before opening any file; cache hits avoid all
///   network/disk file reads.
#[allow(clippy::too_many_lines)]
pub fn scan_directory_streaming<C, F>(
    root: &Path,
    options: &ScanOptions,
    reader: &(dyn MetadataReader + Sync),
    cancel: &CancellationFlag,
    cache_lookup: C,
    mut on_batch: F,
) -> Result<ScanResult, CoreError>
where
    C: Fn(&Path, Option<&DiskSnapshot>, FileId) -> Option<AudioFile> + Sync,
    F: FnMut(ScanBatch),
{
    if !root.exists() {
        return Err(CoreError::Filesystem {
            path: root.to_path_buf(),
            message: "directory does not exist".to_owned(),
        });
    }

    let storage_profile = if options.auto_tune_network_shares {
        detect_storage_profile(root)
    } else {
        StorageProfile::Local
    };
    let (rec_concurrency, rec_buf, rec_lazy_art) = storage_profile.recommended_tuning();

    let effective_concurrency = options.max_concurrency.or(rec_concurrency);
    let effective_buf = if options.buffer_size_bytes > 0 {
        options.buffer_size_bytes
    } else {
        rec_buf
    };
    let effective_lazy_art = options.lazy_cover_art || rec_lazy_art;
    let read_opts = ReadOptions {
        read_cover_art: !effective_lazy_art,
        read_properties: true,
        buffer_size_bytes: effective_buf,
    };

    let chunk_size = options.batch_size.max(32);
    let pool = effective_concurrency
        .filter(|&t| t > 0)
        .and_then(|t| rayon::ThreadPoolBuilder::new().num_threads(t).build().ok());

    let parallelism = match effective_concurrency {
        Some(n) if n > 0 => Parallelism::RayonNewPool(n),
        _ => Parallelism::RayonDefaultPool {
            busy_timeout: Duration::from_secs(1),
        },
    };
    let cancel_walk = cancel.clone();
    let mut walker = WalkDir::new(root)
        .skip_hidden(!options.include_hidden)
        .follow_links(options.follow_symlinks)
        .parallelism(parallelism)
        .sort(true)
        .process_read_dir(move |_depth, _path, _state, children| {
            if cancel_walk.is_cancelled() {
                children.clear();
            }
        });

    if !options.recursive {
        walker = walker.max_depth(1);
    } else if let Some(depth) = options.max_depth {
        walker = walker.max_depth(depth);
    }

    let mut all_files = Vec::new();
    let mut all_errors = Vec::new();
    let mut pending: Vec<DiscoveredEntry> = Vec::with_capacity(chunk_size);
    let mut dirs_visited = 0usize;
    let mut discovered = 0usize;
    let mut cumulative_processed = 0usize;
    let mut cumulative_cache_hits = 0usize;
    let mut next_id = 1u64;
    let mut last_emit = Instant::now();
    let heartbeat_interval = Duration::from_millis(180);

    // Emit an immediate initial batch so the GUI shows storage type & activity bar right away.
    on_batch(ScanBatch {
        files: Vec::new(),
        errors: Vec::new(),
        dirs_visited: 0,
        discovered: 0,
        processed: 0,
        cache_hits: 0,
        storage_profile: storage_profile.clone(),
        discovery_done: false,
        is_final: false,
        cancelled: false,
    });

    let flush_pending = |chunk: &mut Vec<DiscoveredEntry>,
                         next_id: &mut u64,
                         cumulative_processed: &mut usize,
                         cumulative_cache_hits: &mut usize,
                         all_files: &mut Vec<AudioFile>,
                         all_errors: &mut Vec<ScanErrorEntry>|
     -> (Vec<AudioFile>, Vec<ScanErrorEntry>) {
        if chunk.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let base_id = *next_id;
        *next_id = next_id.saturating_add(u64::try_from(chunk.len()).unwrap_or(0));
        let chunk_cache_hits = AtomicUsize::new(0);

        let process_chunk = || {
            chunk
                .par_iter()
                .enumerate()
                .filter_map(|(offset, entry)| {
                    if cancel.is_cancelled() {
                        return None;
                    }
                    let id = FileId(base_id.saturating_add(u64::try_from(offset).unwrap_or(0)));
                    if let Some(cached) = cache_lookup(&entry.path, entry.snapshot.as_ref(), id) {
                        chunk_cache_hits.fetch_add(1, Ordering::Relaxed);
                        return Some((entry.path.clone(), Ok(cached)));
                    }
                    let outcome = reader.read_file_with_options(
                        id,
                        &entry.path,
                        entry.snapshot.clone(),
                        read_opts,
                    );
                    Some((entry.path.clone(), outcome))
                })
                .collect::<Vec<_>>()
        };

        let raw = match &pool {
            Some(custom_pool) => custom_pool.install(process_chunk),
            None => process_chunk(),
        };
        chunk.clear();

        let mut batch_files = Vec::with_capacity(raw.len());
        let mut batch_errors = Vec::new();
        for (path, outcome) in raw {
            match outcome {
                Ok(file) => batch_files.push(file),
                Err(err) => batch_errors.push(ScanErrorEntry {
                    path,
                    message: err.to_string(),
                }),
            }
        }
        batch_files.sort_by(|a, b| a.path.cmp(&b.path));

        *cumulative_processed += batch_files.len() + batch_errors.len();
        *cumulative_cache_hits += chunk_cache_hits.load(Ordering::Relaxed);
        all_files.extend(batch_files.iter().cloned());
        all_errors.extend(batch_errors.iter().cloned());
        (batch_files, batch_errors)
    };

    for entry_res in walker {
        if cancel.is_cancelled() {
            break;
        }
        let Ok(entry) = entry_res else {
            continue;
        };

        if entry.file_type().is_dir() {
            dirs_visited += 1;
            if last_emit.elapsed() >= heartbeat_interval {
                let (batch_files, batch_errors) = flush_pending(
                    &mut pending,
                    &mut next_id,
                    &mut cumulative_processed,
                    &mut cumulative_cache_hits,
                    &mut all_files,
                    &mut all_errors,
                );
                on_batch(ScanBatch {
                    files: batch_files,
                    errors: batch_errors,
                    dirs_visited,
                    discovered,
                    processed: cumulative_processed,
                    cache_hits: cumulative_cache_hits,
                    storage_profile: storage_profile.clone(),
                    discovery_done: false,
                    is_final: false,
                    cancelled: cancel.is_cancelled(),
                });
                last_emit = Instant::now();
            }
            continue;
        }

        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_candidate_audio_path(&path) {
            continue;
        }

        discovered += 1;
        let snapshot = entry
            .metadata()
            .ok()
            .map(|meta| snapshot_from_fs_meta(&meta));
        pending.push(DiscoveredEntry { path, snapshot });

        if pending.len() >= chunk_size || last_emit.elapsed() >= heartbeat_interval {
            let (batch_files, batch_errors) = flush_pending(
                &mut pending,
                &mut next_id,
                &mut cumulative_processed,
                &mut cumulative_cache_hits,
                &mut all_files,
                &mut all_errors,
            );
            on_batch(ScanBatch {
                files: batch_files,
                errors: batch_errors,
                dirs_visited,
                discovered,
                processed: cumulative_processed,
                cache_hits: cumulative_cache_hits,
                storage_profile: storage_profile.clone(),
                discovery_done: false,
                is_final: false,
                cancelled: cancel.is_cancelled(),
            });
            last_emit = Instant::now();
        }
    }

    let was_cancelled = cancel.is_cancelled();
    let (final_files, final_errors) = if was_cancelled {
        pending.clear();
        (Vec::new(), Vec::new())
    } else {
        flush_pending(
            &mut pending,
            &mut next_id,
            &mut cumulative_processed,
            &mut cumulative_cache_hits,
            &mut all_files,
            &mut all_errors,
        )
    };

    on_batch(ScanBatch {
        files: final_files,
        errors: final_errors,
        dirs_visited,
        discovered,
        processed: cumulative_processed,
        cache_hits: cumulative_cache_hits,
        storage_profile: storage_profile.clone(),
        discovery_done: !was_cancelled,
        is_final: true,
        cancelled: was_cancelled,
    });

    all_files.sort_by(|a, b| a.path.cmp(&b.path));

    tracing::debug!(
        root = %root.display(),
        storage = %storage_profile.display_label(),
        dirs_visited,
        discovered,
        loaded = all_files.len(),
        cache_hits = cumulative_cache_hits,
        failed = all_errors.len(),
        cancelled = was_cancelled,
        "streaming directory scan finished"
    );

    Ok(ScanResult {
        files: all_files,
        errors: all_errors,
        discovered_count: discovered,
        cancelled: was_cancelled,
    })
}

/// Discovers audio files under `root` and loads their metadata in parallel using a bounded pool.
pub fn scan_directory_parallel<F>(
    root: &Path,
    options: &ScanOptions,
    reader: &(dyn MetadataReader + Sync),
    cancel: &CancellationFlag,
    on_progress: F,
) -> Result<ScanResult, CoreError>
where
    F: Fn(ScanProgress) + Sync,
{
    let mut loaded_total = 0usize;
    let mut failed_total = 0usize;
    scan_directory_streaming(
        root,
        options,
        reader,
        cancel,
        |_, _, _| None,
        |batch| {
            loaded_total += batch.files.len();
            failed_total += batch.errors.len();
            on_progress(ScanProgress {
                discovered: batch.discovered,
                loaded: loaded_total,
                failed: failed_total,
                cancelled: batch.cancelled,
            });
        },
    )
}

fn snapshot_from_fs_meta(meta: &std::fs::Metadata) -> DiskSnapshot {
    let (modified_unix_secs, modified_subsec_nanos) = match meta.modified() {
        Ok(time) => match time.duration_since(UNIX_EPOCH) {
            Ok(dur) => (Some(dur.as_secs()), Some(dur.subsec_nanos())),
            Err(_) => (None, None),
        },
        Err(_) => (None, None),
    };
    DiskSnapshot {
        modified_unix_secs,
        modified_subsec_nanos,
        file_size: meta.len(),
        read_only: meta.permissions().readonly(),
    }
}

fn is_candidate_audio_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| AudioFormat::hint_from_extension(ext) != AudioFormat::Unknown)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::fs;

    use musictag_core::{
        AudioProperties, DiskSnapshot, FormatCapabilities, TagFormat, TrackMetadata,
    };
    use tempfile::tempdir;

    use super::*;

    struct MockReader {
        reads: AtomicUsize,
    }

    impl MockReader {
        fn new() -> Self {
            Self {
                reads: AtomicUsize::new(0),
            }
        }
    }

    impl MetadataReader for MockReader {
        fn probe_format(&self, path: &Path) -> Result<AudioFormat, CoreError> {
            Ok(path
                .extension()
                .and_then(|e| e.to_str())
                .map_or(AudioFormat::Unknown, AudioFormat::hint_from_extension))
        }

        fn capabilities(&self, format: AudioFormat) -> FormatCapabilities {
            FormatCapabilities {
                format,
                can_read: true,
                can_write: true,
                supported_tags: Vec::new(),
                supports_artwork: true,
                supports_multiple_artworks: true,
                supports_custom_fields: true,
            }
        }

        fn read_file(&self, id: FileId, path: &Path) -> Result<AudioFile, CoreError> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("corrupt"))
            {
                return Err(CoreError::MetadataBackend {
                    path: path.to_path_buf(),
                    message: "corrupt fixture".to_owned(),
                });
            }
            let fmt = self.probe_format(path)?;
            Ok(AudioFile::new(
                id,
                path.to_path_buf(),
                fmt,
                Some(TagFormat::VorbisComments),
                AudioProperties::default(),
                TrackMetadata::default(),
                DiskSnapshot::default(),
            ))
        }
    }

    #[test]
    fn scans_recursively_skips_hidden_and_reports_errors() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("album")).expect("mkdir");
        fs::create_dir_all(dir.path().join(".hidden")).expect("mkdir hidden");
        fs::write(dir.path().join("01.flac"), b"x").expect("write");
        fs::write(dir.path().join("album/02.mp3"), b"x").expect("write");
        fs::write(dir.path().join("album/corrupt.flac"), b"x").expect("write");
        fs::write(dir.path().join("album/readme.txt"), b"x").expect("write");
        fs::write(dir.path().join(".hidden/secret.flac"), b"x").expect("write");

        let cancel = CancellationFlag::new();
        let reader = MockReader::new();
        let res = scan_directory_parallel(
            dir.path(),
            &ScanOptions::default(),
            &reader,
            &cancel,
            |_| {},
        )
        .expect("scan ok");

        assert_eq!(res.discovered_count, 3);
        assert_eq!(res.files.len(), 2);
        assert_eq!(res.errors.len(), 1);
        assert!(!res.cancelled);

        // Non-recursive only sees top-level 01.flac
        let shallow = scan_directory_parallel(
            dir.path(),
            &ScanOptions {
                recursive: false,
                ..ScanOptions::default()
            },
            &reader,
            &cancel,
            |_| {},
        )
        .expect("shallow scan");
        assert_eq!(shallow.files.len(), 1);
    }

    #[test]
    fn streaming_scan_uses_cache_hits_and_skips_reader() {
        let dir = tempdir().expect("tempdir");
        let p1 = dir.path().join("01.flac");
        let p2 = dir.path().join("02.flac");
        fs::write(&p1, b"abc").expect("w1");
        fs::write(&p2, b"def").expect("w2");

        let reader = MockReader::new();
        let cancel = CancellationFlag::new();
        let mut batches = Vec::new();
        let res = scan_directory_streaming(
            dir.path(),
            &ScanOptions::default(),
            &reader,
            &cancel,
            |path, snap, id| {
                if path == p1 {
                    Some(AudioFile::new(
                        id,
                        path.to_path_buf(),
                        AudioFormat::Flac,
                        Some(TagFormat::VorbisComments),
                        AudioProperties::default(),
                        TrackMetadata {
                            title: Some("From Cache".to_owned()),
                            ..TrackMetadata::default()
                        },
                        snap.cloned().unwrap_or_default(),
                    ))
                } else {
                    None
                }
            },
            |b| batches.push(b),
        )
        .expect("streaming scan");

        assert_eq!(res.files.len(), 2);
        // Only p2 should have triggered reader.read_file!
        assert_eq!(reader.reads.load(Ordering::Relaxed), 1);
        assert_eq!(batches.last().expect("batch").cache_hits, 1);
        assert!(batches.last().expect("batch").is_final);
    }

    #[test]
    fn respects_cancellation_flag() {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("01.flac"), b"x").expect("write");

        let cancel = CancellationFlag::new();
        cancel.cancel();
        let reader = MockReader::new();
        let res = scan_directory_parallel(
            dir.path(),
            &ScanOptions::default(),
            &reader,
            &cancel,
            |_| {},
        )
        .expect("cancelled scan");
        assert!(res.cancelled);
        assert_eq!(res.files, Vec::new());
    }
}
