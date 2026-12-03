//! Core audio file, metadata, artwork, and format capability models.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// Monotonic in-session identifier for a loaded audio file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FileId(pub u64);

/// Supported and known audio container/codec formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioFormat {
    /// MPEG-1/2 Audio Layer III.
    Mp3,
    /// MPEG-1/2 Audio Layer II.
    Mp2,
    /// Free Lossless Audio Codec.
    Flac,
    /// Ogg Vorbis.
    OggVorbis,
    /// Ogg Opus.
    Opus,
    /// Ogg Speex.
    Speex,
    /// ISO BMFF / MP4 audio container (`.mp4`, `.m4a`, `.m4b`, `.m4p`).
    Mp4,
    /// Raw ADTS AAC stream.
    Aac,
    /// RIFF WAVE audio.
    Wav,
    /// Audio Interchange File Format.
    Aiff,
    /// WavPack lossless/hybrid audio.
    WavPack,
    /// Musepack audio.
    Musepack,
    /// Monkey's Audio.
    MonkeysAudio,
    /// Windows Media Audio / ASF container.
    Wma,
    /// DSD Stream File.
    Dsf,
    /// Unrecognized or unsupported format.
    Unknown,
}

impl AudioFormat {
    /// Human-readable short display label for UI tables and reports.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Mp3 => "MP3",
            Self::Mp2 => "MP2",
            Self::Flac => "FLAC",
            Self::OggVorbis => "Ogg Vorbis",
            Self::Opus => "Opus",
            Self::Speex => "Speex",
            Self::Mp4 => "MP4 / M4A",
            Self::Aac => "AAC",
            Self::Wav => "WAV",
            Self::Aiff => "AIFF",
            Self::WavPack => "WavPack",
            Self::Musepack => "Musepack",
            Self::MonkeysAudio => "Monkey's Audio",
            Self::Wma => "WMA",
            Self::Dsf => "DSF",
            Self::Unknown => "Unknown",
        }
    }

    /// Common lowercase file extensions associated with this format (without leading dot).
    pub const fn common_extensions(self) -> &'static [&'static str] {
        match self {
            Self::Mp3 => &["mp3"],
            Self::Mp2 => &["mp2"],
            Self::Flac => &["flac", "fla"],
            Self::OggVorbis => &["ogg", "oga"],
            Self::Opus => &["opus"],
            Self::Speex => &["spx"],
            Self::Mp4 => &["m4a", "mp4", "m4b", "m4p", "m4v"],
            Self::Aac => &["aac"],
            Self::Wav => &["wav"],
            Self::Aiff => &["aiff", "aif", "aifc"],
            Self::WavPack => &["wv"],
            Self::Musepack => &["mpc", "mp+", "mpp"],
            Self::MonkeysAudio => &["ape", "mac"],
            Self::Wma => &["wma", "asf"],
            Self::Dsf => &["dsf"],
            Self::Unknown => &[],
        }
    }

    /// Best-effort format hint from a file extension (used only as a candidate filter;
    /// actual identification is performed via content probing in `musictag-metadata`).
    pub fn hint_from_extension(ext: &str) -> Self {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "mp3" => Self::Mp3,
            "mp2" => Self::Mp2,
            "flac" | "fla" => Self::Flac,
            "ogg" | "oga" => Self::OggVorbis,
            "opus" => Self::Opus,
            "spx" => Self::Speex,
            "m4a" | "mp4" | "m4b" | "m4p" | "m4v" => Self::Mp4,
            "aac" => Self::Aac,
            "wav" => Self::Wav,
            "aiff" | "aif" | "aifc" => Self::Aiff,
            "wv" => Self::WavPack,
            "mpc" | "mp+" | "mpp" => Self::Musepack,
            "ape" | "mac" => Self::MonkeysAudio,
            "wma" | "asf" => Self::Wma,
            "dsf" => Self::Dsf,
            _ => Self::Unknown,
        }
    }
}

