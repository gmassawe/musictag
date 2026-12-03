//! Local SQLite (WAL) incremental metadata cache for fast re-scans over SMB/NFS/NAS shares.
//!
//! Always stored on the local machine (`$XDG_CACHE_HOME/musictag/library_cache.db` on Linux),
//! never on the remote share. Entries are keyed by `(path, file_size, mtime_secs, mtime_nanos)`
//! and intentionally omit embedded cover-art binary payloads (`artwork_loaded = false`) to keep
//! the cache compact and fast across 100,000+ audio files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use directories::ProjectDirs;
use musictag_core::{
    AudioFile, AudioFormat, AudioProperties, CoreError, DiskSnapshot, FileId, TagFormat,
    TrackMetadata,
};
use rusqlite::{Connection, OptionalExtension, params};

/// Cached metadata record loaded into memory for zero-lock lookup during parallel scans.
#[derive(Debug, Clone)]
pub struct CachedAudioEntry {
    /// Cached file size in bytes.
    pub file_size: u64,
    /// Cached modification timestamp (whole seconds).
    pub modified_unix_secs: Option<u64>,
    /// Cached modification timestamp (sub-second nanoseconds).
    pub modified_subsec_nanos: Option<u32>,
    /// Detected audio container/codec format.
    pub format: AudioFormat,
    /// Primary detected tag format.
    pub tag_format: Option<TagFormat>,
    /// Technical audio stream properties.
    pub properties: AudioProperties,
    /// Cached tag metadata (without embedded artwork binary payloads).
    pub metadata: TrackMetadata,
}

impl CachedAudioEntry {
    /// Returns a hydrated [`AudioFile`] (`artwork_loaded = false`) if `snapshot` matches
    /// the cached `(file_size, modified_unix_secs, modified_subsec_nanos)` fingerprint.
    pub fn into_audio_file_if_fresh(
        &self,
        path: &Path,
        snapshot: &DiskSnapshot,
        id: FileId,
    ) -> Option<AudioFile> {
        if self.file_size != snapshot.file_size
            || self.modified_unix_secs != snapshot.modified_unix_secs
            || self.modified_subsec_nanos != snapshot.modified_subsec_nanos
        {
            return None;
        }
        Some(
            AudioFile::new(
                id,
                path.to_path_buf(),
                self.format,
                self.tag_format,
                self.properties.clone(),
                self.metadata.clone(),
                snapshot.clone(),
            )
            .with_artwork_loaded(false),
        )
    }
}

/// Handle to MusicTag's local SSD SQLite metadata cache.
#[derive(Debug, Clone)]
pub struct LibraryCache {
    db_path: PathBuf,
}

impl LibraryCache {
    /// Opens (and initializes if missing) the platform-default local cache database
    /// (`$XDG_CACHE_HOME/musictag/library_cache.db` on Linux).
    pub fn open_default() -> Result<Self, CoreError> {
        let dirs = ProjectDirs::from("dev", "MusicTag", "MusicTag").ok_or_else(|| {
            CoreError::Filesystem {
                path: PathBuf::from("library_cache.db"),
                message: "could not determine local cache directory".to_owned(),
            }
        })?;
        Self::open_at(dirs.cache_dir().join("library_cache.db"))
    }

