//! Storage-type detection for automatic SMB / NFS / FUSE network-share scan tuning.
//!
//! Uses pure safe Rust (`/proc/mounts` inspection on Linux plus GVFS path heuristics)
//! without `unsafe` syscalls.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Known network or userspace-FUSE filesystem types that benefit from latency-aware tuning.
const NETWORK_FS_TYPES: &[&str] = &[
    "cifs",
    "smb3",
    "smbfs",
    "nfs",
    "nfs4",
    "fuse.gvfsd-fuse",
    "fuse.sshfs",
    "fuse.rclone",
    "fuse.s3fs",
    "fuse.smbnetfs",
    "9p",
    "davfs",
    "webdav",
];

/// Classified storage backend backing a target library directory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StorageProfile {
    /// Local disk / SSD / NVMe storage.
    #[default]
    Local,
    /// Remote network share or FUSE mount (e.g. SMB3/CIFS, NFS, GNOME GVFS, SSHFS).
    NetworkShare {
        /// Detected filesystem type label (e.g. `"cifs"`, `"nfs4"`, `"fuse.gvfsd-fuse"`).
        fs_type: String,
    },
}

impl StorageProfile {
    /// Returns `true` when backed by a network share or remote FUSE mount.
    pub const fn is_network(&self) -> bool {
        matches!(self, Self::NetworkShare { .. })
    }

    /// Short human-readable badge for status bar / logs.
    pub fn display_label(&self) -> String {
        match self {
            Self::Local => "Local disk".to_owned(),
            Self::NetworkShare { fs_type } => format!("Network share ({fs_type})"),
        }
    }

    /// Recommended `(max_concurrency, buffer_size_bytes, lazy_cover_art)` tuning tuple.
    pub const fn recommended_tuning(&self) -> (Option<usize>, usize, bool) {
        match self {
            Self::Local => (None, 64 * 1024, false),
            Self::NetworkShare { .. } => (Some(12), 128 * 1024, true),
        }
    }
}

/// Detects whether `path` resides on a local filesystem or a network/FUSE share.
pub fn detect_storage_profile(path: &Path) -> StorageProfile {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    // Fast path for GNOME GVFS FUSE mounts (`/run/user/<uid>/gvfs/smb-share:...`).
    if let Some(path_str) = resolved.to_str()
        && path_str.contains("/gvfs/")
    {
        return StorageProfile::NetworkShare {
            fs_type: "gvfs".to_owned(),
        };
    }

    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        return classify_from_proc_mounts(&resolved, &mounts);
    }

    StorageProfile::Local
}

/// Pure testable parser that matches `path` against `/proc/mounts` entries by longest mount prefix.
pub fn classify_from_proc_mounts(path: &Path, proc_mounts: &str) -> StorageProfile {
    let mut best_match: Option<(usize, String)> = None;

    for line in proc_mounts.lines() {
        let mut fields = line.split_whitespace();
        let Some(_device) = fields.next() else {
            continue;
        };
        let Some(raw_mount_point) = fields.next() else {
            continue;
        };
        let Some(fs_type) = fields.next() else {
            continue;
        };

        let mount_point = PathBuf::from(unescape_mount_path(raw_mount_point));
        if path.starts_with(&mount_point) {
            let depth = mount_point.as_os_str().len();
            let is_longer = best_match.as_ref().is_none_or(|(best, _)| depth > *best);
            if is_longer {
                best_match = Some((depth, fs_type.to_owned()));
            }
        }
    }

    if let Some((_, fs_type)) = best_match {
        let lower = fs_type.to_ascii_lowercase();
        if NETWORK_FS_TYPES.iter().any(|&known| lower == known)
            || lower.starts_with("smb")
            || lower.starts_with("nfs")
            || lower.starts_with("cifs")
        {
            return StorageProfile::NetworkShare { fs_type };
        }
    }

    StorageProfile::Local
}

fn unescape_mount_path(raw: &str) -> String {
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_smb_nfs_gvfs_and_local_mounts() {
        let sample = "\
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
//192.168.1.10/Music /mnt/nas\\040music cifs rw,vers=3.1.1,cache=strict 0 0
192.168.1.20:/volume1/audio /mnt/nfs_audio nfs4 rw,actimeo=60 0 0
gvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw,nosuid,nodev 0 0
";

        assert_eq!(
            classify_from_proc_mounts(Path::new("/home/user/Music"), sample),
            StorageProfile::Local
        );
        assert_eq!(
            classify_from_proc_mounts(Path::new("/mnt/nas music/Artist/Album"), sample),
            StorageProfile::NetworkShare {
                fs_type: "cifs".to_owned()
            }
        );
        assert_eq!(
            classify_from_proc_mounts(Path::new("/mnt/nfs_audio/FLAC"), sample),
            StorageProfile::NetworkShare {
                fs_type: "nfs4".to_owned()
            }
        );
        assert_eq!(
            classify_from_proc_mounts(
                Path::new("/run/user/1000/gvfs/smb-share:server=nas,share=music"),
                sample
            ),
            StorageProfile::NetworkShare {
                fs_type: "fuse.gvfsd-fuse".to_owned()
            }
        );
    }
}