impl fmt::Display for AudioFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// Metadata tagging container standards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TagFormat {
    /// Legacy ID3v1 / ID3v1.1.
    Id3v1,
    /// ID3v2.2 (3-byte frame IDs).
    Id3v22,
    /// ID3v2.3.
    Id3v23,
    /// ID3v2.4.
    Id3v24,
    /// Xiph Vorbis Comments (FLAC, Ogg Vorbis, Opus, Speex).
    VorbisComments,
    /// APEv2 metadata tag.
    ApeV2,
    /// MP4 / iTunes `ilst` metadata atoms.
    Mp4Ilst,
    /// RIFF INFO chunks (WAV).
    RiffInfo,
    /// AIFF text chunks.
    AiffText,
    /// ASF metadata attributes (WMA).
    Asf,
    /// Unrecognized or absent tag format.
    Unknown,
}

impl TagFormat {
    /// Human-readable display label.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Id3v1 => "ID3v1",
            Self::Id3v22 => "ID3v2.2",
            Self::Id3v23 => "ID3v2.3",
            Self::Id3v24 => "ID3v2.4",
            Self::VorbisComments => "Vorbis Comments",
            Self::ApeV2 => "APEv2",
            Self::Mp4Ilst => "MP4 Atoms",
            Self::RiffInfo => "RIFF INFO",
            Self::AiffText => "AIFF Text",
            Self::Asf => "ASF",
            Self::Unknown => "Unknown",
        }
    }
}

impl fmt::Display for TagFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// Read, write, artwork, and custom-field capabilities for a specific audio format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct FormatCapabilities {
    /// Target audio format.
    pub format: AudioFormat,
    /// Whether metadata reading is implemented and verified.
    pub can_read: bool,
    /// Whether metadata writing is implemented and verified.
    pub can_write: bool,
    /// Tag standards supported by this format.
    pub supported_tags: Vec<TagFormat>,
    /// Whether embedded album artwork is supported.
    pub supports_artwork: bool,
    /// Whether multiple embedded artwork entries are supported.
    pub supports_multiple_artworks: bool,
    /// Whether arbitrary custom key-value fields are preserved and editable.
    pub supports_custom_fields: bool,
}

/// Technical audio stream properties extracted from container/stream headers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioProperties {
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// Average or nominal bitrate in kbps.
    pub bitrate_kbps: Option<u32>,
    /// Sample rate in Hertz (e.g., 44100, 48000).
    pub sample_rate_hz: Option<u32>,
    /// Bit depth for lossless PCM formats (e.g., 16, 24).
    pub bit_depth: Option<u8>,
    /// Channel count (1 = mono, 2 = stereo, etc.).
    pub channels: Option<u8>,
    /// Variable bitrate indicator, when known.
    pub is_vbr: Option<bool>,
    /// Codec description or profile (e.g., "FLAC", "AAC LC", "Opus").
    pub codec: Option<String>,
}

impl AudioProperties {
    /// Formats duration as `M:SS` or `H:MM:SS` for display in UI tables.
    pub fn formatted_duration(&self) -> String {
        let total_secs = self.duration_ms / 1_000;
        let hours = total_secs / 3_600;
        let minutes = (total_secs % 3_600) / 60;
        let seconds = total_secs % 60;
        if hours > 0 {
            format!("{hours}:{minutes:02}:{seconds:02}")
        } else {
            format!("{minutes}:{seconds:02}")
        }
    }
}

/// Structured calendar release date supporting year-only, year-month, and full ISO dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ReleaseDate {
    /// Four-digit calendar year (e.g., 2026).
    pub year: u16,
    /// Optional month (`1..=12`).
    pub month: Option<u8>,
    /// Optional day of month (`1..=31`, only valid when `month` is `Some`).
    pub day: Option<u8>,
}

impl ReleaseDate {
    /// Creates a year-only release date.
    pub const fn from_year(year: u16) -> Self {
        Self {
            year,
            month: None,
            day: None,
        }
    }