    /// Opens (and initializes if missing) a SQLite cache database at `db_path`.
    pub fn open_at(db_path: PathBuf) -> Result<Self, CoreError> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|err| CoreError::Filesystem {
                path: parent.to_path_buf(),
                message: format!("failed to create cache directory: {err}"),
            })?;
        }
        let cache = Self { db_path };
        let conn = cache.connect()?;
        init_schema(&conn, &cache.db_path)?;
        Ok(cache)
    }

    /// Path to the local SQLite database file.
    pub fn path(&self) -> &Path {
        &self.db_path
    }

    /// Loads all cached records under `root` in a single indexed query for lock-free parallel lookups.
    pub fn load_root_map(
        &self,
        root: &Path,
    ) -> Result<HashMap<PathBuf, CachedAudioEntry>, CoreError> {
        let conn = self.connect()?;
        let root_key = root.to_string_lossy().into_owned();
        let mut stmt = conn
            .prepare(
                "SELECT path, file_size, mtime_secs, mtime_nanos, format_json, tag_format_json, \
                 properties_json, metadata_json FROM audio_cache WHERE root_dir = ?1",
            )
            .map_err(|err| db_err(&self.db_path, "prepare load_root_map", &err))?;

        let rows = stmt
            .query_map(params![root_key], |row| {
                let path_str: String = row.get(0)?;
                let file_size: i64 = row.get(1)?;
                let mtime_secs: Option<i64> = row.get(2)?;
                let mtime_nanos: Option<i64> = row.get(3)?;
                let format_json: String = row.get(4)?;
                let tag_format_json: Option<String> = row.get(5)?;
                let properties_json: String = row.get(6)?;
                let metadata_json: String = row.get(7)?;
                Ok((
                    path_str,
                    file_size,
                    mtime_secs,
                    mtime_nanos,
                    format_json,
                    tag_format_json,
                    properties_json,
                    metadata_json,
                ))
            })
            .map_err(|err| db_err(&self.db_path, "query load_root_map", &err))?;

        let mut map = HashMap::new();
        for row_res in rows {
            let Ok((
                path_str,
                file_size,
                mtime_secs,
                mtime_nanos,
                format_json,
                tag_format_json,
                properties_json,
                metadata_json,
            )) = row_res
            else {
                continue;
            };
            let Ok(format) = serde_json::from_str::<AudioFormat>(&format_json) else {
                continue;
            };
            let tag_format = tag_format_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<TagFormat>(s).ok());
            let Ok(properties) = serde_json::from_str::<AudioProperties>(&properties_json) else {
                continue;
            };
            let Ok(metadata) = serde_json::from_str::<TrackMetadata>(&metadata_json) else {
                continue;
            };
            let entry = CachedAudioEntry {
                file_size: u64::try_from(file_size).unwrap_or(0),
                modified_unix_secs: mtime_secs.and_then(|v| u64::try_from(v).ok()),
                modified_subsec_nanos: mtime_nanos.and_then(|v| u32::try_from(v).ok()),
                format,
                tag_format,
                properties,
                metadata,
            };
            map.insert(PathBuf::from(path_str), entry);
        }

        Ok(map)
    }

    /// Upserts `files` for `root` inside one SQLite WAL transaction (stripping artwork blobs).
    pub fn upsert_files(&self, root: &Path, files: &[AudioFile]) -> Result<(), CoreError> {
        if files.is_empty() {
            return Ok(());
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction()
            .map_err(|err| db_err(&self.db_path, "begin upsert tx", &err))?;
        let root_key = root.to_string_lossy().into_owned();
        let now = unix_now_secs();

        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO audio_cache \
                     (path, root_dir, file_size, mtime_secs, mtime_nanos, format_json, \
                      tag_format_json, properties_json, metadata_json, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
                     ON CONFLICT(path) DO UPDATE SET \
                      root_dir = excluded.root_dir, \
                      file_size = excluded.file_size, \
                      mtime_secs = excluded.mtime_secs, \
                      mtime_nanos = excluded.mtime_nanos, \
                      format_json = excluded.format_json, \
                      tag_format_json = excluded.tag_format_json, \
                      properties_json = excluded.properties_json, \
                      metadata_json = excluded.metadata_json, \
                      updated_at = excluded.updated_at",
                )
                .map_err(|err| db_err(&self.db_path, "prepare upsert", &err))?;

            for file in files {
                let mut lean_meta = file.original_metadata.clone();
                lean_meta.artworks.clear();

                let Ok(format_json) = serde_json::to_string(&file.format) else {
                    continue;
                };
                let tag_format_json = file
                    .tag_format
                    .as_ref()
                    .and_then(|tf| serde_json::to_string(tf).ok());
                let Ok(properties_json) = serde_json::to_string(&file.properties) else {
                    continue;
                };
                let Ok(metadata_json) = serde_json::to_string(&lean_meta) else {
                    continue;
                };

                let path_str = file.path.to_string_lossy();
                let size_i64 = i64::try_from(file.snapshot.file_size).unwrap_or(i64::MAX);
                let mtime_secs_i64 = file
                    .snapshot
                    .modified_unix_secs
                    .and_then(|v| i64::try_from(v).ok());
                let mtime_nanos_i64 = file.snapshot.modified_subsec_nanos.map(i64::from);

                stmt.execute(params![
                    path_str.as_ref(),
                    &root_key,
                    size_i64,
                    mtime_secs_i64,
                    mtime_nanos_i64,
                    format_json,
                    tag_format_json,
                    properties_json,
                    metadata_json,
                    now,
                ])
                .map_err(|err| db_err(&self.db_path, "execute upsert", &err))?;
            }
        }

        tx.commit()
            .map_err(|err| db_err(&self.db_path, "commit upsert", &err))?;
        Ok(())
    }

    /// Removes cached entries under `root` whose paths no longer exist in `live_paths`.
    pub fn prune_missing(
        &self,
        root: &Path,
        live_paths: &HashSet<PathBuf>,
    ) -> Result<usize, CoreError> {
        let mut conn = self.connect()?;
        let root_key = root.to_string_lossy().into_owned();
        let existing: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT path FROM audio_cache WHERE root_dir = ?1")
                .map_err(|err| db_err(&self.db_path, "prepare prune select", &err))?;
            let rows = stmt
                .query_map(params![&root_key], |row| row.get::<_, String>(0))
                .map_err(|err| db_err(&self.db_path, "query prune select", &err))?;
            rows.filter_map(Result::ok).collect()
        };

        let stale: Vec<String> = existing
            .into_iter()
            .filter(|p| !live_paths.contains(Path::new(p)))
            .collect();
        if stale.is_empty() {
            return Ok(0);
        }

        let tx = conn
            .transaction()
            .map_err(|err| db_err(&self.db_path, "begin prune tx", &err))?;
        let mut removed = 0usize;
        {
            let mut del = tx
                .prepare_cached("DELETE FROM audio_cache WHERE path = ?1")
                .map_err(|err| db_err(&self.db_path, "prepare prune delete", &err))?;
            for path in &stale {
                removed += del
                    .execute(params![path])
                    .map_err(|err| db_err(&self.db_path, "execute prune delete", &err))?;
            }
        }
        tx.commit()
            .map_err(|err| db_err(&self.db_path, "commit prune tx", &err))?;
        Ok(removed)
    }

    /// Removes a specific cached path (for example after a file is renamed).
    pub fn remove_paths(&self, paths: &[PathBuf]) -> Result<(), CoreError> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut conn = self.connect()?;
        let tx = conn
            .transaction()
            .map_err(|err| db_err(&self.db_path, "begin remove tx", &err))?;
        {
            let mut del = tx
                .prepare_cached("DELETE FROM audio_cache WHERE path = ?1")
                .map_err(|err| db_err(&self.db_path, "prepare remove", &err))?;
            for p in paths {
                let s = p.to_string_lossy();
                let _ = del.execute(params![s.as_ref()]);
            }
        }
        tx.commit()
            .map_err(|err| db_err(&self.db_path, "commit remove tx", &err))?;
        Ok(())
    }

    /// Returns total number of cached audio file records across all roots.
    pub fn entry_count(&self) -> Result<usize, CoreError> {
        let conn = self.connect()?;
        let count: Option<i64> = conn
            .query_row("SELECT COUNT(*) FROM audio_cache", [], |row| row.get(0))
            .optional()
            .map_err(|err| db_err(&self.db_path, "count cache entries", &err))?;
        Ok(count.and_then(|c| usize::try_from(c).ok()).unwrap_or(0))
    }

    /// Clears every cached entry (both scan metadata and Shazam lookup cache) from the local SQLite database.
    pub fn clear_all(&self) -> Result<usize, CoreError> {
        let conn = self.connect()?;
        let deleted = conn
            .execute("DELETE FROM audio_cache", [])
            .map_err(|err| db_err(&self.db_path, "clear cache", &err))?;
        let _ = conn.execute("DELETE FROM shazam_cache", []);
        Ok(deleted)
    }

    /// Looks up a previously cached Shazam recognition result JSON for `path`.
    ///
    /// Returns:
    /// - `Ok(None)` if `path` has never been queried with Shazam.
    /// - `Ok(Some(Some(json)))` if `path` previously matched a track.
    /// - `Ok(Some(None))` if `path` was previously queried and returned `no_matches`.
    pub fn get_shazam_json(&self, path: &Path) -> Result<Option<Option<String>>, CoreError> {
        let conn = self.connect()?;
        let path_key = path.to_string_lossy();
        conn.query_row(
            "SELECT result_json FROM shazam_cache WHERE path = ?1",
            params![path_key.as_ref()],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(|err| db_err(&self.db_path, "query shazam cache", &err))
    }

    /// Persists a completed Shazam recognition result JSON (`None` = `no_matches`) for `path`
    /// so duplicate clicks or re-scans never spend a second API credit on the same file.
    pub fn put_shazam_json(&self, path: &Path, result_json: Option<&str>) -> Result<(), CoreError> {
        let conn = self.connect()?;
        let path_key = path.to_string_lossy();
        let now = unix_now_secs();
        conn.execute(
            "INSERT INTO shazam_cache (path, result_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET
                result_json = excluded.result_json,
                updated_at = excluded.updated_at",
            params![path_key.as_ref(), result_json, now],
        )
        .map_err(|err| db_err(&self.db_path, "upsert shazam cache", &err))?;
        Ok(())
    }

    fn connect(&self) -> Result<Connection, CoreError> {
        let conn = Connection::open(&self.db_path)
            .map_err(|err| db_err(&self.db_path, "open sqlite cache", &err))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;\
             PRAGMA synchronous = NORMAL;\
             PRAGMA temp_store = MEMORY;\
             PRAGMA cache_size = -32000;\
             PRAGMA busy_timeout = 3000;",
        )
        .map_err(|err| db_err(&self.db_path, "configure sqlite pragmas", &err))?;
        Ok(conn)
    }
}

