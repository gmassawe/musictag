//! Fast in-memory audio library index with sorting, live search, quick filters, and facets.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use musictag_core::{AudioFile, AudioFormat, FileId, validate_metadata};
use serde::{Deserialize, Serialize};

/// Column or property used to order the displayed audio file list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SortField {
    /// File path / filename.
    #[default]
    Filename,
    /// Track title.
    Title,
    /// Primary / joined artist.
    Artist,
    /// Primary / joined album artist.
    AlbumArtist,
    /// Album name.
    Album,
    /// Track number.
    Track,
    /// Disc number.
    Disc,
    /// Release date / year.
    Year,
    /// Primary / joined genre.
    Genre,
    /// Audio format label.
    Format,
    /// Audio duration in milliseconds.
    Duration,
    /// Bitrate in kbps.
    Bitrate,
    /// Sample rate in Hz.
    SampleRate,
    /// File size in bytes.
    FileSize,
    /// Last modification timestamp on disk.
    Modified,
}

/// Sort ordering direction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SortDirection {
    /// Ascending order (A–Z, 0–9).
    #[default]
    Ascending,
    /// Descending order (Z–A, 9–0).
    Descending,
}

/// Predefined quick-filter buckets matching the MusicTag sidebar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuickFilter {
    /// Show every loaded audio file.
    #[default]
    All,
    /// Show files missing title, artist, or album tags.
    MissingTags,
    /// Show files without any embedded album artwork.
    MissingArtwork,
    /// Show files with unsaved tag or filename changes.
    ModifiedOnly,
    /// Show files with one or more metadata validation warnings/errors.
    ValidationIssues,
}

/// Active search, quick-filter, and facet selection criteria.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryFilter {
    /// Quick-filter preset.
    pub quick_filter: QuickFilter,
    /// Case-insensitive substring query matched across filename and key tag fields.
    pub search_query: String,
    /// Optional subfolder prefix inside the open library root.
    pub folder_prefix: Option<PathBuf>,
    /// Optional exact artist filter (for Artist/Album navigation).
    pub artist: Option<String>,
    /// Optional exact album filter (for Artist/Album navigation).
    pub album: Option<String>,
    /// Optional audio format filter.
    pub format: Option<AudioFormat>,
}

/// Indexed in-memory collection of loaded [`AudioFile`] records.
#[derive(Debug, Clone, Default)]
pub struct LibraryIndex {
    root: Option<PathBuf>,
    files: Vec<AudioFile>,
    id_to_index: HashMap<FileId, usize>,
}

impl LibraryIndex {
    /// Creates an empty [`LibraryIndex`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the entire library contents with `files` loaded from `root`.
    pub fn replace_all(&mut self, root: PathBuf, files: Vec<AudioFile>) {
        self.root = Some(root);
        self.id_to_index.clear();
        self.id_to_index.reserve(files.len());
        for (idx, file) in files.iter().enumerate() {
            self.id_to_index.insert(file.id, idx);
        }
        self.files = files;
    }

    /// Initializes an empty library for progressive streaming batches from `root`.
    pub fn begin_streaming_load(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.files.clear();
        self.id_to_index.clear();
    }

    /// Appends a streamed batch of audio files into the live index in O(batch) time.
    pub fn append_files(&mut self, files: Vec<AudioFile>) {
        self.files.reserve(files.len());
        self.id_to_index.reserve(files.len());
        for file in files {
            let idx = self.files.len();
            self.id_to_index.insert(file.id, idx);
            self.files.push(file);
        }
    }

    /// Currently loaded root directory, if any.
    pub fn root(&self) -> Option<&PathBuf> {
        self.root.as_ref()
    }

    /// Total number of loaded audio files.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Returns `true` when no audio files are loaded.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Slice of all loaded audio files in storage order.
    pub fn all_files(&self) -> &[AudioFile] {
        &self.files
    }

    /// Looks up an audio file by [`FileId`] in O(1) time.
    pub fn get(&self, id: FileId) -> Option<&AudioFile> {
        self.id_to_index
            .get(&id)
            .and_then(|&idx| self.files.get(idx))
    }