    /// Parses `YYYY`, `YYYY-MM`, or `YYYY-MM-DD` (also tolerates trailing timestamps like
    /// `YYYY-MM-DDTHH:MM:SSZ` by extracting the date prefix).
    pub fn parse(input: &str) -> Result<Self, CoreError> {
        let trimmed = input.trim();
        let date_part = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
        let parts: Vec<&str> = date_part.split('-').collect();

        let make_err = || CoreError::InvalidReleaseDate {
            input: input.to_owned(),
        };

        match parts.as_slice() {
            [y] if y.len() == 4 => {
                let year = y.parse::<u16>().map_err(|_| make_err())?;
                Ok(Self::from_year(year))
            }
            [y, m] if y.len() == 4 && (1..=2).contains(&m.len()) => {
                let year = y.parse::<u16>().map_err(|_| make_err())?;
                let month = m.parse::<u8>().map_err(|_| make_err())?;
                if !(1..=12).contains(&month) {
                    return Err(make_err());
                }
                Ok(Self {
                    year,
                    month: Some(month),
                    day: None,
                })
            }
            [y, m, d]
                if y.len() == 4 && (1..=2).contains(&m.len()) && (1..=2).contains(&d.len()) =>
            {
                let year = y.parse::<u16>().map_err(|_| make_err())?;
                let month = m.parse::<u8>().map_err(|_| make_err())?;
                let day = d.parse::<u8>().map_err(|_| make_err())?;
                if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
                    return Err(make_err());
                }
                Ok(Self {
                    year,
                    month: Some(month),
                    day: Some(day),
                })
            }
            _ => Err(make_err()),
        }
    }
}

impl fmt::Display for ReleaseDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.month, self.day) {
            (Some(m), Some(d)) => write!(f, "{:04}-{m:02}-{d:02}", self.year),
            (Some(m), None) => write!(f, "{:04}-{m:02}", self.year),
            _ => write!(f, "{:04}", self.year),
        }
    }
}

const fn is_leap_year(year: u16) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Track number and optional total track count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TrackNumber {
    /// 1-based track index.
    pub number: Option<u32>,
    /// Optional total tracks on the disc/album.
    pub total: Option<u32>,
}

impl TrackNumber {
    /// Parses `"3"`, `"03"`, or `"3/12"` into a `TrackNumber`.
    pub fn parse_pair(input: &str) -> Result<Self, CoreError> {
        let (number, total) = parse_u32_pair("track", input)?;
        Ok(Self { number, total })
    }

    /// Formats the track number with zero-padding to `width` digits (e.g., `"03"` or `"03/12"`).
    pub fn format_padded(&self, width: usize) -> Option<String> {
        match (self.number, self.total) {
            (Some(n), Some(t)) => Some(format!("{n:0width$}/{t:0width$}")),
            (Some(n), None) => Some(format!("{n:0width$}")),
            (None, _) => None,
        }
    }

    /// Returns `true` when neither number nor total is set.
    pub const fn is_empty(&self) -> bool {
        self.number.is_none() && self.total.is_none()
    }
}

/// Disc number and optional total disc count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiscNumber {
    /// 1-based disc index.
    pub number: Option<u32>,
    /// Optional total discs in the release.
    pub total: Option<u32>,
}

impl DiscNumber {
    /// Parses `"1"`, `"01"`, or `"1/2"` into a `DiscNumber`.
    pub fn parse_pair(input: &str) -> Result<Self, CoreError> {
        let (number, total) = parse_u32_pair("disc", input)?;
        Ok(Self { number, total })
    }

    /// Formats the disc number with zero-padding to `width` digits.
    pub fn format_padded(&self, width: usize) -> Option<String> {
        match (self.number, self.total) {
            (Some(n), Some(t)) => Some(format!("{n:0width$}/{t:0width$}")),
            (Some(n), None) => Some(format!("{n:0width$}")),
            (None, _) => None,
        }
    }

    /// Returns `true` when neither number nor total is set.
    pub const fn is_empty(&self) -> bool {
        self.number.is_none() && self.total.is_none()
    }
}

