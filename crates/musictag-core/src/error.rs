//! Typed domain errors for MusicTag.

use std::path::PathBuf;

use thiserror::Error;

/// Domain-level error type shared across MusicTag layers.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Failed to parse a release date string.
    #[error("invalid release date '{input}': expected YYYY, YYYY-MM, or YYYY-MM-DD")]
    InvalidReleaseDate {
        /// The raw input string that failed parsing.
        input: String,
    },

    /// Failed to parse a numeric track or disc pair.
    #[error("invalid {field} value '{input}'")]
    InvalidNumberPair {
        /// Field name (`track` or `disc`).
        field: &'static str,
        /// The raw input string that failed parsing.
        input: String,
    },

    /// Regular expression compilation error during text transformation or search.
    #[error("invalid regular expression '{pattern}': {source}")]
    InvalidRegex {
        /// User-supplied regex pattern.
        pattern: String,
        /// Underlying regex engine error.
        #[source]
        source: regex::Error,
    },

    /// Audio format is recognized or unrecognized but not supported for the requested action.
    #[error("unsupported audio format for '{path}': {reason}")]
    UnsupportedFormat {
        /// Target file path.
        path: PathBuf,
        /// Explanation of why the format or operation is unsupported.
        reason: String,
    },

    /// Target file changed on disk since it was loaded into memory.
    #[error("file '{path}' was modified externally since it was loaded")]
    ExternallyModified {
        /// Target file path.
        path: PathBuf,
    },

    /// Target file is read-only and cannot be written.
    #[error("file '{path}' is read-only")]
    ReadOnlyFile {
        /// Target file path.
        path: PathBuf,
    },

    /// Two or more operations target the same destination filename.
    #[error("filename conflict at destination '{path}'")]
    FilenameConflict {
        /// Conflicting destination path.
        path: PathBuf,
    },

    /// Underlying metadata engine failure.
    #[error("metadata operation failed for '{path}': {message}")]
    MetadataBackend {
        /// Target file path.
        path: PathBuf,
        /// Actionable backend error message.
        message: String,
    },

    /// Filesystem operation failure.
    #[error("filesystem operation failed for '{path}': {message}")]
    Filesystem {
        /// Target file path.
        path: PathBuf,
        /// Actionable filesystem error message.
        message: String,
    },
}
