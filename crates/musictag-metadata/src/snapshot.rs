//! Filesystem snapshot capture, conflict detection, and symlink-aware path resolution.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use musictag_core::{CoreError, DiskSnapshot};

/// Resolves symlinks to the canonical underlying target file so atomic sibling-temp
/// replacement updates the target without replacing the symlink itself.
pub fn resolve_target_path(path: &Path) -> Result<PathBuf, CoreError> {
    let meta = fs::symlink_metadata(path).map_err(|err| CoreError::Filesystem {
        path: path.to_path_buf(),
        message: format!("failed to inspect file metadata: {err}"),
    })?;

    if meta.file_type().is_symlink() {
        fs::canonicalize(path).map_err(|err| CoreError::Filesystem {
            path: path.to_path_buf(),
            message: format!("failed to resolve symlink target: {err}"),
        })
    } else {
        Ok(path.to_path_buf())
    }
}

/// Captures a [`DiskSnapshot`] (size, modification timestamp, read-only flag) for `path`.
pub fn capture_snapshot(path: &Path) -> Result<DiskSnapshot, CoreError> {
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

/// Verifies that `path` has not been modified on disk since `expected` was captured.
pub fn verify_snapshot_unchanged(path: &Path, expected: &DiskSnapshot) -> Result<(), CoreError> {
    let current = capture_snapshot(path)?;
    if current.file_size != expected.file_size
        || current.modified_unix_secs != expected.modified_unix_secs
        || current.modified_subsec_nanos != expected.modified_subsec_nanos
    {
        return Err(CoreError::ExternallyModified {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}