fn parse_u32_pair(
    field: &'static str,
    input: &str,
) -> Result<(Option<u32>, Option<u32>), CoreError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok((None, None));
    }

    let make_err = || CoreError::InvalidNumberPair {
        field,
        input: input.to_owned(),
    };

    if let Some((left, right)) = trimmed.split_once('/') {
        let left_t = left.trim();
        let right_t = right.trim();
        let num = if left_t.is_empty() {
            None
        } else {
            Some(left_t.parse::<u32>().map_err(|_| make_err())?)
        };
        let tot = if right_t.is_empty() {
            None
        } else {
            Some(right_t.parse::<u32>().map_err(|_| make_err())?)
        };
        if num.is_none() && tot.is_none() {
            return Err(make_err());
        }
        Ok((num, tot))
    } else {
        let num = trimmed.parse::<u32>().map_err(|_| make_err())?;
        Ok((Some(num), None))
    }
}

/// Standard ID3v2 APIC / FLAC `METADATA_BLOCK_PICTURE` artwork classifications.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ArtworkType {
    /// Other image type (0).
    Other = 0,
    /// 32x32 PNG file icon (1).
    FileIcon = 1,
    /// Other file icon (2).
    OtherFileIcon = 2,
    /// Cover (front) (3).
    #[default]
    FrontCover = 3,
    /// Cover (back) (4).
    BackCover = 4,
    /// Leaflet page (5).
    LeafletPage = 5,
    /// Media (e.g., label side of CD) (6).
    Media = 6,
    /// Lead artist / lead performer / soloist (7).
    LeadArtist = 7,
    /// Artist / performer (8).
    Artist = 8,
    /// Conductor (9).
    Conductor = 9,
    /// Band / Orchestra (10).
    Band = 10,
    /// Composer (11).
    Composer = 11,
    /// Lyricist / text writer (12).
    Lyricist = 12,
    /// Recording location (13).
    RecordingLocation = 13,
    /// During recording (14).
    DuringRecording = 14,
    /// During performance (15).
    DuringPerformance = 15,
    /// Movie / video screen capture (16).
    ScreenCapture = 16,
    /// A bright coloured fish (17).
    BrightColouredFish = 17,
    /// Illustration (18).
    Illustration = 18,
    /// Band / artist logotype (19).
    BandLogo = 19,
    /// Publisher / studio logotype (20).
    PublisherLogo = 20,
}

impl ArtworkType {
    /// Infers a sensible artwork type from an image filename (e.g., `back.jpg` -> `BackCover`).
    pub fn infer_from_filename(filename: &str) -> Self {
        let lower = filename.to_ascii_lowercase();
        if lower.contains("back") || lower.contains("rear") {
            Self::BackCover
        } else if lower.contains("leaflet") || lower.contains("booklet") || lower.contains("inlay")
        {
            Self::LeafletPage
        } else if lower.contains("media") || lower.contains("disc") || lower.contains("cd") {
            Self::Media
        } else if lower.contains("artist") || lower.contains("band") {
            Self::Artist
        } else if lower.contains("logo") {
            Self::BandLogo
        } else if lower.contains("icon") {
            Self::FileIcon
        } else {
            Self::FrontCover
        }
    }
}

/// Supported embedded image encoding formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImageFormat {
    /// JPEG image (`image/jpeg`).
    Jpeg,
    /// PNG image (`image/png`).
    Png,
    /// GIF image (`image/gif`).
    Gif,
    /// WebP image (`image/webp`).
    Webp,
    /// BMP image (`image/bmp`).
    Bmp,
    /// Unknown or unrecognized image format.
    Unknown,
}

