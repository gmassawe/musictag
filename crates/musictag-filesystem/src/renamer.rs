//! Conflict-checked batch file/directory renamer and [`LocalFileSystem`] port implementation.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use musictag_core::{
    CoreError, DiskSnapshot, FileId, FileSystemPort, ValidationSeverity, validate_filename,
};
use serde::{Deserialize, Serialize};

/// Concrete [`FileSystemPort`] implementation operating on the local OS filesystem.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFileSystem;

impl LocalFileSystem {
    /// Creates a new [`LocalFileSystem`] adapter.
    pub const fn new() -> Self {
        Self
    }
}

impl FileSystemPort for LocalFileSystem {
    fn stat_snapshot(&self, path: &Path) -> Result<DiskSnapshot, CoreError> {
        let meta = fs::metadata(path).map_err(|err| CoreError::Filesystem {
            path: path.to_path_buf(),
            message: format!("failed to stat file: {err}"),
        })?;
        let (modified_unix_secs, modified_subsec_nanos) = match meta.modified() {
            Ok(time) => match time.duration_since(UNIX_EPOCH) {
                Ok(dur) => (Some(dur.as_secs()), Some(dur.subsec_nanos())),
                Err(_) => (None, None),
            },
            Err(_) => (None, None),
        };
        Ok(DiskSnapshot {
            modified_unix_secs,
            modified_subsec_nanos,
            file_size: meta.len(),
            read_only: meta.permissions().readonly(),
        })
    }

    fn rename_path(&self, from: &Path, to: &Path) -> Result<(), CoreError> {
        if from == to {
            return Ok(());
        }

        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|err| CoreError::Filesystem {
                path: parent.to_path_buf(),
                message: format!("failed to create destination directory: {err}"),
            })?;
        }

        let is_case_only_rename = is_case_only_change(from, to);
        if !is_case_only_rename && to.exists() {
            return Err(CoreError::FilenameConflict {
                path: to.to_path_buf(),
            });
        }

        if is_case_only_rename {
            let staging = unique_staging_path(from);
            fs::rename(from, &staging).map_err(|err| CoreError::Filesystem {
                path: from.to_path_buf(),
                message: format!("case-only rename staging step failed: {err}"),
            })?;
            if let Err(err) = fs::rename(&staging, to) {
                // Attempt rollback to original name on second-step failure.
                let _ = fs::rename(&staging, from);
                return Err(CoreError::Filesystem {
                    path: to.to_path_buf(),
                    message: format!("case-only rename final step failed: {err}"),
                });
            }
            return Ok(());
        }

        fs::rename(from, to).map_err(|err| CoreError::Filesystem {
            path: to.to_path_buf(),
            message: format!("rename from '{}' failed: {err}", from.display()),
        })
    }
}

/// One proposed file rename operation in a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenamePlanItem {
    /// Target audio file ID.
    pub file_id: FileId,
    /// Current path on disk.
    pub from: PathBuf,
    /// Proposed destination path.
    pub to: PathBuf,
}

/// Detected collision or invalid destination blocking a batch rename.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameConflict {
    /// Destination path involved in the conflict.
    pub destination: PathBuf,
    /// Human-readable reason explaining the conflict.
    pub reason: String,
    /// One or more files affected by this conflict.
    pub involved_files: Vec<FileId>,
}

/// Dry-run preview of a batch rename operation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenamePreview {
    /// Validated operations that will actually move/rename files (`from != to`).
    pub operations: Vec<RenamePlanItem>,
    /// Files skipped because `from == to`.
    pub unchanged: Vec<FileId>,
    /// Blocking conflicts detected before touching disk.
    pub conflicts: Vec<RenameConflict>,
}

impl RenamePreview {
    /// Returns `true` when zero conflicts exist.
    pub fn is_safe(&self) -> bool {
        self.conflicts.is_empty()
    }
}