    /// Mutably looks up an audio file by [`FileId`] in O(1) time.
    pub fn get_mut(&mut self, id: FileId) -> Option<&mut AudioFile> {
        let &idx = self.id_to_index.get(&id)?;
        self.files.get_mut(idx)
    }

    /// Removes `ids` from the in-memory library index (e.g. after deleting files from disk)
    /// and rebuilds the O(1) lookup map.
    pub fn remove_files(&mut self, ids: &[FileId]) -> usize {
        if ids.is_empty() {
            return 0;
        }
        let remove_set: HashSet<FileId> = ids.iter().copied().collect();
        let before = self.files.len();
        self.files.retain(|f| !remove_set.contains(&f.id));
        let removed = before.saturating_sub(self.files.len());
        if removed > 0 {
            self.id_to_index.clear();
            for (idx, file) in self.files.iter().enumerate() {
                self.id_to_index.insert(file.id, idx);
            }
        }
        removed
    }

    /// Count of files that currently have unsaved tag or filename changes.
    pub fn dirty_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.has_unsaved_changes())
            .count()
    }

    /// Total duration of all loaded files in milliseconds.
    pub fn total_duration_ms(&self) -> u64 {
        self.files.iter().map(|f| f.properties.duration_ms).sum()
    }

    /// Total size of all loaded files in bytes (exact `u64`).
    pub fn total_size_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.snapshot.file_size).sum()
    }

    /// Distinct sorted artist names present in the loaded library.
    pub fn distinct_artists(&self) -> Vec<String> {
        let mut seen: HashSet<&str> = HashSet::new();
        for file in &self.files {
            for artist in &file.metadata.artists {
                if !artist.is_empty() {
                    seen.insert(artist.as_str());
                }
            }
        }
        let mut result: Vec<String> = seen.into_iter().map(str::to_owned).collect();
        result.sort_unstable();
        result
    }

    /// Distinct sorted album titles present in the loaded library (optionally scoped to `artist`).
    pub fn distinct_albums(&self, artist: Option<&str>) -> Vec<String> {
        let mut seen: HashSet<&str> = HashSet::new();
        for file in &self.files {
            if let Some(target_artist) = artist
                && !file
                    .metadata
                    .artists
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(target_artist))
            {
                continue;
            }
            if let Some(album) = file.metadata.album.as_deref()
                && !album.is_empty()
            {
                seen.insert(album);
            }
        }
        let mut result: Vec<String> = seen.into_iter().map(str::to_owned).collect();
        result.sort_unstable();
        result
    }

    /// Returns immediate top-level subfolders under the currently open library root along with
    /// the number of loaded audio files inside each subfolder, sorted alphabetically.
    pub fn top_level_subfolders(&self) -> Vec<(String, PathBuf, usize)> {
        let Some(root) = self.root.as_deref() else {
            return Vec::new();
        };

        let mut counts: HashMap<String, usize> = HashMap::new();
        for file in &self.files {
            if let Ok(rel) = file.path.strip_prefix(root) {
                let mut comps = rel.components();
                if let Some(std::path::Component::Normal(dir_os)) = comps.next()
                    && comps.next().is_some()
                {
                    let name = dir_os.to_string_lossy().into_owned();
                    *counts.entry(name).or_insert(0) += 1;
                }
            }
        }

        let mut result: Vec<(String, PathBuf, usize)> = counts
            .into_iter()
            .map(|(name, count)| {
                let full_path = root.join(&name);
                (name, full_path, count)
            })
            .collect();
        result.sort_by(|a, b| {
            a.0.to_ascii_lowercase()
                .cmp(&b.0.to_ascii_lowercase())
                .then_with(|| a.0.cmp(&b.0))
        });
        result
    }

    /// Returns [`FileId`]s matching `filter`, ordered by `(sort_field, direction)` with
    /// deterministic filename tie-breaking and zero disk I/O.
    pub fn query(
        &self,
        filter: &LibraryFilter,
        sort_field: SortField,
        direction: SortDirection,
    ) -> Vec<FileId> {
        let query_lower = filter.search_query.trim().to_lowercase();
        let query_is_ascii = query_lower.is_ascii();
        let query_has_sep = query_lower.contains(';');

        let mut matching: Vec<&AudioFile> = self
            .files
            .iter()
            .filter(|file| {
                matches_filter(file, filter, &query_lower, query_is_ascii, query_has_sep)
            })
            .collect();

        matching.sort_by(|a, b| {
            let ord = compare_files(a, b, sort_field);
            let directed = match direction {
                SortDirection::Ascending => ord,
                SortDirection::Descending => ord.reverse(),
            };
            directed.then_with(|| a.effective_path().cmp(b.effective_path()))
        });

        matching.into_iter().map(|f| f.id).collect()
    }
}

