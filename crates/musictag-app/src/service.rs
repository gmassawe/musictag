//! GUI-independent application controller orchestrating scanning, batch editing,
//! previews, transactional undo/redo, and safe disk commits.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use musictag_core::{
    Artwork, AudioFile, CoreError, FileId, FileSystemPort, MetadataReader, MetadataWriter,
    TagCleanupOptions, TextTransformOptions, TrackMetadata, WhitespaceMode, WriteOptions,
    apply_text_transform, clean_track_metadata,
};
use musictag_filesystem::{
    BatchOperationReport, CancellationFlag, PatternTemplate, RenamePlanItem, RenamePreview,
    RenderOptions, ScanOptions, ScanProgress, ScanResult, execute_batch_renames,
    plan_batch_renames, scan_directory_parallel,
};

use crate::batch::{BatchCommitReport, BatchDiffEntry, BatchFieldPatch, TextTargetField};
use crate::config::AppConfig;
use crate::exchange::MetadataExportRecord;
use crate::history::{EditTransaction, FileChangeRecord, UndoHistory};
use crate::library::{LibraryFilter, LibraryIndex, SortDirection, SortField};

/// Main GUI-independent application service owning library state, undo/redo, and configuration.
pub struct MusicTagApp<R, W, F> {
    reader: R,
    writer: W,
    fs_port: F,
    config: AppConfig,
    library: LibraryIndex,
    history: UndoHistory,
}