impl ImageFormat {
    /// Detects image format from leading magic bytes.
    pub fn from_magic_bytes(data: &[u8]) -> Self {
        if data.len() >= 3 && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF {
            Self::Jpeg
        } else if data.len() >= 8 && &data[..8] == b"\x89PNG\r\n\x1a\n" {
            Self::Png
        } else if data.len() >= 6 && (&data[..6] == b"GIF87a" || &data[..6] == b"GIF89a") {
            Self::Gif
        } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
            Self::Webp
        } else if data.len() >= 2 && &data[..2] == b"BM" {
            Self::Bmp
        } else {
            Self::Unknown
        }
    }

    /// Standard MIME type for this image format.
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Bmp => "image/bmp",
            Self::Unknown => "application/octet-stream",
        }
    }
}

/// Embedded album artwork attached to an audio file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artwork {
    /// Semantic picture role (e.g., front cover, back cover).
    pub artwork_type: ArtworkType,
    /// MIME type string (e.g., `image/jpeg`, `image/png`).
    pub mime_type: String,
    /// Optional human-readable description.
    pub description: String,
    /// Raw encoded image bytes.
    pub data: Vec<u8>,
    /// Image width in pixels, when decoded/known.
    pub width: Option<u32>,
    /// Image height in pixels, when decoded/known.
    pub height: Option<u32>,
}

impl Artwork {
    /// Detects the image encoding format from `data` magic bytes.
    pub fn detected_format(&self) -> ImageFormat {
        ImageFormat::from_magic_bytes(&self.data)
    }

    /// Size of the raw encoded image in bytes.
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }
}

/// MusicBrainz identifier fields supported across modern tag formats.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicBrainzIds {
    /// MusicBrainz Recording ID (`MUSICBRAINZ_TRACKID` / UFID).
    pub recording_id: Option<String>,
    /// MusicBrainz Release Track ID (`MUSICBRAINZ_RELEASETRACKID`).
    pub track_id: Option<String>,
    /// MusicBrainz Release / Album ID (`MUSICBRAINZ_ALBUMID`).
    pub album_id: Option<String>,
    /// MusicBrainz Artist ID (`MUSICBRAINZ_ARTISTID`).
    pub artist_id: Option<String>,
    /// MusicBrainz Album Artist ID (`MUSICBRAINZ_ALBUMARTISTID`).
    pub album_artist_id: Option<String>,
    /// MusicBrainz Release Group ID (`MUSICBRAINZ_RELEASEGROUPID`).
    pub release_group_id: Option<String>,
}

impl MusicBrainzIds {
    /// Returns `true` when no MusicBrainz identifiers are set.
    pub const fn is_empty(&self) -> bool {
        self.recording_id.is_none()
            && self.track_id.is_none()
            && self.album_id.is_none()
            && self.artist_id.is_none()
            && self.album_artist_id.is_none()
            && self.release_group_id.is_none()
    }
}

/// User-defined or format-specific custom metadata entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomField {
    /// Case-preserving field key (e.g., `REPLAYGAIN_TRACK_GAIN`, `MOOD`).
    pub key: String,
    /// UTF-8 field value.
    pub value: String,
}

/// Unified, format-independent metadata representation for a single audio track.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackMetadata {
    /// Track title.
    pub title: Option<String>,
    /// One or more track artists (preserving multi-value artists natively).
    pub artists: Vec<String>,
    /// Album or release title.
    pub album: Option<String>,
    /// One or more album artists.
    pub album_artists: Vec<String>,
    /// Track number and optional track total.
    pub track: TrackNumber,
    /// Disc number and optional disc total.
    pub disc: DiscNumber,
    /// One or more genre labels.
    pub genres: Vec<String>,
    /// Structured release date (year, year-month, or full ISO date).
    pub release_date: Option<ReleaseDate>,
    /// One or more composers.
    pub composers: Vec<String>,
    /// Original artist / performer.
    pub original_artist: Option<String>,
    /// Copyright notice.
    pub copyright: Option<String>,
    /// Record label or publisher.
    pub publisher: Option<String>,
    /// Related website / URL.
    pub url: Option<String>,
    /// Software or person that encoded the file.
    pub encoded_by: Option<String>,
    /// Freeform comment.
    pub comment: Option<String>,
    /// Unsynchronized lyrics text.
    pub lyrics: Option<String>,
    /// Tempo in beats per minute.
    pub bpm: Option<u16>,
    /// International Standard Recording Code.
    pub isrc: Option<String>,
    /// MusicBrainz identifiers.
    pub musicbrainz: MusicBrainzIds,
    /// Additional user-editable custom fields.
    pub custom_fields: Vec<CustomField>,
    /// Embedded album artwork images.
    pub artworks: Vec<Artwork>,
}