fn matches_filter(
    file: &AudioFile,
    filter: &LibraryFilter,
    query_lower: &str,
    query_is_ascii: bool,
    query_has_sep: bool,
) -> bool {
    let quick_ok = match filter.quick_filter {
        QuickFilter::All => true,
        QuickFilter::MissingTags => {
            file.metadata
                .title
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
                || file.metadata.artists.iter().all(|s| s.trim().is_empty())
                || file
                    .metadata
                    .album
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
        }
        QuickFilter::MissingArtwork => file.metadata.artworks.is_empty(),
        QuickFilter::ModifiedOnly => file.has_unsaved_changes(),
        QuickFilter::ValidationIssues => !validate_metadata(&file.metadata, None).is_empty(),
    };
    if !quick_ok {
        return false;
    }

    if let Some(prefix) = &filter.folder_prefix
        && !file.path.starts_with(prefix)
    {
        return false;
    }

    if let Some(fmt) = filter.format
        && file.format != fmt
    {
        return false;
    }

    if let Some(artist) = &filter.artist
        && !file
            .metadata
            .artists
            .iter()
            .any(|a| a.eq_ignore_ascii_case(artist))
    {
        return false;
    }

    if let Some(album) = &filter.album
        && file
            .metadata
            .album
            .as_deref()
            .is_none_or(|a| !a.eq_ignore_ascii_case(album))
    {
        return false;
    }

    if query_lower.is_empty() {
        return true;
    }

    let path_matches = match file.effective_path().to_str() {
        Some(path_str) => contains_ci(path_str, query_lower, query_is_ascii),
        None => contains_ci(
            &file.effective_path().to_string_lossy(),
            query_lower,
            query_is_ascii,
        ),
    };
    if path_matches {
        return true;
    }

    let meta = &file.metadata;
    meta.title
        .as_deref()
        .is_some_and(|s| contains_ci(s, query_lower, query_is_ascii))
        || list_contains_ci(&meta.artists, query_lower, query_is_ascii, query_has_sep)
        || list_contains_ci(
            &meta.album_artists,
            query_lower,
            query_is_ascii,
            query_has_sep,
        )
        || meta
            .album
            .as_deref()
            .is_some_and(|s| contains_ci(s, query_lower, query_is_ascii))
        || list_contains_ci(&meta.genres, query_lower, query_is_ascii, query_has_sep)
        || meta
            .comment
            .as_deref()
            .is_some_and(|s| contains_ci(s, query_lower, query_is_ascii))
}

fn contains_ci(haystack: &str, needle_lower: &str, needle_is_ascii: bool) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if needle_is_ascii && haystack.is_ascii() {
        let hay = haystack.as_bytes();
        let needle = needle_lower.as_bytes();
        if needle.len() > hay.len() {
            return false;
        }
        let first = needle[0];
        let first_upper = first.to_ascii_uppercase();
        let limit = hay.len() - needle.len();
        for idx in 0..=limit {
            let b = hay[idx];
            if (b == first || b == first_upper)
                && hay[idx..idx + needle.len()].eq_ignore_ascii_case(needle)
            {
                return true;
            }
        }
        return false;
    }
    haystack.to_lowercase().contains(needle_lower)
}

