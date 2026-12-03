//! Core domain layer for **MusicTag**.
//!
//! This crate defines audio file and metadata domain models, validation rules,
//! UTF-8-safe text transformations, standard ID3v1 genre lookups, typed domain
//! errors, and infrastructure trait ports.
//!
//! By design, `musictag-core` has zero dependency on any GUI toolkit,
//! filesystem I/O, network client, or binary metadata parser.

pub mod cleanup;
pub mod error;
pub mod genres;
pub mod model;
pub mod text;
pub mod traits;
pub mod validation;

pub use cleanup::{CompilationTitleSplit, TagCleanupOptions, clean_track_metadata};
pub use error::CoreError;
pub use model::{
    Artwork, ArtworkType, AudioFile, AudioFormat, AudioProperties, CustomField, DirtyState,
    DiscNumber, DiskSnapshot, FileId, FormatCapabilities, ImageFormat, MusicBrainzIds, ReleaseDate,
    TagFormat, TrackMetadata, TrackNumber,
};
pub use text::{
    CaseMode, FindReplaceRule, TextTransformOptions, WhitespaceMode, apply_text_transform,
    is_roman_numeral, sanitize_filename,
};
pub use traits::{
    FileSystemPort, Id3v2Version, MetadataReader, MetadataWriter, ReadOptions, WriteOptions,
};
pub use validation::{ValidationIssue, ValidationSeverity, validate_filename, validate_metadata};
