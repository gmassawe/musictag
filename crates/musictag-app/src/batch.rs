//! Batch editing patches, text-transform targets, before/after diff previews, and commit reports.

use std::path::PathBuf;

use musictag_core::{Artwork, FileId, ReleaseDate, TrackMetadata};
use musictag_filesystem::{BatchOperationReport, RenamePreview};
use serde::{Deserialize, Serialize};

/// Tri-state field patch for multi-file batch updates (`Unchanged`, `Set(T)`, or `Clear`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldUpdate<T> {
    /// Do not modify this field on target files.
    #[default]
    Unchanged,
    /// Set this field to a new value across all target files.
    Set(T),
    /// Clear this field across all target files.
    Clear,
}

/// Shared metadata patch applied simultaneously across multiple selected files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchFieldPatch {
    /// Optional title update.
    pub title: FieldUpdate<String>,
    /// Optional artists update.
    pub artists: FieldUpdate<Vec<String>>,
    /// Optional album update.
    pub album: FieldUpdate<String>,
    /// Optional album artists update.
    pub album_artists: FieldUpdate<Vec<String>>,
    /// Optional genres update.
    pub genres: FieldUpdate<Vec<String>>,
    /// Optional release date update.
    pub release_date: FieldUpdate<ReleaseDate>,
    /// Optional composers update.
    pub composers: FieldUpdate<Vec<String>>,
    /// Optional comment update.
    pub comment: FieldUpdate<String>,
    /// Optional publisher update.
    pub publisher: FieldUpdate<String>,
    /// Optional copyright update.
    pub copyright: FieldUpdate<String>,
    /// Optional embedded artworks update.
    pub artworks: FieldUpdate<Vec<Artwork>>,
}

impl BatchFieldPatch {
    /// Applies this patch to a cloned copy of `base` and returns the resulting metadata.
    pub fn apply_to(&self, base: &TrackMetadata) -> TrackMetadata {
        let mut next = base.clone();
        apply_opt(&mut next.title, &self.title);
        apply_vec(&mut next.artists, &self.artists);
        apply_opt(&mut next.album, &self.album);
        apply_vec(&mut next.album_artists, &self.album_artists);
        apply_vec(&mut next.genres, &self.genres);
        apply_opt(&mut next.release_date, &self.release_date);
        apply_vec(&mut next.composers, &self.composers);
        apply_opt(&mut next.comment, &self.comment);
        apply_opt(&mut next.publisher, &self.publisher);
        apply_opt(&mut next.copyright, &self.copyright);
        apply_vec(&mut next.artworks, &self.artworks);
        next
    }
}

fn apply_opt<T: Clone>(slot: &mut Option<T>, update: &FieldUpdate<T>) {
    match update {
        FieldUpdate::Unchanged => {}
        FieldUpdate::Set(v) => *slot = Some(v.clone()),
        FieldUpdate::Clear => *slot = None,
    }
}

fn apply_vec<T: Clone>(slot: &mut Vec<T>, update: &FieldUpdate<Vec<T>>) {
    match update {
        FieldUpdate::Unchanged => {}
        FieldUpdate::Set(v) => slot.clone_from(v),
        FieldUpdate::Clear => slot.clear(),
    }
}

/// Text fields eligible for batch case/whitespace/find-and-replace processing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextTargetField {
    /// Track title.
    Title,
    /// All artist entries.
    Artists,
    /// Album title.
    Album,
    /// All album artist entries.
    AlbumArtists,
    /// All genre entries.
    Genres,
    /// Comment text.
    Comment,
    /// All composer entries.
    Composers,
    /// Original artist.
    OriginalArtist,
    /// Copyright string.
    Copyright,
    /// Publisher / label.
    Publisher,
}

/// Before-and-after diff entry produced for previews and comparison dialogs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchDiffEntry {
    /// Target audio file ID.
    pub file_id: FileId,
    /// Current path on disk.
    pub current_path: PathBuf,
    /// Proposed new path (if changed).
    pub proposed_path: Option<PathBuf>,
    /// Names of metadata fields that differ.
    pub changed_fields: Vec<&'static str>,
    /// Metadata before the change.
    pub before: TrackMetadata,
    /// Metadata after the change.
    pub after: TrackMetadata,
}

/// Aggregated result of committing modified metadata and staged renames to disk.
#[derive(Debug, Clone, Default)]
pub struct BatchCommitReport {
    /// Number of files whose tags were written to disk.
    pub saved_tags: usize,
    /// Number of files skipped because they had no unsaved changes.
    pub skipped: usize,
    /// Per-file tag write or validation failures (does not abort remaining files).
    pub tag_failures: Vec<(FileId, PathBuf, String)>,
    /// Detailed conflict-checked rename execution report (including rollback journal).
    pub rename_report: BatchOperationReport,
    /// Rename conflicts that prevented one or more staged renames from running.
    pub rename_preview: RenamePreview,
}

impl BatchCommitReport {
    /// Total number of failed tag writes and failed renames.
    pub fn total_failures(&self) -> usize {
        self.tag_failures.len() + self.rename_report.failed
    }
}