fn list_contains_ci(
    items: &[String],
    needle_lower: &str,
    needle_is_ascii: bool,
    query_has_sep: bool,
) -> bool {
    if items.is_empty() {
        return false;
    }
    if items
        .iter()
        .any(|s| contains_ci(s, needle_lower, needle_is_ascii))
    {
        return true;
    }
    if query_has_sep && items.len() > 1 {
        let joined = items.join("; ");
        return contains_ci(&joined, needle_lower, needle_is_ascii);
    }
    false
}

fn compare_files(a: &AudioFile, b: &AudioFile, field: SortField) -> Ordering {
    match field {
        SortField::Filename => a.effective_path().cmp(b.effective_path()),
        SortField::Title => cmp_opt_ci(a.metadata.title.as_deref(), b.metadata.title.as_deref()),
        SortField::Artist => cmp_list_ci(&a.metadata.artists, &b.metadata.artists),
        SortField::AlbumArtist => cmp_list_ci(&a.metadata.album_artists, &b.metadata.album_artists),
        SortField::Album => cmp_opt_ci(a.metadata.album.as_deref(), b.metadata.album.as_deref()),
        SortField::Track => a.metadata.track.number.cmp(&b.metadata.track.number),
        SortField::Disc => a.metadata.disc.number.cmp(&b.metadata.disc.number),
        SortField::Year => a.metadata.release_date.cmp(&b.metadata.release_date),
        SortField::Genre => cmp_list_ci(&a.metadata.genres, &b.metadata.genres),
        SortField::Format => a.format.display_name().cmp(b.format.display_name()),
        SortField::Duration => a.properties.duration_ms.cmp(&b.properties.duration_ms),
        SortField::Bitrate => a.properties.bitrate_kbps.cmp(&b.properties.bitrate_kbps),
        SortField::SampleRate => a
            .properties
            .sample_rate_hz
            .cmp(&b.properties.sample_rate_hz),
        SortField::FileSize => a.snapshot.file_size.cmp(&b.snapshot.file_size),
        SortField::Modified => a
            .snapshot
            .modified_unix_secs
            .cmp(&b.snapshot.modified_unix_secs),
    }
}

fn cmp_str_ci(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        return a
            .bytes()
            .map(|c| c.to_ascii_lowercase())
            .cmp(b.bytes().map(|c| c.to_ascii_lowercase()));
    }
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

fn cmp_list_ci(a: &[String], b: &[String]) -> Ordering {
    match (a, b) {
        ([], []) => Ordering::Equal,
        ([], [_, ..]) => Ordering::Less,
        ([_, ..], []) => Ordering::Greater,
        ([x], [y]) => cmp_str_ci(x, y),
        _ => {
            let joined_a = a.join("; ");
            let joined_b = b.join("; ");
            cmp_str_ci(&joined_a, &joined_b)
        }
    }
}