impl TrackMetadata {
    /// Joined artist string for single-column display.
    pub fn artist_display(&self) -> String {
        self.artists.join("; ")
    }

    /// Joined album artist string for single-column display.
    pub fn album_artist_display(&self) -> String {
        self.album_artists.join("; ")
    }

    /// Joined genre string for single-column display.
    pub fn genre_display(&self) -> String {
        self.genres.join("; ")
    }

    /// Returns `true` when all known fields, custom fields, and artworks are empty.
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.artists.is_empty()
            && self.album.is_none()
            && self.album_artists.is_empty()
            && self.track.is_empty()
            && self.disc.is_empty()
            && self.genres.is_empty()
            && self.release_date.is_none()
            && self.composers.is_empty()
            && self.original_artist.is_none()
            && self.copyright.is_none()
            && self.publisher.is_none()
            && self.url.is_none()
            && self.encoded_by.is_none()
            && self.comment.is_none()
            && self.lyrics.is_none()
            && self.bpm.is_none()
            && self.isrc.is_none()
            && self.musicbrainz.is_empty()
            && self.custom_fields.is_empty()
            && self.artworks.is_empty()
    }

    /// Lists human-readable names of fields that differ from `other`.
    pub fn changed_fields(&self, other: &Self) -> Vec<&'static str> {
        let mut changed = Vec::new();
        if self.title != other.title {
            changed.push("title");
        }
        if self.artists != other.artists {
            changed.push("artists");
        }
        if self.album != other.album {
            changed.push("album");
        }
        if self.album_artists != other.album_artists {
            changed.push("album_artists");
        }
        if self.track != other.track {
            changed.push("track");
        }
        if self.disc != other.disc {
            changed.push("disc");
        }
        if self.genres != other.genres {
            changed.push("genres");
        }
        if self.release_date != other.release_date {
            changed.push("release_date");
        }
        if self.composers != other.composers {
            changed.push("composers");
        }
        if self.original_artist != other.original_artist {
            changed.push("original_artist");
        }
        if self.copyright != other.copyright {
            changed.push("copyright");
        }
        if self.publisher != other.publisher {
            changed.push("publisher");
        }
        if self.url != other.url {
            changed.push("url");
        }
        if self.encoded_by != other.encoded_by {
            changed.push("encoded_by");
        }
        if self.comment != other.comment {
            changed.push("comment");
        }
        if self.lyrics != other.lyrics {
            changed.push("lyrics");
        }
        if self.bpm != other.bpm {
            changed.push("bpm");
        }
        if self.isrc != other.isrc {
            changed.push("isrc");
        }
        if self.musicbrainz != other.musicbrainz {
            changed.push("musicbrainz");
        }
        if self.custom_fields != other.custom_fields {
            changed.push("custom_fields");
        }
        if self.artworks != other.artworks {
            changed.push("artworks");
        }
        changed
    }
}

/// Filesystem snapshot captured when an audio file is loaded, used to detect external changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskSnapshot {
    /// Modification timestamp (whole seconds since Unix epoch).
    pub modified_unix_secs: Option<u64>,
    /// Modification timestamp sub-second nanoseconds.
    pub modified_subsec_nanos: Option<u32>,
    /// File length in bytes.
    pub file_size: u64,
    /// Whether the file was marked read-only on disk.
    pub read_only: bool,
}

/// Unsaved change status for an [`AudioFile`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DirtyState {
    /// Working metadata and filename match the last loaded/saved disk state.
    #[default]
    Clean,
    /// Tag metadata has unsaved edits.
    TagsModified,
    /// Pending filename/path rename has not yet been committed.
    FilenameModified,
    /// Both tag metadata and filename have unsaved edits.
    BothModified,
}

