//! Filesystem scanning, network-share detection, filename pattern engine, and safe renamer.
//!
//! Provides:
//! - Automatic SMB/NFS/FUSE mount detection and scan tuning ([`network`]).
//! - Parallel `jwalk` + `rayon` directory traversal with single-`stat` reuse, cache hooks,
//!   cooperative cancellation, and progressive batch streaming ([`scanner`]).
//! - Bidirectional tag-from-filename and filename-from-tag pattern templates supporting both
//!   legacy `%a`..`%z` and readable `{artist}`..`{title}` tokens ([`pattern`]).
//! - Conflict-checked batch renaming with two-phase swap handling, case-only rename safety,
//!   and rollback recovery ([`renamer`]).

pub mod network;
pub mod pattern;
pub mod renamer;
pub mod scanner;

pub use musictag_core::{DiskSnapshot, FileSystemPort};
pub use network::{StorageProfile, classify_from_proc_mounts, detect_storage_profile};
pub use pattern::{
    DEFAULT_RENAME_PATTERNS, DEFAULT_TAG_PATTERNS, ExtensionCase, PatternSegment, PatternTemplate,
    PatternToken, RenderOptions,
};
pub use renamer::{
    BatchItemOutcome, BatchItemStatus, BatchOperationReport, CompletedRename, LocalFileSystem,
    RenameConflict, RenamePlanItem, RenamePreview, execute_batch_renames, plan_batch_renames,
    rollback_renames,
};
pub use scanner::{
    CancellationFlag, DiscoveredEntry, ScanBatch, ScanErrorEntry, ScanOptions, ScanProgress,
    ScanResult, discover_audio_entries, discover_audio_paths, scan_directory_parallel,
    scan_directory_streaming,
};