impl<R, W, F> MusicTagApp<R, W, F>
where
    R: MetadataReader + Sync,
    W: MetadataWriter,
    F: FileSystemPort,
{
    /// Constructs a new [`MusicTagApp`] with injected infrastructure ports and configuration.
    pub fn new(reader: R, writer: W, fs_port: F, config: AppConfig) -> Self {
        Self {
            reader,
            writer,
            fs_port,
            config,
            library: LibraryIndex::new(),
            history: UndoHistory::default(),
        }
    }

    /// Read-only access to the loaded [`LibraryIndex`].
    pub const fn library(&self) -> &LibraryIndex {
        &self.library
    }

    /// Read-only access to [`UndoHistory`].
    pub const fn history(&self) -> &UndoHistory {
        &self.history
    }

    /// Read-only access to [`AppConfig`].
    pub const fn config(&self) -> &AppConfig {
        &self.config
    }

    /// Mutable access to [`AppConfig`].
    pub const fn config_mut(&mut self) -> &mut AppConfig {
        &mut self.config
    }

    /// Queries the library with active filters and sort criteria.
    pub fn query_files(
        &self,
        filter: &LibraryFilter,
        sort_field: SortField,
        direction: SortDirection,
    ) -> Vec<FileId> {
        self.library.query(filter, sort_field, direction)
    }

    /// Scans `root` in parallel, replaces the active library index, resets undo history,
    /// and records `root` in `recent_directories`.
    pub fn open_directory<P>(
        &mut self,
        root: &Path,
        cancel: &CancellationFlag,
        on_progress: P,
    ) -> Result<ScanResult, CoreError>
    where
        P: Fn(ScanProgress) + Sync,
    {
        let scan_opts = ScanOptions {
            recursive: self.config.scan_recursive,
            include_hidden: self.config.show_hidden,
            ..ScanOptions::default()
        };

        let result = scan_directory_parallel(root, &scan_opts, &self.reader, cancel, on_progress)?;
        if !result.cancelled {
            self.replace_library_files(root.to_path_buf(), result.files.clone());
        }
        Ok(result)
    }

    /// Replaces the loaded library index directly from a pre-scanned set of files,
    /// resetting undo history and updating recent directories.
    pub fn replace_library_files(&mut self, root: PathBuf, files: Vec<AudioFile>) {
        self.library.replace_all(root.clone(), files);
        self.history.clear();
        self.config.record_recent_directory(root);
    }

    /// Starts a progressive streaming load for `root`, clearing existing files & undo history.
    pub fn begin_streaming_directory(&mut self, root: PathBuf) {
        self.library.begin_streaming_load(root.clone());
        self.history.clear();
        self.config.record_recent_directory(root);
    }

    /// Appends a streamed batch of discovered audio files into the live library index.
    pub fn append_scanned_batch(&mut self, files: Vec<AudioFile>) {
        self.library.append_files(files);
    }

    /// Hydrates lazily-deferred embedded artwork for `file_id` synchronously from its reader.
    pub fn hydrate_file_artworks(&mut self, file_id: FileId) -> Result<bool, CoreError> {
        let Some(file) = self.library.get(file_id) else {
            return Ok(false);
        };
        if file.artwork_loaded {
            return Ok(false);
        }
        let path = file.path.clone();
        let artworks = self.reader.read_artworks(&path)?;
        if let Some(file_mut) = self.library.get_mut(file_id) {
            file_mut.hydrate_artworks(artworks);
            return Ok(true);
        }
        Ok(false)
    }

    /// Applies asynchronously-loaded artwork onto `file_id` without disturbing unsaved edits.
    pub fn apply_hydrated_artworks(&mut self, file_id: FileId, artworks: Vec<Artwork>) {
        if let Some(file) = self.library.get_mut(file_id) {
            file.hydrate_artworks(artworks);
        }
    }

    /// Updates a single file's working metadata and records an undo transaction.
    pub fn update_file_metadata(
        &mut self,
        file_id: FileId,
        new_metadata: TrackMetadata,
        label: impl Into<String>,
    ) -> bool {
        let Some(file) = self.library.get_mut(file_id) else {
            return false;
        };
        if file.metadata == new_metadata {
            return false;
        }

        let record = FileChangeRecord {
            file_id,
            before_metadata: file.metadata.clone(),
            after_metadata: new_metadata.clone(),
            before_pending_path: file.pending_path.clone(),
            after_pending_path: file.pending_path.clone(),
        };
        file.metadata = new_metadata;
        self.history.push(EditTransaction {
            label: label.into(),
            changes: vec![record],
        });
        true
    }

    /// Applies a [`BatchFieldPatch`] across `file_ids` as one atomic undoable transaction.
    pub fn apply_batch_patch(
        &mut self,
        file_ids: &[FileId],
        patch: &BatchFieldPatch,
        label: impl Into<String>,
    ) -> usize {
        let mut changes = Vec::new();
        for &id in file_ids {
            if let Some(file) = self.library.get_mut(id) {
                let next = patch.apply_to(&file.metadata);
                if next != file.metadata {
                    changes.push(FileChangeRecord {
                        file_id: id,
                        before_metadata: file.metadata.clone(),
                        after_metadata: next.clone(),
                        before_pending_path: file.pending_path.clone(),
                        after_pending_path: file.pending_path.clone(),
                    });
                    file.metadata = next;
                }
            }
        }
        let modified = changes.len();
        self.history.push(EditTransaction {
            label: label.into(),
            changes,
        });
        modified
    }

    /// Assigns sequential track numbers across `file_ids` (optionally resetting per directory
    /// and updating `track.total`).
    pub fn auto_number_tracks(
        &mut self,
        file_ids: &[FileId],
        start_at: u32,
        set_total: bool,
        reset_per_directory: bool,
    ) -> usize {
        let mut groups: BTreeMap<PathBuf, Vec<FileId>> = BTreeMap::new();
        for &id in file_ids {
            if let Some(file) = self.library.get(id) {
                let key = if reset_per_directory {
                    file.path
                        .parent()
                        .map_or_else(PathBuf::new, Path::to_path_buf)
                } else {
                    PathBuf::new()
                };
                groups.entry(key).or_default().push(id);
            }
        }

        let mut changes = Vec::new();
        for ids in groups.values() {
            let group_total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
            for (offset, &id) in ids.iter().enumerate() {
                if let Some(file) = self.library.get_mut(id) {
                    let mut next = file.metadata.clone();
                    next.track.number =
                        Some(start_at.saturating_add(u32::try_from(offset).unwrap_or(0)));
                    if set_total {
                        next.track.total = Some(group_total);
                    }
                    if next != file.metadata {
                        changes.push(FileChangeRecord {
                            file_id: id,
                            before_metadata: file.metadata.clone(),
                            after_metadata: next.clone(),
                            before_pending_path: file.pending_path.clone(),
                            after_pending_path: file.pending_path.clone(),
                        });
                        file.metadata = next;
                    }
                }
            }
        }

        let modified = changes.len();
        self.history.push(EditTransaction {
            label: format!("Auto-number {modified} track(s)"),
            changes,
        });
        modified
    }

    /// Applies UTF-8-safe text transformations to selected fields across `file_ids`.
    pub fn apply_text_transform_batch(
        &mut self,
        file_ids: &[FileId],
        fields: &[TextTargetField],
        options: &TextTransformOptions,
    ) -> Result<usize, CoreError> {
        let mut changes = Vec::new();
        for &id in file_ids {
            let Some(file) = self.library.get_mut(id) else {
                continue;
            };
            let next = transform_metadata_fields(&file.metadata, fields, options)?;
            if next != file.metadata {
                changes.push(FileChangeRecord {
                    file_id: id,
                    before_metadata: file.metadata.clone(),
                    after_metadata: next.clone(),
                    before_pending_path: file.pending_path.clone(),
                    after_pending_path: file.pending_path.clone(),
                });
                file.metadata = next;
            }
        }

        let modified = changes.len();
        self.history.push(EditTransaction {
            label: format!("Process text fields on {modified} file(s)"),
            changes,
        });
        Ok(modified)
    }

    /// Runs bulk tag cleanup (website/handle spam removal, artist prefix/track-number cleanup,
    /// compilation title splitting, and optional field clearing) across `file_ids` as one
    /// atomic undoable transaction.
    pub fn apply_tag_cleanup_batch(
        &mut self,
        file_ids: &[FileId],
        options: &TagCleanupOptions,
    ) -> usize {
        let mut changes = Vec::new();
        for &id in file_ids {
            let Some(file) = self.library.get_mut(id) else {
                continue;
            };
            let (next, was_modified) = clean_track_metadata(&file.metadata, options);
            if was_modified {
                changes.push(FileChangeRecord {
                    file_id: id,
                    before_metadata: file.metadata.clone(),
                    after_metadata: next.clone(),
                    before_pending_path: file.pending_path.clone(),
                    after_pending_path: file.pending_path.clone(),
                });
                file.metadata = next;
            }
        }

        let modified = changes.len();
        self.history.push(EditTransaction {
            label: format!("Clean up tags on {modified} file(s)"),
            changes,
        });
        modified
    }

    /// Applies precomputed `(FileId, TrackMetadata)` updates (e.g. from a parallel background
    /// cleanup worker) as a single atomic undoable transaction.
    pub fn apply_precomputed_metadata_changes(
        &mut self,
        label: impl Into<String>,
        updates: Vec<(FileId, TrackMetadata)>,
    ) -> usize {
        let mut changes = Vec::with_capacity(updates.len());
        for (id, next) in updates {
            let Some(file) = self.library.get_mut(id) else {
                continue;
            };
            if next != file.metadata {
                changes.push(FileChangeRecord {
                    file_id: id,
                    before_metadata: file.metadata.clone(),
                    after_metadata: next.clone(),
                    before_pending_path: file.pending_path.clone(),
                    after_pending_path: file.pending_path.clone(),
                });
                file.metadata = next;
            }
        }
        let modified = changes.len();
        if modified > 0 {
            self.history.push(EditTransaction {
                label: label.into(),
                changes,
            });
        }
        modified
    }

    /// Generates a before/after diff preview of filling tags from filenames using `template`.
    pub fn preview_tags_from_filenames(
        &self,
        file_ids: &[FileId],
        template: &PatternTemplate,
        overwrite_existing: bool,
        whitespace_mode: WhitespaceMode,
    ) -> Result<Vec<BatchDiffEntry>, CoreError> {
        let mut diffs = Vec::new();
        for &id in file_ids {
            let Some(file) = self.library.get(id) else {
                continue;
            };
            if let Some(after) = template.extract_from_path(
                file.effective_path(),
                &file.metadata,
                overwrite_existing,
                whitespace_mode,
            )? {
                let changed_fields = file.metadata.changed_fields(&after);
                if !changed_fields.is_empty() {
                    diffs.push(BatchDiffEntry {
                        file_id: id,
                        current_path: file.path.clone(),
                        proposed_path: None,
                        changed_fields,
                        before: file.metadata.clone(),
                        after,
                    });
                }
            }
        }
        Ok(diffs)
    }

    /// Applies tag extraction from filenames across `file_ids` as one undoable transaction.
    pub fn apply_tags_from_filenames(
        &mut self,
        file_ids: &[FileId],
        template: &PatternTemplate,
        overwrite_existing: bool,
        whitespace_mode: WhitespaceMode,
    ) -> Result<usize, CoreError> {
        let diffs = self.preview_tags_from_filenames(
            file_ids,
            template,
            overwrite_existing,
            whitespace_mode,
        )?;
        let mut changes = Vec::with_capacity(diffs.len());
        for diff in diffs {
            if let Some(file) = self.library.get_mut(diff.file_id) {
                changes.push(FileChangeRecord {
                    file_id: diff.file_id,
                    before_metadata: diff.before,
                    after_metadata: diff.after.clone(),
                    before_pending_path: file.pending_path.clone(),
                    after_pending_path: file.pending_path.clone(),
                });
                file.metadata = diff.after;
            }
        }
        let count = changes.len();
        self.history.push(EditTransaction {
            label: format!("Fill tags from filenames ({count} file(s))"),
            changes,
        });
        Ok(count)
    }

    /// Generates a conflict-checked rename preview from tags using `template`.
    pub fn preview_rename_from_tags(
        &self,
        file_ids: &[FileId],
        template: &PatternTemplate,
        render_options: &RenderOptions,
    ) -> Result<RenamePreview, CoreError> {
        let root = self.library.root().map(PathBuf::as_path);
        let mut plan = Vec::with_capacity(file_ids.len());
        for &id in file_ids {
            if let Some(file) = self.library.get(id) {
                let dest = template.render_destination_path(
                    &file.path,
                    root,
                    &file.metadata,
                    render_options,
                )?;
                plan.push(RenamePlanItem {
                    file_id: id,
                    from: file.path.clone(),
                    to: dest,
                });
            }
        }
        Ok(plan_batch_renames(&plan))
    }

    /// Stages conflict-free renames onto `AudioFile::pending_path` as an undoable transaction.
    pub fn stage_rename_from_tags(
        &mut self,
        file_ids: &[FileId],
        template: &PatternTemplate,
        render_options: &RenderOptions,
    ) -> Result<RenamePreview, CoreError> {
        let preview = self.preview_rename_from_tags(file_ids, template, render_options)?;
        let mut changes = Vec::new();
        for op in &preview.operations {
            if let Some(file) = self.library.get_mut(op.file_id) {
                let next_pending = Some(op.to.clone());
                if file.pending_path != next_pending {
                    changes.push(FileChangeRecord {
                        file_id: op.file_id,
                        before_metadata: file.metadata.clone(),
                        after_metadata: file.metadata.clone(),
                        before_pending_path: file.pending_path.clone(),
                        after_pending_path: next_pending.clone(),
                    });
                    file.pending_path = next_pending;
                }
            }
        }
        if !changes.is_empty() {
            let count = changes.len();
            self.history.push(EditTransaction {
                label: format!("Stage rename for {count} file(s)"),
                changes,
            });
        }
        Ok(preview)
    }

    /// Clears all tag fields on `file_ids` as one undoable transaction.
    pub fn clear_tags(&mut self, file_ids: &[FileId]) -> usize {
        let mut changes = Vec::new();
        for &id in file_ids {
            if let Some(file) = self.library.get_mut(id)
                && (!file.metadata.is_empty() || !file.artwork_loaded)
            {
                changes.push(FileChangeRecord {
                    file_id: id,
                    before_metadata: file.metadata.clone(),
                    after_metadata: TrackMetadata::default(),
                    before_pending_path: file.pending_path.clone(),
                    after_pending_path: file.pending_path.clone(),
                });
                file.metadata = TrackMetadata::default();
                // User explicitly requested clearing all tags including artwork.
                file.artwork_loaded = true;
            }
        }
        let count = changes.len();
        self.history.push(EditTransaction {
            label: format!("Clear tags on {count} file(s)"),
            changes,
        });
        count
    }

    /// Reverts working metadata and pending renames for `file_ids` back to on-disk baselines.
    pub fn revert_files(&mut self, file_ids: &[FileId]) -> usize {
        let mut changes = Vec::new();
        for &id in file_ids {
            if let Some(file) = self.library.get_mut(id)
                && file.has_unsaved_changes()
            {
                changes.push(FileChangeRecord {
                    file_id: id,
                    before_metadata: file.metadata.clone(),
                    after_metadata: file.original_metadata.clone(),
                    before_pending_path: file.pending_path.clone(),
                    after_pending_path: None,
                });
                file.revert();
            }
        }
        let count = changes.len();
        self.history.push(EditTransaction {
            label: format!("Revert {count} file(s)"),
            changes,
        });
        count
    }

    /// Undoes the most recent atomic [`EditTransaction`], returning its label.
    pub fn undo(&mut self) -> Option<String> {
        let tx = self.history.pop_undo()?;
        for record in &tx.changes {
            if let Some(file) = self.library.get_mut(record.file_id) {
                file.metadata = record.before_metadata.clone();
                file.pending_path.clone_from(&record.before_pending_path);
            }
        }
        Some(tx.label)
    }

    /// Redoes the most recently undone [`EditTransaction`], returning its label.
    pub fn redo(&mut self) -> Option<String> {
        let tx = self.history.pop_redo()?;
        for record in &tx.changes {
            if let Some(file) = self.library.get_mut(record.file_id) {
                file.metadata = record.after_metadata.clone();
                file.pending_path.clone_from(&record.after_pending_path);
            }
        }
        Some(tx.label)
    }

    /// Applies imported CSV/JSON metadata records onto matching loaded files (by full path
    /// or filename) as a single atomic undoable transaction.
    pub fn apply_imported_records(&mut self, records: &[MetadataExportRecord]) -> usize {
        let mut changes = Vec::new();
        let all_ids: Vec<FileId> = self.library.all_files().iter().map(|f| f.id).collect();

        for rec in records {
            let rec_path = Path::new(&rec.path);
            let matched_id = all_ids.iter().copied().find(|&id| {
                self.library.get(id).is_some_and(|f| {
                    f.path == rec_path
                        || (rec_path.file_name().is_some()
                            && f.path.file_name() == rec_path.file_name())
                })
            });

            if let Some(id) = matched_id
                && let Some(file) = self.library.get_mut(id)
            {
                let next = rec.apply_onto(&file.metadata);
                if next != file.metadata {
                    changes.push(FileChangeRecord {
                        file_id: id,
                        before_metadata: file.metadata.clone(),
                        after_metadata: next.clone(),
                        before_pending_path: file.pending_path.clone(),
                        after_pending_path: file.pending_path.clone(),
                    });
                    file.metadata = next;
                }
            }
        }

        let count = changes.len();
        self.history.push(EditTransaction {
            label: format!("Import metadata for {count} file(s)"),
            changes,
        });
        count
    }

    /// Generates before-and-after diff entries for all currently dirty files among `file_ids`.
    pub fn pending_diffs(&self, file_ids: &[FileId]) -> Vec<BatchDiffEntry> {
        file_ids
            .iter()
            .filter_map(|&id| self.library.get(id))
            .filter(|f| f.has_unsaved_changes())
            .map(diff_from_audio_file)
            .collect()
    }

    /// Returns `(total_dirty_count, first_limit_diffs)` without cloning metadata for files
    /// beyond `limit` (prevents multi-hundred-millisecond per-frame stalls on 50k+ dirty libraries).
    pub fn pending_diffs_limited(&self, limit: usize) -> (usize, Vec<BatchDiffEntry>) {
        let mut total = 0usize;
        let mut diffs = Vec::with_capacity(limit.min(64));
        for file in self.library.all_files() {
            if file.has_unsaved_changes() {
                total += 1;
                if diffs.len() < limit {
                    diffs.push(diff_from_audio_file(file));
                }
            }
        }
        (total, diffs)
    }

    /// Records a successfully saved file written by an async background worker, updating
    /// its on-disk baseline metadata, hydrated artwork, and snapshot.
    pub fn mark_file_saved(
        &mut self,
        file_id: FileId,
        saved_metadata: &TrackMetadata,
        new_snapshot: musictag_core::DiskSnapshot,
    ) {
        if let Some(file) = self.library.get_mut(file_id) {
            if file.metadata == *saved_metadata {
                file.original_metadata = saved_metadata.clone();
            } else {
                // If artwork was hydrated during background save, preserve it in both snapshots
                if !file.artwork_loaded && !saved_metadata.artworks.is_empty() {
                    file.metadata.artworks.clone_from(&saved_metadata.artworks);
                }
                file.original_metadata = saved_metadata.clone();
            }
            file.snapshot = new_snapshot;
            file.artwork_loaded = true;
        }
    }

    /// Removes deleted files from the in-memory library index.
    pub fn remove_files_from_library(&mut self, ids: &[FileId]) -> usize {
        self.library.remove_files(ids)
    }

    /// Executes any staged filename renames across `file_ids` and updates library paths/snapshots.
    pub fn commit_pending_renames(
        &mut self,
        file_ids: &[FileId],
    ) -> (RenamePreview, BatchOperationReport) {
        let mut rename_items = Vec::new();
        for &id in file_ids {
            if let Some(file) = self.library.get(id)
                && let Some(dest) = &file.pending_path
                && dest != &file.path
            {
                rename_items.push(RenamePlanItem {
                    file_id: id,
                    from: file.path.clone(),
                    to: dest.clone(),
                });
            }
        }
        if rename_items.is_empty() {
            return (RenamePreview::default(), BatchOperationReport::default());
        }
        let preview = plan_batch_renames(&rename_items);
        let rename_report = execute_batch_renames(&preview, &self.fs_port);
        for completed in &rename_report.completed_renames {
            if let Some(file) = self.library.get_mut(completed.file_id) {
                file.path.clone_from(&completed.to);
                file.pending_path = None;
                if let Ok(snap) = self.fs_port.stat_snapshot(&file.path) {
                    file.snapshot = snap;
                }
            }
        }
        (preview, rename_report)
    }

    /// Commits dirty metadata tags and staged renames for `file_ids` safely to disk.
    pub fn commit_files(
        &mut self,
        file_ids: &[FileId],
        write_options_override: Option<&WriteOptions>,
    ) -> BatchCommitReport {
        let opts = write_options_override
            .cloned()
            .unwrap_or_else(|| self.config.write_options.clone());
        let mut report = BatchCommitReport::default();
        let mut rename_items = Vec::new();

        for &id in file_ids {
            let Some(file) = self.library.get_mut(id) else {
                continue;
            };
            if !file.has_unsaved_changes() {
                report.skipped += 1;
                continue;
            }

            let tags_dirty = file.metadata != file.original_metadata;
            if tags_dirty {
                // Integrity guard: if this file was loaded lazily (e.g. from SQLite cache or
                // SMB fast scan) and the user did not modify artwork, hydrate its real embedded
                // artwork from disk/share before writing so album art is never stripped on save.
                if !file.artwork_loaded && file.metadata.artworks == file.original_metadata.artworks
                {
                    match self.reader.read_artworks(&file.path) {
                        Ok(artworks) => file.hydrate_artworks(artworks),
                        Err(err) => {
                            report.tag_failures.push((
                                id,
                                file.path.clone(),
                                format!("failed to hydrate deferred artwork before save: {err}"),
                            ));
                            continue;
                        }
                    }
                }
                match self
                    .writer
                    .write_file(&file.path, &file.metadata, &file.snapshot, &opts)
                {
                    Ok(new_snapshot) => {
                        file.original_metadata = file.metadata.clone();
                        file.snapshot = new_snapshot;
                        file.artwork_loaded = true;
                        report.saved_tags += 1;
                    }
                    Err(err) => {
                        report
                            .tag_failures
                            .push((id, file.path.clone(), err.to_string()));
                        continue;
                    }
                }
            }

            if let Some(dest) = &file.pending_path
                && dest != &file.path
            {
                rename_items.push(RenamePlanItem {
                    file_id: id,
                    from: file.path.clone(),
                    to: dest.clone(),
                });
            }
        }

        if !rename_items.is_empty() {
            let preview = plan_batch_renames(&rename_items);
            let rename_report = execute_batch_renames(&preview, &self.fs_port);
            for completed in &rename_report.completed_renames {
                if let Some(file) = self.library.get_mut(completed.file_id) {
                    file.path.clone_from(&completed.to);
                    file.pending_path = None;
                    if let Ok(snap) = self.fs_port.stat_snapshot(&file.path) {
                        file.snapshot = snap;
                    }
                }
            }
            report.rename_preview = preview;
            report.rename_report = rename_report;
        }

        report
    }
}