impl DirtyState {
    /// Returns `true` if any unsaved change exists.
    pub const fn is_dirty(self) -> bool {
        !matches!(self, Self::Clean)
    }
}

/// Aggregate model representing an audio file loaded in a MusicTag workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioFile {
    /// Stable in-session identifier.
    pub id: FileId,
    /// Current path on disk.
    pub path: PathBuf,
    /// Pending destination path if a rename is queued.
    pub pending_path: Option<PathBuf>,
    /// Detected audio container/codec format.
    pub format: AudioFormat,
    /// Primary detected tag container format.
    pub tag_format: Option<TagFormat>,
    /// Technical audio stream properties.
    pub properties: AudioProperties,
    /// Current working metadata (includes unsaved edits).
    pub metadata: TrackMetadata,
    /// Baseline metadata matching the last read/save on disk.
    pub original_metadata: TrackMetadata,
    /// Filesystem metadata captured at load/save time for conflict detection.
    pub snapshot: DiskSnapshot,
    /// Whether embedded album artwork bytes have been loaded (`false` during fast/lazy network scans).
    #[serde(default = "default_true")]
    pub artwork_loaded: bool,
}

const fn default_true() -> bool {
    true
}

impl AudioFile {
    /// Constructs a freshly loaded `AudioFile` with identical working and baseline metadata.
    pub fn new(
        id: FileId,
        path: PathBuf,
        format: AudioFormat,
        tag_format: Option<TagFormat>,
        properties: AudioProperties,
        metadata: TrackMetadata,
        snapshot: DiskSnapshot,
    ) -> Self {
        Self {
            id,
            path,
            pending_path: None,
            format,
            tag_format,
            properties,
            original_metadata: metadata.clone(),
            metadata,
            snapshot,
            artwork_loaded: true,
        }
    }

    /// Builder helper to mark whether embedded artwork bytes were loaded during scan.
    #[must_use]
    pub const fn with_artwork_loaded(mut self, loaded: bool) -> Self {
        self.artwork_loaded = loaded;
        self
    }

    /// Hydrates lazily-deferred embedded artwork without clobbering unsaved user artwork edits.
    pub fn hydrate_artworks(&mut self, artworks: Vec<Artwork>) {
        let user_edited_art = self.metadata.artworks != self.original_metadata.artworks;
        self.original_metadata.artworks.clone_from(&artworks);
        if !user_edited_art {
            self.metadata.artworks = artworks;
        }
        self.artwork_loaded = true;
    }

    /// Computes the current [`DirtyState`] by comparing working values against disk baseline.
    pub fn dirty_state(&self) -> DirtyState {
        let tags_dirty = self.metadata != self.original_metadata;
        let name_dirty = self
            .pending_path
            .as_ref()
            .is_some_and(|pending| pending != &self.path);

        match (tags_dirty, name_dirty) {
            (false, false) => DirtyState::Clean,
            (true, false) => DirtyState::TagsModified,
            (false, true) => DirtyState::FilenameModified,
            (true, true) => DirtyState::BothModified,
        }
    }

    /// Returns `true` if tags or filename have unsaved modifications.
    pub fn has_unsaved_changes(&self) -> bool {
        self.dirty_state().is_dirty()
    }

    /// Active display path (pending rename path if set, otherwise on-disk path).
    pub fn effective_path(&self) -> &Path {
        self.pending_path.as_deref().unwrap_or(self.path.as_path())
    }

    /// Reverts working metadata and any pending rename back to the last saved baseline.
    pub fn revert(&mut self) {
        self.metadata = self.original_metadata.clone();
        self.pending_path = None;
    }

