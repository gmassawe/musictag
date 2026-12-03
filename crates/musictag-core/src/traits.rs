//! Infrastructure port traits enforcing MusicTag's hexagonal boundaries.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::model::{
    Artwork, AudioFile, AudioFormat, DiskSnapshot, FileId, FormatCapabilities, TrackMetadata,
};

/// Options controlling how [`MetadataReader`] reads an audio file from disk or network storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadOptions {
    /// Parse embedded cover art binary payloads (`false` skips artwork transfer on bulk/SMB scans).
    pub read_cover_art: bool,
    /// Parse technical audio stream properties (duration, bitrate, sample rate).
    pub read_properties: bool,
    /// `BufReader` buffer capacity in bytes to coalesce small reads over SMB/NFS/FUSE.
    pub buffer_size_bytes: usize,
}

impl ReadOptions {
    /// Full metadata read including embedded artwork and audio properties (`64 KiB` buffer).
    pub const fn full() -> Self {
        Self {
            read_cover_art: true,
            read_properties: true,
            buffer_size_bytes: 64 * 1024,
        }
    }

    /// Fast scan mode skipping embedded artwork transfer (`128 KiB` read buffer for SMB/NAS).
    pub const fn fast_scan() -> Self {
        Self {
            read_cover_art: false,
            read_properties: true,
            buffer_size_bytes: 128 * 1024,
        }
    }
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self::full()
    }
}

/// Preferred ID3v2 specification version when writing MP3/WAV/AIFF ID3 tags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Id3v2Version {
    /// ID3v2.3 (UTF-16 / ISO-8859-1; maximum compatibility with older hardware players).
    V23,
    /// ID3v2.4 (UTF-8 native; modern default).
    #[default]
    V24,
}

/// Explicit metadata write configuration passed to [`MetadataWriter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct WriteOptions {
    /// Target ID3v2 version for formats using ID3v2 tags.
    pub id3v2_version: Id3v2Version,
    /// Also write an ID3v1 tag when saving MP3 files.
    pub write_id3v1: bool,
    /// Preserve unknown/unmapped frames and vendor atoms in the target container.
    pub preserve_unknown_fields: bool,
    /// Restore the file's original modification timestamp after saving.
    pub preserve_mtime: bool,
    /// Bypass external-modification conflict checks when explicitly confirmed by the user.
    pub force_overwrite_external_changes: bool,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            id3v2_version: Id3v2Version::V24,
            write_id3v1: false,
            preserve_unknown_fields: true,
            preserve_mtime: false,
            force_overwrite_external_changes: false,
        }
    }
}

/// Port for probing audio formats and reading metadata from disk.
pub trait MetadataReader: Send + Sync {
    /// Probes an audio file (by content magic bytes with extension fallback) to identify format.
    fn probe_format(&self, path: &Path) -> Result<AudioFormat, CoreError>;

    /// Returns verified capabilities for a given [`AudioFormat`].
    fn capabilities(&self, format: AudioFormat) -> FormatCapabilities;

    /// Reads stream properties, tags, and a filesystem snapshot for a single audio file.
    fn read_file(&self, id: FileId, path: &Path) -> Result<AudioFile, CoreError>;

    /// Reads an audio file with explicit [`ReadOptions`] and an optional pre-captured
    /// [`DiskSnapshot`] (avoiding duplicate `stat` syscalls over network mounts).
    fn read_file_with_options(
        &self,
        id: FileId,
        path: &Path,
        _snapshot: Option<DiskSnapshot>,
        _options: ReadOptions,
    ) -> Result<AudioFile, CoreError> {
        self.read_file(id, path)
    }

    /// Lazily reads only embedded artwork for `path` (used to hydrate tracks scanned without art).
    fn read_artworks(&self, path: &Path) -> Result<Vec<Artwork>, CoreError> {
        Ok(self.read_file(FileId(0), path)?.metadata.artworks)
    }
}

/// Port for safely persisting metadata updates back to disk.
pub trait MetadataWriter: Send + Sync {
    /// Writes updated metadata to `path`, verifying `expected_snapshot` unless forced,
    /// and returns the refreshed [`DiskSnapshot`] after the atomic commit.
    fn write_file(
        &self,
        path: &Path,
        metadata: &TrackMetadata,
        expected_snapshot: &DiskSnapshot,
        options: &WriteOptions,
    ) -> Result<DiskSnapshot, CoreError>;
}

/// Port for safe filesystem inspections and renames.
pub trait FileSystemPort: Send + Sync {
    /// Captures the current [`DiskSnapshot`] for `path`.
    fn stat_snapshot(&self, path: &Path) -> Result<DiskSnapshot, CoreError>;

    /// Renames `from` to `to`, handling case-only renames safely and refusing silent overwrites.
    fn rename_path(&self, from: &Path, to: &Path) -> Result<(), CoreError>;
}