/// Per-file outcome of a batch operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchItemStatus {
    /// Operation succeeded.
    Succeeded,
    /// Item was skipped (unchanged or blocked by conflict).
    Skipped(String),
    /// Operation failed with an error message.
    Failed(String),
}

/// Individual file outcome record in a [`BatchOperationReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItemOutcome {
    /// Target file ID.
    pub file_id: FileId,
    /// Relevant file path.
    pub path: PathBuf,
    /// Result status.
    pub status: BatchItemStatus,
}

/// Reversible rename record captured for recovery / rollback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletedRename {
    /// Renamed file ID.
    pub file_id: FileId,
    /// Original path before rename.
    pub from: PathBuf,
    /// New path after rename.
    pub to: PathBuf,
}

/// Summary and recovery log returned after executing a batch rename.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchOperationReport {
    /// Count of files renamed successfully.
    pub succeeded: usize,
    /// Count of files skipped.
    pub skipped: usize,
    /// Count of files that failed.
    pub failed: usize,
    /// Per-file outcome details.
    pub outcomes: Vec<BatchItemOutcome>,
    /// Ordered journal of completed renames for rollback recovery.
    pub completed_renames: Vec<CompletedRename>,
}

/// Validates a batch of proposed renames, detecting duplicate destinations (case-insensitively),
/// invalid filename components, and collisions with existing unrelated files on disk.
pub fn plan_batch_renames(items: &[RenamePlanItem]) -> RenamePreview {
    let mut preview = RenamePreview::default();
    let source_keys: HashSet<String> = items.iter().map(|i| normalized_key(&i.from)).collect();
    let mut dest_buckets: HashMap<String, Vec<&RenamePlanItem>> = HashMap::new();

    for item in items {
        if item.from == item.to {
            preview.unchanged.push(item.file_id);
            continue;
        }

        if let Some(name) = item.to.file_name().and_then(|n| n.to_str()) {
            let errors: Vec<String> = validate_filename(name)
                .into_iter()
                .filter(|issue| issue.severity == ValidationSeverity::Error)
                .map(|issue| issue.message)
                .collect();
            if !errors.is_empty() {
                preview.conflicts.push(RenameConflict {
                    destination: item.to.clone(),
                    reason: errors.join("; "),
                    involved_files: vec![item.file_id],
                });
                continue;
            }
        } else {
            preview.conflicts.push(RenameConflict {
                destination: item.to.clone(),
                reason: "destination path has no valid filename".to_owned(),
                involved_files: vec![item.file_id],
            });
            continue;
        }

        dest_buckets
            .entry(normalized_key(&item.to))
            .or_default()
            .push(item);
    }

    for group in dest_buckets.values() {
        if group.len() > 1 {
            let ids = group.iter().map(|i| i.file_id).collect();
            preview.conflicts.push(RenameConflict {
                destination: group[0].to.clone(),
                reason: format!("{} files target the same destination filename", group.len()),
                involved_files: ids,
            });
            continue;
        }

        let item = group[0];
        let dest_key = normalized_key(&item.to);
        if item.to.exists() && !source_keys.contains(&dest_key) {
            preview.conflicts.push(RenameConflict {
                destination: item.to.clone(),
                reason: "destination file already exists on disk".to_owned(),
                involved_files: vec![item.file_id],
            });
            continue;
        }

        preview.operations.push(item.clone());
    }

    preview.operations.sort_by_key(|op| op.file_id);
    preview
}