fn diff_from_audio_file(file: &AudioFile) -> BatchDiffEntry {
    BatchDiffEntry {
        file_id: file.id,
        current_path: file.path.clone(),
        proposed_path: file.pending_path.clone(),
        changed_fields: file.original_metadata.changed_fields(&file.metadata),
        before: file.original_metadata.clone(),
        after: file.metadata.clone(),
    }
}

fn transform_metadata_fields(
    meta: &TrackMetadata,
    fields: &[TextTargetField],
    options: &TextTransformOptions,
) -> Result<TrackMetadata, CoreError> {
    let mut next = meta.clone();
    for field in fields {
        match field {
            TextTargetField::Title => transform_opt(&mut next.title, options)?,
            TextTargetField::Artists => transform_vec(&mut next.artists, options)?,
            TextTargetField::Album => transform_opt(&mut next.album, options)?,
            TextTargetField::AlbumArtists => transform_vec(&mut next.album_artists, options)?,
            TextTargetField::Genres => transform_vec(&mut next.genres, options)?,
            TextTargetField::Comment => transform_opt(&mut next.comment, options)?,
            TextTargetField::Composers => transform_vec(&mut next.composers, options)?,
            TextTargetField::OriginalArtist => transform_opt(&mut next.original_artist, options)?,
            TextTargetField::Copyright => transform_opt(&mut next.copyright, options)?,
            TextTargetField::Publisher => transform_opt(&mut next.publisher, options)?,
        }
    }
    Ok(next)
}

fn transform_opt(
    slot: &mut Option<String>,
    options: &TextTransformOptions,
) -> Result<(), CoreError> {
    if let Some(val) = slot.as_ref() {
        *slot = Some(apply_text_transform(val, options)?);
    }
    Ok(())
}

fn transform_vec(slot: &mut [String], options: &TextTransformOptions) -> Result<(), CoreError> {
    for val in slot.iter_mut() {
        *val = apply_text_transform(val, options)?;
    }
    Ok(())
}
