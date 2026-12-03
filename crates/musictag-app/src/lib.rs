//! Application orchestration layer for **MusicTag**.
//!
//! Coordinates library indexing, sorting/filtering, batch operations,
//! pattern-based tagging & renaming, bounded transactional undo/redo,
//! and cross-platform TOML configuration completely independently of the GUI.

pub mod batch;
pub mod cache;
pub mod config;
pub mod exchange;
pub mod history;
pub mod library;
pub mod service;

pub use batch::{BatchCommitReport, BatchDiffEntry, BatchFieldPatch, FieldUpdate, TextTargetField};
pub use cache::{CachedAudioEntry, LibraryCache};
pub use config::{
    AppConfig, ArtworkConfig, ConfigStore, FillTagConfig, MAX_RECENT_DIRECTORIES,
    ProcessFieldsConfig, ProviderConfig, ScanPerformanceConfig, TaggingPreset, ThemeMode,
};
pub use exchange::{
    MetadataExportRecord, export_metadata_csv, export_metadata_json, import_metadata_csv,
    import_metadata_json,
};
pub use history::{DEFAULT_MAX_HISTORY, EditTransaction, FileChangeRecord, UndoHistory};
pub use library::{LibraryFilter, LibraryIndex, QuickFilter, SortDirection, SortField};
pub use musictag_core as core;
pub use musictag_filesystem as filesystem;
pub use musictag_metadata as metadata;
pub use service::MusicTagApp;