/// Executes a conflict-checked [`RenamePreview`].
///
/// Handles cyclic or chained renames within the same batch (e.g., `A -> B` and `B -> A`)
/// via two-phase staging when a destination collides with another pending source path.
pub fn execute_batch_renames(
    preview: &RenamePreview,
    fs_port: &dyn FileSystemPort,
) -> BatchOperationReport {
    let mut report = BatchOperationReport::default();

    for &file_id in &preview.unchanged {
        report.skipped += 1;
        report.outcomes.push(BatchItemOutcome {
            file_id,
            path: PathBuf::new(),
            status: BatchItemStatus::Skipped("filename unchanged".to_owned()),
        });
    }

    for conflict in &preview.conflicts {
        for &file_id in &conflict.involved_files {
            report.skipped += 1;
            report.outcomes.push(BatchItemOutcome {
                file_id,
                path: conflict.destination.clone(),
                status: BatchItemStatus::Skipped(format!("conflict: {}", conflict.reason)),
            });
        }
    }

    if preview.operations.is_empty() {
        return report;
    }

    let source_keys: HashSet<String> = preview
        .operations
        .iter()
        .map(|op| normalized_key(&op.from))
        .collect();
    let has_overlap = preview.operations.iter().any(|op| {
        normalized_key(&op.from) != normalized_key(&op.to)
            && source_keys.contains(&normalized_key(&op.to))
    });

    if has_overlap {
        execute_two_phase(&preview.operations, fs_port, &mut report);
    } else {
        execute_direct(&preview.operations, fs_port, &mut report);
    }

    report
}

/// Attempts to undo completed renames recorded in a [`BatchOperationReport`] in reverse order.
pub fn rollback_renames(
    report: &BatchOperationReport,
    fs_port: &dyn FileSystemPort,
) -> Result<usize, CoreError> {
    let mut rolled_back = 0usize;
    for entry in report.completed_renames.iter().rev() {
        fs_port.rename_path(&entry.to, &entry.from)?;
        rolled_back += 1;
    }
    Ok(rolled_back)
}

fn execute_direct(
    operations: &[RenamePlanItem],
    fs_port: &dyn FileSystemPort,
    report: &mut BatchOperationReport,
) {
    for op in operations {
        match fs_port.rename_path(&op.from, &op.to) {
            Ok(()) => {
                report.succeeded += 1;
                report.completed_renames.push(CompletedRename {
                    file_id: op.file_id,
                    from: op.from.clone(),
                    to: op.to.clone(),
                });
                report.outcomes.push(BatchItemOutcome {
                    file_id: op.file_id,
                    path: op.to.clone(),
                    status: BatchItemStatus::Succeeded,
                });
            }
            Err(err) => {
                report.failed += 1;
                report.outcomes.push(BatchItemOutcome {
                    file_id: op.file_id,
                    path: op.from.clone(),
                    status: BatchItemStatus::Failed(err.to_string()),
                });
            }
        }
    }
}

fn execute_two_phase(
    operations: &[RenamePlanItem],
    fs_port: &dyn FileSystemPort,
    report: &mut BatchOperationReport,
) {
    let mut staged: Vec<(&RenamePlanItem, PathBuf)> = Vec::with_capacity(operations.len());

    // Phase 1: move every overlapping source to a unique staging path.
    for op in operations {
        let stage = unique_staging_path(&op.from);
        match fs_port.rename_path(&op.from, &stage) {
            Ok(()) => staged.push((op, stage)),
            Err(err) => {
                report.failed += 1;
                report.outcomes.push(BatchItemOutcome {
                    file_id: op.file_id,
                    path: op.from.clone(),
                    status: BatchItemStatus::Failed(err.to_string()),
                });
            }
        }
    }

    // Phase 2: move each staged file to its final destination.
    for (op, stage) in staged {
        match fs_port.rename_path(&stage, &op.to) {
            Ok(()) => {
                report.succeeded += 1;
                report.completed_renames.push(CompletedRename {
                    file_id: op.file_id,
                    from: op.from.clone(),
                    to: op.to.clone(),
                });
                report.outcomes.push(BatchItemOutcome {
                    file_id: op.file_id,
                    path: op.to.clone(),
                    status: BatchItemStatus::Succeeded,
                });
            }
            Err(err) => {
                // Restore original path from staging if destination failed.
                let _ = fs_port.rename_path(&stage, &op.from);
                report.failed += 1;
                report.outcomes.push(BatchItemOutcome {
                    file_id: op.file_id,
                    path: op.from.clone(),
                    status: BatchItemStatus::Failed(err.to_string()),
                });
            }
        }
    }
}

