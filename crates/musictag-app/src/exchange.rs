//! CSV and JSON metadata export and import for MusicTag libraries.

use std::path::PathBuf;

use musictag_core::{AudioFile, CoreError, DiscNumber, ReleaseDate, TrackMetadata, TrackNumber};
use serde::{Deserialize, Serialize};

/// Flat, human-editable metadata record used for CSV and JSON import/export.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataExportRecord {
    /// Original file path (or basename when matching imported records).
    pub path: String,
    /// Track title.
    pub title: String,
    /// Semicolon-separated track artists.
    pub artists: String,
    /// Album title.
    pub album: String,
    /// Semicolon-separated album artists.
    pub album_artists: String,
    /// Track number.
    pub track_number: Option<u32>,
    /// Total tracks.
    pub track_total: Option<u32>,
    /// Disc number.
    pub disc_number: Option<u32>,
    /// Total discs.
    pub disc_total: Option<u32>,
    /// Release date (`YYYY`, `YYYY-MM`, or `YYYY-MM-DD`).
    pub release_date: String,
    /// Semicolon-separated genres.
    pub genres: String,
    /// Semicolon-separated composers.
    pub composers: String,
    /// Record label / publisher.
    pub publisher: String,
    /// Copyright notice.
    pub copyright: String,
    /// Tempo in BPM.
    pub bpm: Option<u16>,
    /// ISRC code.
    pub isrc: String,
    /// Freeform comment.
    pub comment: String,
}

impl MetadataExportRecord {
    /// Builds an export record from a loaded [`AudioFile`].
    pub fn from_audio_file(file: &AudioFile) -> Self {
        let m = &file.metadata;
        Self {
            path: file.effective_path().to_string_lossy().into_owned(),
            title: m.title.clone().unwrap_or_default(),
            artists: m.artist_display(),
            album: m.album.clone().unwrap_or_default(),
            album_artists: m.album_artist_display(),
            track_number: m.track.number,
            track_total: m.track.total,
            disc_number: m.disc.number,
            disc_total: m.disc.total,
            release_date: m.release_date.map_or_else(String::new, |d| d.to_string()),
            genres: m.genre_display(),
            composers: m.composers.join("; "),
            publisher: m.publisher.clone().unwrap_or_default(),
            copyright: m.copyright.clone().unwrap_or_default(),
            bpm: m.bpm,
            isrc: m.isrc.clone().unwrap_or_default(),
            comment: m.comment.clone().unwrap_or_default(),
        }
    }

    /// Applies non-empty fields from this record onto a clone of `base`, preserving
    /// artworks, MusicBrainz IDs, lyrics, and custom fields.
    pub fn apply_onto(&self, base: &TrackMetadata) -> TrackMetadata {
        let mut next = base.clone();
        next.title = opt_non_empty(&self.title);
        next.artists = split_semi(&self.artists);
        next.album = opt_non_empty(&self.album);
        next.album_artists = split_semi(&self.album_artists);
        next.track = TrackNumber {
            number: self.track_number,
            total: self.track_total,
        };
        next.disc = DiscNumber {
            number: self.disc_number,
            total: self.disc_total,
        };
        next.release_date = if self.release_date.trim().is_empty() {
            None
        } else {
            ReleaseDate::parse(&self.release_date).ok()
        };
        next.genres = split_semi(&self.genres);
        next.composers = split_semi(&self.composers);
        next.publisher = opt_non_empty(&self.publisher);
        next.copyright = opt_non_empty(&self.copyright);
        next.bpm = self.bpm;
        next.isrc = opt_non_empty(&self.isrc);
        next.comment = opt_non_empty(&self.comment);
        next
    }
}

/// Serializes `files` as pretty-printed JSON.
pub fn export_metadata_json(files: &[AudioFile]) -> Result<String, CoreError> {
    let records: Vec<MetadataExportRecord> = files
        .iter()
        .map(MetadataExportRecord::from_audio_file)
        .collect();
    serde_json::to_string_pretty(&records).map_err(|err| CoreError::Filesystem {
        path: PathBuf::from("<json-export>"),
        message: format!("failed to serialize metadata to JSON: {err}"),
    })
}

/// Parses previously exported JSON metadata records.
pub fn import_metadata_json(raw: &str) -> Result<Vec<MetadataExportRecord>, CoreError> {
    serde_json::from_str(raw).map_err(|err| CoreError::Filesystem {
        path: PathBuf::from("<json-import>"),
        message: format!("failed to parse JSON metadata import: {err}"),
    })
}

/// Serializes `files` as RFC 4180 CSV with a header row.
pub fn export_metadata_csv(files: &[AudioFile]) -> Result<String, CoreError> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    for file in files {
        let rec = MetadataExportRecord::from_audio_file(file);
        writer.serialize(rec).map_err(|err| CoreError::Filesystem {
            path: PathBuf::from("<csv-export>"),
            message: format!("failed to write CSV record: {err}"),
        })?;
    }
    let bytes = writer.into_inner().map_err(|err| CoreError::Filesystem {
        path: PathBuf::from("<csv-export>"),
        message: format!("failed to flush CSV output: {err}"),
    })?;
    String::from_utf8(bytes).map_err(|err| CoreError::Filesystem {
        path: PathBuf::from("<csv-export>"),
        message: format!("CSV output was not valid UTF-8: {err}"),
    })
}

/// Parses RFC 4180 CSV metadata records.
pub fn import_metadata_csv(raw: &str) -> Result<Vec<MetadataExportRecord>, CoreError> {
    let mut reader = csv::Reader::from_reader(raw.as_bytes());
    let mut records = Vec::new();
    for row in reader.deserialize() {
        let rec: MetadataExportRecord = row.map_err(|err| CoreError::Filesystem {
            path: PathBuf::from("<csv-import>"),
            message: format!("failed to parse CSV metadata row: {err}"),
        })?;
        records.push(rec);
    }
    Ok(records)
}

fn opt_non_empty(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn split_semi(s: &str) -> Vec<String> {
    s.split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use musictag_core::{AudioFormat, AudioProperties, DiskSnapshot, FileId, TagFormat};

    use super::*;

    fn sample_file() -> AudioFile {
        AudioFile::new(
            FileId(1),
            PathBuf::from("/music/01 - Northern Lights.flac"),
            AudioFormat::Flac,
            Some(TagFormat::VorbisComments),
            AudioProperties::default(),
            TrackMetadata {
                title: Some("Northern Lights".to_owned()),
                artists: vec!["The Signals".to_owned(), "Élodie".to_owned()],
                album: Some("After Hours".to_owned()),
                track: TrackNumber {
                    number: Some(1),
                    total: Some(8),
                },
                release_date: Some(ReleaseDate::from_year(2026)),
                genres: vec!["Electronic".to_owned()],
                bpm: Some(124),
                ..TrackMetadata::default()
            },
            DiskSnapshot::default(),
        )
    }

    #[test]
    fn json_and_csv_round_trip() {
        let files = vec![sample_file()];

        let json = export_metadata_json(&files).expect("export json");
        let from_json = import_metadata_json(&json).expect("import json");
        assert_eq!(from_json.len(), 1);
        assert_eq!(from_json[0].title, "Northern Lights");
        assert_eq!(from_json[0].artists, "The Signals; Élodie");
        assert_eq!(from_json[0].bpm, Some(124));

        let csv_text = export_metadata_csv(&files).expect("export csv");
        let from_csv = import_metadata_csv(&csv_text).expect("import csv");
        assert_eq!(from_csv, from_json);
    }
}