fn init_schema(conn: &Connection, db_path: &Path) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS audio_cache (
            path TEXT PRIMARY KEY,
            root_dir TEXT NOT NULL,
            file_size INTEGER NOT NULL,
            mtime_secs INTEGER,
            mtime_nanos INTEGER,
            format_json TEXT NOT NULL,
            tag_format_json TEXT,
            properties_json TEXT NOT NULL,
            metadata_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_audio_cache_root ON audio_cache(root_dir);
        CREATE TABLE IF NOT EXISTS shazam_cache (
            path TEXT PRIMARY KEY,
            result_json TEXT,
            updated_at INTEGER NOT NULL
        );",
    )
    .map_err(|err| db_err(db_path, "initialize schema", &err))
}

fn db_err(path: &Path, op: &str, err: &rusqlite::Error) -> CoreError {
    CoreError::Filesystem {
        path: path.to_path_buf(),
        message: format!("SQLite cache {op} failed: {err}"),
    }
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    fn sample_file(path: &str, title: &str, size: u64, mtime: u64) -> AudioFile {
        AudioFile::new(
            FileId(1),
            PathBuf::from(path),
            AudioFormat::Flac,
            Some(TagFormat::VorbisComments),
            AudioProperties {
                duration_ms: 210_000,
                bitrate_kbps: Some(900),
                ..AudioProperties::default()
            },
            TrackMetadata {
                title: Some(title.to_owned()),
                artists: vec!["Aurora".to_owned()],
                ..TrackMetadata::default()
            },
            DiskSnapshot {
                modified_unix_secs: Some(mtime),
                modified_subsec_nanos: Some(123),
                file_size: size,
                read_only: false,
            },
        )
    }

    #[test]
    fn sqlite_cache_hits_invalidates_on_change_and_prunes_stale() {
        let tmp = tempdir().expect("tempdir");
        let cache = LibraryCache::open_at(tmp.path().join("cache.db")).expect("open cache");
        let root = Path::new("/mnt/nas/music");

        let f1 = sample_file("/mnt/nas/music/01.flac", "Track One", 10_000, 1_700_000_001);
        let f2 = sample_file("/mnt/nas/music/02.flac", "Track Two", 20_000, 1_700_000_002);
        cache
            .upsert_files(root, &[f1.clone(), f2.clone()])
            .expect("upsert");
        assert_eq!(cache.entry_count().expect("count"), 2);

        let loaded = cache.load_root_map(root).expect("load map");
        assert_eq!(loaded.len(), 2);

        // Exact snapshot hit
        let hit = loaded
            .get(&f1.path)
            .and_then(|e| e.into_audio_file_if_fresh(&f1.path, &f1.snapshot, FileId(42)))
            .expect("fresh hit");
        assert_eq!(hit.id, FileId(42));
        assert_eq!(hit.metadata.title.as_deref(), Some("Track One"));
        assert!(!hit.artwork_loaded);

        // Changed file size invalidates cache hit
        let mut mutated_snap = f1.snapshot.clone();
        mutated_snap.file_size += 1;
        assert!(
            loaded
                .get(&f1.path)
                .and_then(|e| e.into_audio_file_if_fresh(&f1.path, &mutated_snap, FileId(42)))
                .is_none()
        );

        // Prune deleted file f2
        let mut live = HashSet::new();
        live.insert(f1.path.clone());
        let pruned = cache.prune_missing(root, &live).expect("prune");
        assert_eq!(pruned, 1);
        assert_eq!(cache.entry_count().expect("count after prune"), 1);

        // Shazam deduplication cache stores matched JSON and no_matches, cleared by clear_all
        assert_eq!(cache.get_shazam_json(&f1.path).expect("miss"), None);
        cache
            .put_shazam_json(&f1.path, Some(r#"{"title":"Track One"}"#))
            .expect("put match");
        assert_eq!(
            cache.get_shazam_json(&f1.path).expect("hit"),
            Some(Some(r#"{"title":"Track One"}"#.to_owned()))
        );
        cache.put_shazam_json(&f2.path, None).expect("put no_match");
        assert_eq!(
            cache.get_shazam_json(&f2.path).expect("no_match"),
            Some(None)
        );

        // Clear all
        let cleared = cache.clear_all().expect("clear");
        assert_eq!(cleared, 1);
        assert_eq!(cache.entry_count().expect("count empty"), 0);
        assert_eq!(cache.get_shazam_json(&f1.path).expect("cleared"), None);
    }
}