fn normalized_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn is_case_only_change(from: &Path, to: &Path) -> bool {
    from != to && from.parent() == to.parent() && normalized_key(from) == normalized_key(to)
}

fn unique_staging_path(original: &Path) -> PathBuf {
    let parent = original.parent().unwrap_or_else(|| Path::new("."));
    let stem = original
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let pid = std::process::id();
    for attempt in 0u32..10_000 {
        let candidate = parent.join(format!(".{stem}.musictag-stage-{pid}-{attempt}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!(".{stem}.musictag-stage-{pid}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn detects_duplicate_and_existing_disk_conflicts() {
        let dir = tempdir().expect("tempdir");
        let a = dir.path().join("a.flac");
        let b = dir.path().join("b.flac");
        let existing = dir.path().join("taken.flac");
        fs::write(&a, b"a").expect("write a");
        fs::write(&b, b"b").expect("write b");
        fs::write(&existing, b"taken").expect("write taken");

        // Duplicate destination (case-insensitive collision)
        let dup_preview = plan_batch_renames(&[
            RenamePlanItem {
                file_id: FileId(1),
                from: a.clone(),
                to: dir.path().join("Same.flac"),
            },
            RenamePlanItem {
                file_id: FileId(2),
                from: b.clone(),
                to: dir.path().join("same.flac"),
            },
        ]);
        assert!(!dup_preview.is_safe());
        assert_eq!(dup_preview.conflicts.len(), 1);
        assert_eq!(dup_preview.operations, Vec::new());

        // Existing unrelated file collision
        let exist_preview = plan_batch_renames(&[RenamePlanItem {
            file_id: FileId(1),
            from: a,
            to: existing,
        }]);
        assert!(!exist_preview.is_safe());
        assert_eq!(exist_preview.conflicts.len(), 1);
    }

    #[test]
    fn executes_swaps_case_only_renames_and_rollback() {
        let dir = tempdir().expect("tempdir");
        let a = dir.path().join("01.flac");
        let b = dir.path().join("02.flac");
        fs::write(&a, b"track-one").expect("write a");
        fs::write(&b, b"track-two").expect("write b");

        let fs_port = LocalFileSystem::new();

        // Cyclic swap A <-> B
        let swap_preview = plan_batch_renames(&[
            RenamePlanItem {
                file_id: FileId(1),
                from: a.clone(),
                to: b.clone(),
            },
            RenamePlanItem {
                file_id: FileId(2),
                from: b.clone(),
                to: a.clone(),
            },
        ]);
        assert!(swap_preview.is_safe());
        let report = execute_batch_renames(&swap_preview, &fs_port);
        assert_eq!(report.succeeded, 2);
        assert_eq!(report.failed, 0);
        assert_eq!(fs::read(&a).expect("read a"), b"track-two");
        assert_eq!(fs::read(&b).expect("read b"), b"track-one");

        // Case-only rename + rollback verification
        let upper = dir.path().join("01.FLAC");
        fs_port.rename_path(&a, &upper).expect("case-only rename");
        assert!(upper.exists());

        let c = dir.path().join("03.flac");
        let simple_preview = plan_batch_renames(&[RenamePlanItem {
            file_id: FileId(3),
            from: upper.clone(),
            to: c.clone(),
        }]);
        let simple_report = execute_batch_renames(&simple_preview, &fs_port);
        assert_eq!(simple_report.succeeded, 1);
        assert!(c.exists());

        let undone = rollback_renames(&simple_report, &fs_port).expect("rollback");
        assert_eq!(undone, 1);
        assert!(upper.exists());
        assert!(!c.exists());
    }
}