    /// Updates the disk baseline after a successful save/rename commit.
    pub fn mark_committed(&mut self, new_snapshot: DiskSnapshot) {
        if let Some(new_path) = self.pending_path.take() {
            self.path = new_path;
        }
        self.original_metadata = self.metadata.clone();
        self.snapshot = new_snapshot;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn release_date_parsing_and_formatting() {
        let year_only = ReleaseDate::parse("2024").expect("valid year");
        assert_eq!(year_only.to_string(), "2024");

        let year_month = ReleaseDate::parse("2024-7").expect("valid year-month");
        assert_eq!(year_month.to_string(), "2024-07");

        let leap_day = ReleaseDate::parse("2024-02-29").expect("valid leap day");
        assert_eq!(leap_day.to_string(), "2024-02-29");

        let with_timestamp = ReleaseDate::parse("2026-11-28T15:00:00Z").expect("iso timestamp");
        assert_eq!(with_timestamp.to_string(), "2026-11-28");

        assert!(ReleaseDate::parse("2023-02-29").is_err());
        assert!(ReleaseDate::parse("2024-13-01").is_err());
        assert!(ReleaseDate::parse("abcd").is_err());
    }

    #[test]
    fn track_and_disc_pair_parsing() {
        let trk = TrackNumber::parse_pair("03/12").expect("valid track pair");
        assert_eq!(trk.number, Some(3));
        assert_eq!(trk.total, Some(12));
        assert_eq!(trk.format_padded(2).as_deref(), Some("03/12"));

        let single = TrackNumber::parse_pair("7").expect("single track");
        assert_eq!(single.format_padded(2).as_deref(), Some("07"));

        let empty = DiscNumber::parse_pair("   ").expect("empty disc");
        assert!(empty.is_empty());

        assert!(TrackNumber::parse_pair("/").is_err());
        assert!(TrackNumber::parse_pair("abc/12").is_err());
    }

    #[test]
    fn image_magic_detection_and_artwork_type_heuristic() {
        assert_eq!(
            ImageFormat::from_magic_bytes(&[0xFF, 0xD8, 0xFF, 0xE0]),
            ImageFormat::Jpeg
        );
        assert_eq!(
            ImageFormat::from_magic_bytes(b"\x89PNG\r\n\x1a\nrest"),
            ImageFormat::Png
        );
        assert_eq!(
            ImageFormat::from_magic_bytes(b"RIFF\x00\x00\x00\x00WEBP"),
            ImageFormat::Webp
        );
        assert_eq!(ImageFormat::from_magic_bytes(b"nope"), ImageFormat::Unknown);

        assert_eq!(
            ArtworkType::infer_from_filename("Album_Back.jpg"),
            ArtworkType::BackCover
        );
        assert_eq!(
            ArtworkType::infer_from_filename("cover.png"),
            ArtworkType::FrontCover
        );
        assert_eq!(
            ArtworkType::infer_from_filename("disc1_cd.png"),
            ArtworkType::Media
        );
    }

    #[test]
    fn audio_file_dirty_state_and_revert() {
        let meta = TrackMetadata {
            title: Some("Northern Lights".to_owned()),
            artists: vec!["The Signals".to_owned()],
            ..TrackMetadata::default()
        };
        let mut file = AudioFile::new(
            FileId(1),
            PathBuf::from("/music/01.flac"),
            AudioFormat::Flac,
            Some(TagFormat::VorbisComments),
            AudioProperties {
                duration_ms: 272_000,
                ..AudioProperties::default()
            },
            meta,
            DiskSnapshot::default(),
        );

        assert_eq!(file.dirty_state(), DirtyState::Clean);
        assert_eq!(file.properties.formatted_duration(), "4:32");

        file.metadata.title = Some("After Hours".to_owned());
        assert_eq!(file.dirty_state(), DirtyState::TagsModified);
        assert_eq!(
            file.metadata.changed_fields(&file.original_metadata),
            vec!["title"]
        );

        file.pending_path = Some(PathBuf::from("/music/01 - After Hours.flac"));
        assert_eq!(file.dirty_state(), DirtyState::BothModified);

        file.revert();
        assert_eq!(file.dirty_state(), DirtyState::Clean);
        assert_eq!(file.metadata.title.as_deref(), Some("Northern Lights"));
    }
}
