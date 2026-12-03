//! Audio metadata engine for **MusicTag**.
//!
//! Powered by pure-Rust `lofty` for content-probed metadata reading and writing,
//! `image` for embedded album artwork processing, and sibling-temp atomic replacement
//! with external-modification conflict protection (see `ADR-0002` and `ADR-0004`).

pub mod artwork;
pub mod capabilities;
pub mod engine;
pub mod snapshot;

pub use artwork::{
    TargetImageFormat, convert_artwork, extract_artwork_to_path, inspect_dimensions,
    load_artwork_from_path, resize_artwork,
};
pub use capabilities::format_capabilities;
pub use engine::LoftyMetadataEngine;
pub use musictag_core::{
    AudioFile, AudioFormat, FormatCapabilities, MetadataReader, MetadataWriter, WriteOptions,
};
pub use snapshot::{capture_snapshot, resolve_target_path, verify_snapshot_unchanged};