fn cmp_opt_ci(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => cmp_str_ci(x, y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use musictag_core::{AudioProperties, DiskSnapshot, TagFormat, TrackMetadata, TrackNumber};

    use super::*;

    fn make_file(id: u64, path: &str, title: Option<&str>, artist: &str, track: u32) -> AudioFile {
        AudioFile::new(
            FileId(id),
            PathBuf::from(path),
            AudioFormat::Flac,
            Some(TagFormat::VorbisComments),
            AudioProperties {
                duration_ms: u64::from(track) * 60_000,
                ..AudioProperties::default()
            },
            TrackMetadata {
                title: title.map(str::to_owned),
                artists: if artist.is_empty() {
                    Vec::new()
                } else {
                    vec![artist.to_owned()]
                },
                album: Some("Northern Lights".to_owned()),
                track: TrackNumber {
                    number: Some(track),
                    total: Some(3),
                },
                ..TrackMetadata::default()
            },
            DiskSnapshot {
                file_size: 1_000 * id,
                ..DiskSnapshot::default()
            },
        )
    }

    #[test]
    fn filters_sorts_and_computes_facets() {
        let mut idx = LibraryIndex::new();
        idx.replace_all(
            PathBuf::from("/music"),
            vec![
                make_file(1, "/music/02.flac", Some("Zebra"), "Beta", 2),
                make_file(2, "/music/01.flac", Some("Alpha"), "Alpha Band", 1),
                make_file(3, "/music/03.flac", None, "", 3),
            ],
        );

        assert_eq!(idx.len(), 3);
        assert_eq!(idx.distinct_artists(), vec!["Alpha Band", "Beta"]);
        assert_eq!(idx.distinct_albums(None), vec!["Northern Lights"]);

        let by_track = idx.query(
            &LibraryFilter::default(),
            SortField::Track,
            SortDirection::Ascending,
        );
        assert_eq!(by_track, vec![FileId(2), FileId(1), FileId(3)]);

        let missing = idx.query(
            &LibraryFilter {
                quick_filter: QuickFilter::MissingTags,
                ..LibraryFilter::default()
            },
            SortField::Filename,
            SortDirection::Ascending,
        );
        assert_eq!(missing, vec![FileId(3)]);

        let search = idx.query(
            &LibraryFilter {
                search_query: "alpha".to_owned(),
                ..LibraryFilter::default()
            },
            SortField::Filename,
            SortDirection::Ascending,
        );
        assert_eq!(search, vec![FileId(2)]);
    }

    #[test]
    fn unicode_and_multi_artist_search_and_sort_match_semantics() {
        let mut f1 = make_file(1, "/music/a.flac", Some("Nuit"), "Élodie", 1);
        f1.metadata.artists = vec!["Élodie".to_owned(), "Guest Band".to_owned()];
        let f2 = make_file(2, "/music/b.flac", Some("Dawn"), "élodie", 2);
        let f3 = make_file(3, "/music/c.flac", Some("Midday"), "Beta", 3);

        let mut idx = LibraryIndex::new();
        idx.replace_all(PathBuf::from("/music"), vec![f1, f2, f3]);

        // Unicode case-insensitive search
        let uni = idx.query(
            &LibraryFilter {
                search_query: "élod".to_owned(),
                ..LibraryFilter::default()
            },
            SortField::Filename,
            SortDirection::Ascending,
        );
        assert_eq!(uni, vec![FileId(1), FileId(2)]);

        // Multi-artist semicolon search
        let multi = idx.query(
            &LibraryFilter {
                search_query: "élodie; guest".to_owned(),
                ..LibraryFilter::default()
            },
            SortField::Filename,
            SortDirection::Ascending,
        );
        assert_eq!(multi, vec![FileId(1)]);

        // Case-insensitive sort: Beta < élodie < Élodie; Guest Band
        let sorted = idx.query(
            &LibraryFilter::default(),
            SortField::Artist,
            SortDirection::Ascending,
        );
        assert_eq!(sorted, vec![FileId(3), FileId(2), FileId(1)]);
    }

    #[test]
    fn top_level_subfolders_and_folder_prefix_filter() {
        let mut idx = LibraryIndex::new();
        idx.replace_all(
            PathBuf::from("/music"),
            vec![
                make_file(1, "/music/Hip-Hop/a.mp3", Some("A"), "Art1", 1),
                make_file(2, "/music/Hip-Hop/90s/b.mp3", Some("B"), "Art2", 2),
                make_file(3, "/music/Albums/c.mp3", Some("C"), "Art3", 3),
                make_file(4, "/music/root_track.mp3", Some("D"), "Art4", 4),
            ],
        );

        let subs = idx.top_level_subfolders();
        assert_eq!(
            subs,
            vec![
                ("Albums".to_owned(), PathBuf::from("/music/Albums"), 1),
                ("Hip-Hop".to_owned(), PathBuf::from("/music/Hip-Hop"), 2),
            ]
        );

        let filtered = idx.query(
            &LibraryFilter {
                folder_prefix: Some(PathBuf::from("/music/Hip-Hop")),
                ..LibraryFilter::default()
            },
            SortField::Filename,
            SortDirection::Ascending,
        );
        assert_eq!(filtered, vec![FileId(2), FileId(1)]);
    }
}
