//! Free, zero-API-key track metadata & artwork lookup waterfall for **MusicTag**.
//!
//! Queries reliable public music databases in priority order before falling back to
//! paid/keyed audio recognition (Shazam):
//! 1. **MusicBrainz WS/2 Recording Search** + **Cover Art Archive** (no key, 1 req/sec)
//! 2. **Deezer Public Catalog API** (no key, generous rate limit, high-res `cover_xl`)
//! 3. **iTunes Search API** (no key, ~20 req/min, clean commercial metadata & `600x600` art)
//!
//! Every candidate is scored against artist/title token overlap and audio duration so
//! unrelated tracks are rejected rather than overwriting good metadata.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use musictag_core::{
    Artwork, ArtworkType, AudioFile, ImageFormat, ReleaseDate, TagCleanupOptions, TrackMetadata,
    clean_track_metadata,
};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::coverart::CoverArtArchiveClient;
use crate::error::ProviderError;

const MUSICBRAINZ_RECORDING_URL: &str = "https://musicbrainz.org/ws/2/recording";
const DEEZER_SEARCH_URL: &str = "https://api.deezer.com/search";
const ITUNES_SEARCH_URL: &str = "https://itunes.apple.com/search";
const MAX_ARTWORK_BYTES: usize = 10 * 1024 * 1024;
const MIN_MATCH_SCORE: u32 = 45;

/// Identifies which online provider produced a track match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LookupSource {
    /// MusicBrainz WS/2 + Cover Art Archive (free, no API key).
    MusicBrainz,
    /// Deezer Public Catalog API (free, no API key).
    Deezer,
    /// Apple iTunes Search API (free, no API key).
    ITunes,
}

impl LookupSource {
    /// Short user-facing source label indicating free lookup origin.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MusicBrainz => "MusicBrainz (Free)",
            Self::Deezer => "Deezer (Free)",
            Self::ITunes => "iTunes (Free)",
        }
    }
}

/// Normalized search hints extracted from an audio file's existing tags or filename.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackLookupQuery {
    /// Best available track title hint.
    pub title: Option<String>,
    /// Best available artist hint.
    pub artist: Option<String>,
    /// Optional album hint.
    pub album: Option<String>,
    /// Track duration in milliseconds for candidate verification.
    pub duration_ms: Option<u64>,
}

impl TrackLookupQuery {
    /// Extracts clean search hints from an [`AudioFile`]'s metadata, falling back to
    /// parsing a cleaned filename when tags are missing or blank.
    pub fn from_audio_file(file: &AudioFile) -> Self {
        let mut title = file
            .metadata
            .title
            .as_deref()
            .map(clean_query_piece)
            .filter(|s| !s.is_empty());
        let mut artist = {
            let joined = file
                .metadata
                .artists
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let cleaned = clean_query_piece(&joined);
            (!cleaned.is_empty()).then_some(cleaned)
        };
        let album = file
            .metadata
            .album
            .as_deref()
            .map(clean_query_piece)
            .filter(|s| !s.is_empty());

        if title.is_none() || artist.is_none() {
            let (fn_artist, fn_title) = parse_filename_hints(file.effective_path());
            if artist.is_none() {
                artist = fn_artist;
            }
            if title.is_none() {
                title = fn_title;
            }
        }

        // Discard generic useless hints like "Track 07" or "Untitled"
        if title.as_deref().is_some_and(is_generic_placeholder) {
            title = None;
        }
        if artist.as_deref().is_some_and(is_generic_placeholder) {
            artist = None;
        }

        let duration_ms = (file.properties.duration_ms > 0).then_some(file.properties.duration_ms);
        Self {
            title,
            artist,
            album,
            duration_ms,
        }
    }

    /// Returns `true` when there is enough non-generic text to query free metadata databases.
    pub fn has_usable_hint(&self) -> bool {
        self.title.as_deref().is_some_and(|s| s.len() >= 2)
            || (self.artist.as_deref().is_some_and(|s| s.len() >= 2)
                && self.album.as_deref().is_some_and(|s| s.len() >= 2))
    }

    /// Builds a single free-text search term combining artist and title (or album).
    pub fn combined_search_term(&self) -> String {
        let mut parts = Vec::new();
        if let Some(a) = &self.artist {
            parts.push(a.as_str());
        }
        if let Some(t) = &self.title {
            parts.push(t.as_str());
        } else if let Some(al) = &self.album {
            parts.push(al.as_str());
        }
        parts.join(" ")
    }
}

/// Normalized track metadata candidate returned by any free database provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackLookupMatch {
    /// Which free provider returned this candidate.
    pub source: LookupSource,
    /// Confidence score (`0..=100`) computed against the query & duration.
    pub confidence: u32,
    /// Track title.
    pub title: Option<String>,
    /// Primary artist.
    pub artist: Option<String>,
    /// Release / album title.
    pub album: Option<String>,
    /// Album artist, if distinct or known.
    pub album_artist: Option<String>,
    /// Primary genre.
    pub genre: Option<String>,
    /// Release date string (`YYYY` or `YYYY-MM-DD`).
    pub release_date: Option<String>,
    /// Track number on disc.
    pub track_number: Option<u32>,
    /// Total tracks on disc.
    pub track_total: Option<u32>,
    /// Disc number.
    pub disc_number: Option<u32>,
    /// Total discs in release.
    pub disc_total: Option<u32>,
    /// Tempo BPM, when supplied (e.g. Deezer).
    pub bpm: Option<u16>,
    /// International Standard Recording Code (ISRC).
    pub isrc: Option<String>,
    /// Record label / publisher.
    pub publisher: Option<String>,
    /// Direct HTTPS cover artwork URL, if available.
    pub cover_art_url: Option<String>,
    /// MusicBrainz Recording MBID, if matched via MusicBrainz.
    pub musicbrainz_recording_id: Option<String>,
    /// MusicBrainz Release MBID, if matched via MusicBrainz.
    pub musicbrainz_release_id: Option<String>,
    /// Candidate duration in milliseconds, used for scoring.
    pub duration_ms: Option<u64>,
}

/// Complete free lookup outcome including the winning match and optional downloaded cover art.
#[derive(Debug, Clone, PartialEq)]
pub struct FreeLookupResult {
    /// Best-scoring free database match.
    pub best_match: TrackLookupMatch,
    /// Optional downloaded front cover artwork ready to embed.
    pub artwork: Option<Artwork>,
}

/// Rate-limited client executing the free-first waterfall:
/// **MusicBrainz (+ Cover Art Archive) -> Deezer -> iTunes**.
pub struct FreeLookupClient {
    http: Client,
    caa: CoverArtArchiveClient,
    last_mb: Mutex<Option<Instant>>,
    last_deezer: Mutex<Option<Instant>>,
    last_itunes: Mutex<Option<Instant>>,
}

impl FreeLookupClient {
    /// Creates a new polite, rate-limited free lookup client.
    pub fn new(contact: &str) -> Result<Self, ProviderError> {
        let user_agent = format!(
            "MusicTag/{} ({})",
            env!("CARGO_PKG_VERSION"),
            if contact.trim().is_empty() {
                "https://musictag.dev"
            } else {
                contact.trim()
            }
        );
        let http = Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|err| ProviderError::Http {
                provider: "FreeLookup",
                message: err.to_string(),
            })?;
        let caa = CoverArtArchiveClient::new(contact)?;
        Ok(Self {
            http,
            caa,
            last_mb: Mutex::new(None),
            last_deezer: Mutex::new(None),
            last_itunes: Mutex::new(None),
        })
    }

    /// Runs the free-first lookup waterfall (**MusicBrainz -> Deezer -> iTunes**),
    /// returning the first confident match with optional embedded artwork.
    pub fn lookup_cancellable<F>(
        &self,
        query: &TrackLookupQuery,
        fetch_artwork: bool,
        is_cancelled: &F,
    ) -> Result<Option<FreeLookupResult>, ProviderError>
    where
        F: Fn() -> bool,
    {
        if !query.has_usable_hint() || is_cancelled() {
            return Ok(None);
        }

        let mut last_err: Option<ProviderError> = None;

        // 1. MusicBrainz Recording Search (+ Cover Art Archive)
        match self.search_musicbrainz(query) {
            Ok(Some(mut best)) => {
                let artwork = if fetch_artwork && !is_cancelled() {
                    self.fetch_musicbrainz_or_url_artwork(&mut best)
                } else {
                    None
                };
                return Ok(Some(FreeLookupResult {
                    best_match: best,
                    artwork,
                }));
            }
            Ok(None) => {}
            Err(err) => last_err = Some(err),
        }

        if is_cancelled() {
            return Ok(None);
        }

        // 2. Deezer Public Catalog API (fast, high-res cover_xl)
        match self.search_deezer(query) {
            Ok(Some(best)) => {
                let artwork = if fetch_artwork && !is_cancelled() {
                    best.cover_art_url
                        .as_deref()
                        .and_then(|url| self.download_https_artwork(url))
                } else {
                    None
                };
                return Ok(Some(FreeLookupResult {
                    best_match: best,
                    artwork,
                }));
            }
            Ok(None) => {}
            Err(err) => last_err = Some(err),
        }

        if is_cancelled() {
            return Ok(None);
        }

        // 3. Apple iTunes Search API (clean fallback metadata + 600x600 art)
        match self.search_itunes(query) {
            Ok(Some(best)) => {
                let artwork = if fetch_artwork && !is_cancelled() {
                    best.cover_art_url
                        .as_deref()
                        .and_then(|url| self.download_https_artwork(url))
                } else {
                    None
                };
                return Ok(Some(FreeLookupResult {
                    best_match: best,
                    artwork,
                }));
            }
            Ok(None) => {}
            Err(err) => last_err = Some(err),
        }

        // Only surface an error if all providers failed due to network/service outage
        if let Some(err) = last_err {
            return Err(err);
        }
        Ok(None)
    }

    fn search_musicbrainz(
        &self,
        query: &TrackLookupQuery,
    ) -> Result<Option<TrackLookupMatch>, ProviderError> {
        let lucene = build_recording_lucene_query(query);
        if lucene.is_empty() {
            return Ok(None);
        }
        pace(&self.last_mb, Duration::from_millis(1_100));

        let resp = self
            .http
            .get(MUSICBRAINZ_RECORDING_URL)
            .query(&[("query", lucene.as_str()), ("fmt", "json"), ("limit", "6")])
            .send()
            .map_err(|err| ProviderError::Http {
                provider: "MusicBrainz",
                message: err.to_string(),
            })?;
        let status = resp.status();
        if status.as_u16() == 429 || status.as_u16() == 503 {
            return Err(ProviderError::Api {
                provider: "MusicBrainz",
                message: "MusicBrainz is temporarily rate-limited - please retry shortly"
                    .to_owned(),
            });
        }
        if !status.is_success() {
            return Err(ProviderError::Api {
                provider: "MusicBrainz",
                message: format!("MusicBrainz returned HTTP {}", status.as_u16()),
            });
        }
        let body = resp.text().map_err(|err| ProviderError::Http {
            provider: "MusicBrainz",
            message: err.to_string(),
        })?;
        let candidates = parse_musicbrainz_recordings(&body, query)?;
        Ok(pick_best_candidate(candidates))
    }

    fn search_deezer(
        &self,
        query: &TrackLookupQuery,
    ) -> Result<Option<TrackLookupMatch>, ProviderError> {
        let q = build_deezer_query(query);
        if q.is_empty() {
            return Ok(None);
        }
        pace(&self.last_deezer, Duration::from_millis(160));

        let resp = self
            .http
            .get(DEEZER_SEARCH_URL)
            .query(&[("q", q.as_str()), ("limit", "8")])
            .send()
            .map_err(|err| ProviderError::Http {
                provider: "Deezer",
                message: err.to_string(),
            })?;
        let status = resp.status();
        if status.as_u16() == 429 {
            return Err(ProviderError::Api {
                provider: "Deezer",
                message: "Deezer is temporarily rate-limited - please retry shortly".to_owned(),
            });
        }
        if !status.is_success() {
            return Err(ProviderError::Api {
                provider: "Deezer",
                message: format!("Deezer returned HTTP {}", status.as_u16()),
            });
        }
        let body = resp.text().map_err(|err| ProviderError::Http {
            provider: "Deezer",
            message: err.to_string(),
        })?;
        let candidates = parse_deezer_search_json(&body, query)?;
        Ok(pick_best_candidate(candidates))
    }

    fn search_itunes(
        &self,
        query: &TrackLookupQuery,
    ) -> Result<Option<TrackLookupMatch>, ProviderError> {
        let term = query.combined_search_term();
        if term.trim().is_empty() {
            return Ok(None);
        }
        pace(&self.last_itunes, Duration::from_millis(3_100));

        let resp = self
            .http
            .get(ITUNES_SEARCH_URL)
            .query(&[
                ("term", term.as_str()),
                ("media", "music"),
                ("entity", "song"),
                ("limit", "8"),
            ])
            .send()
            .map_err(|err| ProviderError::Http {
                provider: "iTunes",
                message: err.to_string(),
            })?;
        let status = resp.status();
        if status.as_u16() == 429 {
            return Err(ProviderError::Api {
                provider: "iTunes",
                message: "iTunes is temporarily rate-limited - please retry shortly".to_owned(),
            });
        }
        if !status.is_success() {
            return Err(ProviderError::Api {
                provider: "iTunes",
                message: format!("iTunes returned HTTP {}", status.as_u16()),
            });
        }
        let body = resp.text().map_err(|err| ProviderError::Http {
            provider: "iTunes",
            message: err.to_string(),
        })?;
        let candidates = parse_itunes_search_json(&body, query)?;
        Ok(pick_best_candidate(candidates))
    }

    fn fetch_musicbrainz_or_url_artwork(&self, m: &mut TrackLookupMatch) -> Option<Artwork> {
        if let Some(mbid) = m.musicbrainz_release_id.as_deref()
            && let Ok(art) = self.caa.fetch_front_cover(mbid)
        {
            return Some(art);
        }
        m.cover_art_url
            .as_deref()
            .and_then(|url| self.download_https_artwork(url))
    }

    fn download_https_artwork(&self, url: &str) -> Option<Artwork> {
        if !url.starts_with("https://") {
            return None;
        }
        let resp = self.http.get(url).send().ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().ok()?.to_vec();
        if bytes.is_empty() || bytes.len() > MAX_ARTWORK_BYTES {
            return None;
        }
        let format = ImageFormat::from_magic_bytes(&bytes);
        if format == ImageFormat::Unknown {
            return None;
        }
        Some(Artwork {
            artwork_type: ArtworkType::FrontCover,
            mime_type: format.mime_type().to_owned(),
            description: "Online Cover Art".to_owned(),
            data: bytes,
            width: None,
            height: None,
        })
    }
}

/// Applies a [`TrackLookupMatch`] and optional [`Artwork`] onto `base`, returning
/// `(updated_metadata, fields_changed)`.
///
/// Treats whitespace-only existing values as empty so space-padded legacy tags are
/// always filled cleanly.
pub fn apply_lookup_to_metadata(
    base: &TrackMetadata,
    found: &TrackLookupMatch,
    artwork: Option<&Artwork>,
    overwrite_existing: bool,
) -> (TrackMetadata, usize) {
    let mut next = base.clone();
    let mut changed = 0usize;

    changed += set_opt_str(&mut next.title, found.title.as_ref(), overwrite_existing);
    changed += set_vec_str(&mut next.artists, found.artist.as_ref(), overwrite_existing);
    changed += set_vec_str(
        &mut next.album_artists,
        found.album_artist.as_ref().or(found.artist.as_ref()),
        overwrite_existing,
    );
    changed += set_opt_str(&mut next.album, found.album.as_ref(), overwrite_existing);
    changed += set_vec_str(&mut next.genres, found.genre.as_ref(), overwrite_existing);
    if let Some(raw_date) = &found.release_date
        && let Ok(parsed_date) = ReleaseDate::parse(raw_date)
    {
        changed += set_opt_copy(
            &mut next.release_date,
            Some(parsed_date),
            overwrite_existing,
        );
    }
    changed += set_opt_copy(
        &mut next.track.number,
        found.track_number,
        overwrite_existing,
    );
    changed += set_opt_copy(&mut next.track.total, found.track_total, overwrite_existing);
    changed += set_opt_copy(&mut next.disc.number, found.disc_number, overwrite_existing);
    changed += set_opt_copy(&mut next.disc.total, found.disc_total, overwrite_existing);
    changed += set_opt_copy(&mut next.bpm, found.bpm, overwrite_existing);
    changed += set_opt_str(&mut next.isrc, found.isrc.as_ref(), overwrite_existing);
    changed += set_opt_str(
        &mut next.publisher,
        found.publisher.as_ref(),
        overwrite_existing,
    );
    changed += set_opt_str(
        &mut next.musicbrainz.recording_id,
        found.musicbrainz_recording_id.as_ref(),
        false,
    );
    changed += set_opt_str(
        &mut next.musicbrainz.album_id,
        found.musicbrainz_release_id.as_ref(),
        false,
    );

    if let Some(art) = artwork
        && (overwrite_existing || next.artworks.is_empty())
    {
        next.artworks = vec![art.clone()];
        changed += 1;
    }

    (next, changed)
}

fn set_opt_str(slot: &mut Option<String>, candidate: Option<&String>, overwrite: bool) -> usize {
    if let Some(val) = candidate
        && (overwrite || slot.as_deref().is_none_or(|s| s.trim().is_empty()))
        && slot.as_deref() != Some(val.as_str())
    {
        *slot = Some(val.clone());
        return 1;
    }
    0
}

fn set_vec_str(slot: &mut Vec<String>, candidate: Option<&String>, overwrite: bool) -> usize {
    if let Some(val) = candidate
        && (overwrite || slot.iter().all(|s| s.trim().is_empty()))
    {
        let next = vec![val.clone()];
        if *slot != next {
            *slot = next;
            return 1;
        }
    }
    0
}

fn set_opt_copy<T: Copy + PartialEq>(
    slot: &mut Option<T>,
    candidate: Option<T>,
    overwrite: bool,
) -> usize {
    if let Some(val) = candidate
        && (overwrite || slot.is_none())
        && *slot != Some(val)
    {
        *slot = Some(val);
        return 1;
    }
    0
}

/// Builds a MusicBrainz WS/2 Lucene recording query string.
pub fn build_recording_lucene_query(query: &TrackLookupQuery) -> String {
    let mut parts = Vec::new();
    if let Some(title) = &query.title {
        parts.push(format!("recording:\"{}\"", escape_lucene(title)));
    }
    if let Some(artist) = &query.artist {
        parts.push(format!("artist:\"{}\"", escape_lucene(artist)));
    }
    if let Some(album) = &query.album {
        parts.push(format!("release:\"{}\"", escape_lucene(album)));
    }
    parts.join(" AND ")
}

/// Builds a structured Deezer search query string.
pub fn build_deezer_query(query: &TrackLookupQuery) -> String {
    let mut parts = Vec::new();
    if let Some(artist) = &query.artist {
        parts.push(format!("artist:\"{}\"", artist.replace('"', "")));
    }
    if let Some(title) = &query.title {
        parts.push(format!("track:\"{}\"", title.replace('"', "")));
    }
    if parts.is_empty() {
        query.combined_search_term()
    } else {
        parts.join(" ")
    }
}

/// Parses MusicBrainz WS/2 `/ws/2/recording` JSON into scored [`TrackLookupMatch`] candidates.
pub fn parse_musicbrainz_recordings(
    json_str: &str,
    query: &TrackLookupQuery,
) -> Result<Vec<TrackLookupMatch>, ProviderError> {
    let root: Value = serde_json::from_str(json_str).map_err(|e| ProviderError::Parse {
        provider: "MusicBrainz",
        message: e.to_string(),
    })?;
    let Some(recordings) = root.get("recordings").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for rec in recordings {
        let title = clean_opt(rec.get("title").and_then(Value::as_str));
        let artist = extract_mb_artist_credit(rec.get("artist-credit"));
        if title.is_none() && artist.is_none() {
            continue;
        }
        let duration_ms = rec.get("length").and_then(Value::as_u64);
        let rec_id = clean_opt(rec.get("id").and_then(Value::as_str));
        let isrc = rec
            .get("isrcs")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            .and_then(|s| clean_opt(Some(s)));
        let genre = rec
            .get("tags")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .max_by_key(|t| t.get("count").and_then(Value::as_i64).unwrap_or(0))
            })
            .and_then(|t| t.get("name").and_then(Value::as_str))
            .map(title_case_genre);

        let best_release = pick_best_mb_release(rec.get("releases").and_then(Value::as_array));
        let album = best_release.and_then(|r| clean_opt(r.get("title").and_then(Value::as_str)));
        let release_id = best_release.and_then(|r| clean_opt(r.get("id").and_then(Value::as_str)));
        let release_date = best_release
            .and_then(|r| clean_opt(r.get("date").and_then(Value::as_str)))
            .or_else(|| clean_opt(rec.get("first-release-date").and_then(Value::as_str)));
        let (track_number, track_total) =
            best_release.map_or((None, None), extract_mb_track_position);

        let confidence = score_candidate(query, title.as_deref(), artist.as_deref(), duration_ms);

        out.push(TrackLookupMatch {
            source: LookupSource::MusicBrainz,
            confidence,
            title,
            artist: artist.clone(),
            album,
            album_artist: artist,
            genre,
            release_date,
            track_number,
            track_total,
            disc_number: None,
            disc_total: None,
            bpm: None,
            isrc,
            publisher: None,
            cover_art_url: None,
            musicbrainz_recording_id: rec_id,
            musicbrainz_release_id: release_id,
            duration_ms,
        });
    }
    Ok(out)
}

/// Parses Deezer Public API `/search` JSON into scored [`TrackLookupMatch`] candidates.
pub fn parse_deezer_search_json(
    json_str: &str,
    query: &TrackLookupQuery,
) -> Result<Vec<TrackLookupMatch>, ProviderError> {
    let root: Value = serde_json::from_str(json_str).map_err(|e| ProviderError::Parse {
        provider: "Deezer",
        message: e.to_string(),
    })?;
    let Some(items) = root.get("data").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for item in items {
        let title = clean_opt(item.get("title").and_then(Value::as_str));
        let artist = clean_opt(
            item.get("artist")
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str),
        );
        if title.is_none() && artist.is_none() {
            continue;
        }
        let album_obj = item.get("album");
        let album = clean_opt(
            album_obj
                .and_then(|a| a.get("title"))
                .and_then(Value::as_str),
        );
        let cover_art_url = album_obj
            .and_then(|a| {
                a.get("cover_xl")
                    .or_else(|| a.get("cover_big"))
                    .or_else(|| a.get("cover_medium"))
            })
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .map(ToOwned::to_owned);
        let duration_ms = item
            .get("duration")
            .and_then(Value::as_u64)
            .map(|secs| secs.saturating_mul(1_000));
        let track_number = item
            .get("track_position")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0);
        let disc_number = item
            .get("disk_number")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0);
        let bpm = item
            .get("bpm")
            .and_then(Value::as_f64)
            .filter(|v| (20.0..=400.0).contains(v))
            .map(|v| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    v.round() as u16
                }
            });
        let release_date = clean_opt(item.get("release_date").and_then(Value::as_str));

        let confidence = score_candidate(query, title.as_deref(), artist.as_deref(), duration_ms);

        out.push(TrackLookupMatch {
            source: LookupSource::Deezer,
            confidence,
            title,
            artist: artist.clone(),
            album,
            album_artist: artist,
            genre: None,
            release_date,
            track_number,
            track_total: None,
            disc_number,
            disc_total: None,
            bpm,
            isrc: None,
            publisher: None,
            cover_art_url,
            musicbrainz_recording_id: None,
            musicbrainz_release_id: None,
            duration_ms,
        });
    }
    Ok(out)
}

/// Parses Apple iTunes Search API `/search` JSON into scored [`TrackLookupMatch`] candidates.
pub fn parse_itunes_search_json(
    json_str: &str,
    query: &TrackLookupQuery,
) -> Result<Vec<TrackLookupMatch>, ProviderError> {
    let root: Value = serde_json::from_str(json_str).map_err(|e| ProviderError::Parse {
        provider: "iTunes",
        message: e.to_string(),
    })?;
    let Some(results) = root.get("results").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };

    let mut out = Vec::new();
    for item in results {
        let title = clean_opt(item.get("trackName").and_then(Value::as_str));
        let artist = clean_opt(item.get("artistName").and_then(Value::as_str));
        if title.is_none() && artist.is_none() {
            continue;
        }
        let album = clean_opt(item.get("collectionName").and_then(Value::as_str));
        let album_artist = clean_opt(item.get("collectionArtistName").and_then(Value::as_str))
            .or_else(|| artist.clone());
        let genre = clean_opt(item.get("primaryGenreName").and_then(Value::as_str));
        let release_date = clean_opt(item.get("releaseDate").and_then(Value::as_str))
            .map(|raw| raw.split('T').next().unwrap_or(&raw).to_owned());
        let track_number = item
            .get("trackNumber")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0);
        let track_total = item
            .get("trackCount")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0);
        let disc_number = item
            .get("discNumber")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0);
        let disc_total = item
            .get("discCount")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0);
        let duration_ms = item.get("trackTimeMillis").and_then(Value::as_u64);
        let cover_art_url = item
            .get("artworkUrl100")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .map(upgrade_itunes_artwork_url);

        let confidence = score_candidate(query, title.as_deref(), artist.as_deref(), duration_ms);

        out.push(TrackLookupMatch {
            source: LookupSource::ITunes,
            confidence,
            title,
            artist,
            album,
            album_artist,
            genre,
            release_date,
            track_number,
            track_total,
            disc_number,
            disc_total,
            bpm: None,
            isrc: None,
            publisher: None,
            cover_art_url,
            musicbrainz_recording_id: None,
            musicbrainz_release_id: None,
            duration_ms,
        });
    }
    Ok(out)
}

fn pick_best_candidate(candidates: Vec<TrackLookupMatch>) -> Option<TrackLookupMatch> {
    candidates
        .into_iter()
        .filter(|c| c.confidence >= MIN_MATCH_SCORE)
        .max_by_key(|c| c.confidence)
}

fn score_candidate(
    query: &TrackLookupQuery,
    cand_title: Option<&str>,
    cand_artist: Option<&str>,
    cand_duration_ms: Option<u64>,
) -> u32 {
    let mut score: i32 = 0;

    if let (Some(qt), Some(ct)) = (query.title.as_deref(), cand_title) {
        let sim = token_overlap_ratio(qt, ct);
        #[allow(clippy::cast_possible_truncation)]
        {
            score += (sim * 55.0).round() as i32;
        }
    }

    if let (Some(qa), Some(ca)) = (query.artist.as_deref(), cand_artist) {
        let sim = token_overlap_ratio(qa, ca);
        #[allow(clippy::cast_possible_truncation)]
        {
            score += (sim * 35.0).round() as i32;
        }
    } else if query.artist.is_none() && cand_artist.is_some() {
        // Title-only query: rely more heavily on title + duration match
        score += 10;
    }

    if let (Some(qd), Some(cd)) = (query.duration_ms, cand_duration_ms) {
        let diff_secs = qd.abs_diff(cd) / 1_000;
        if diff_secs <= 4 {
            score += 15;
        } else if diff_secs <= 10 {
            score += 8;
        } else if diff_secs > 25 {
            score -= 25;
        }
    }

    u32::try_from(score.clamp(0, 100)).unwrap_or(0)
}

fn token_overlap_ratio(a: &str, b: &str) -> f32 {
    let ta = normalized_tokens(a);
    let tb = normalized_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let matches = ta.iter().filter(|t| tb.contains(t)).count();
    let denom = ta.len().max(tb.len());
    #[allow(clippy::cast_precision_loss)]
    {
        (matches as f32) / (denom as f32)
    }
}

fn normalized_tokens(raw: &str) -> Vec<String> {
    raw.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|tok| {
            !tok.is_empty()
                && !matches!(
                    *tok,
                    "feat" | "ft" | "official" | "audio" | "video" | "hd" | "hq" | "lyrics"
                )
        })
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_filename_hints(path: &Path) -> (Option<String>, Option<String>) {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return (None, None);
    };
    let spaced = stem.replace('_', " ");
    let stripped = strip_leading_track_num(&spaced);
    if stripped.is_empty() {
        return (None, None);
    }

    if let Some((left, right)) = stripped.split_once(" - ") {
        let artist = clean_query_piece(left);
        let title = clean_query_piece(right);
        return (
            (!artist.is_empty()).then_some(artist),
            (!title.is_empty()).then_some(title),
        );
    }
    let title = clean_query_piece(stripped);
    (None, (!title.is_empty()).then_some(title))
}

fn strip_leading_track_num(s: &str) -> &str {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i > 3 || i >= bytes.len() {
        return trimmed;
    }
    let rest = &trimmed[i..];
    if let Some(after) = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(" - "))
        .or_else(|| rest.strip_prefix("- "))
        .or_else(|| rest.strip_prefix(' '))
    {
        let candidate = after.trim();
        if !candidate.is_empty() {
            return candidate;
        }
    }
    trimmed
}

fn clean_query_piece(raw: &str) -> String {
    let probe = TrackMetadata {
        title: Some(raw.to_owned()),
        ..TrackMetadata::default()
    };
    let opts = TagCleanupOptions {
        strip_urls_and_handles: true,
        clear_junk_copyright: false,
        clear_comment: false,
        clear_copyright: false,
        clear_lyrics: false,
        strip_artist_track_numbers: false,
        strip_artist_prefix_tags: false,
        split_artist_song_jam: false,
        compilation_split: musictag_core::CompilationTitleSplit::Off,
        trim_and_collapse_whitespace: true,
    };
    let (cleaned_meta, _) = clean_track_metadata(&probe, &opts);
    let cleaned = cleaned_meta.title.unwrap_or_default();
    let without_noise = cleaned
        .replace("(Official Video)", "")
        .replace("(Official Audio)", "")
        .replace("[Official Video]", "")
        .replace("[Official Audio]", "")
        .replace("(Lyric Video)", "")
        .replace("(Audio)", "");
    without_noise
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_generic_placeholder(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    if matches!(
        lower.as_str(),
        "unknown" | "unknown artist" | "unknown title" | "untitled" | "various" | "various artists"
    ) {
        return true;
    }
    // Generic recorder / ripper filenames: "track 07", "track 07 unknown", "audio 01", "aud 2024"
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return true;
    }
    let is_prefix = matches!(
        tokens[0],
        "track" | "audio" | "aud" | "rec" | "recording" | "song"
    );
    is_prefix
        && tokens[1..].iter().all(|t| {
            t.chars().all(|c| c.is_ascii_digit()) || matches!(*t, "unknown" | "untitled" | "new")
        })
}

fn extract_mb_artist_credit(val: Option<&Value>) -> Option<String> {
    let arr = val?.as_array()?;
    let mut joined = String::new();
    for entry in arr {
        if let Some(name) = entry.get("name").and_then(Value::as_str).or_else(|| {
            entry
                .get("artist")
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str)
        }) {
            joined.push_str(name);
            if let Some(jp) = entry.get("joinphrase").and_then(Value::as_str) {
                joined.push_str(jp);
            }
        }
    }
    clean_opt(Some(&joined))
}

fn pick_best_mb_release(releases: Option<&Vec<Value>>) -> Option<&Value> {
    let list = releases?;
    // Prefer Official Album releases over compilations/bootlegs
    list.iter().max_by_key(|rel| {
        let mut rank = 0i32;
        if rel.get("status").and_then(Value::as_str) == Some("Official") {
            rank += 20;
        }
        let primary = rel
            .get("release-group")
            .and_then(|rg| rg.get("primary-type"))
            .and_then(Value::as_str);
        if primary == Some("Album") {
            rank += 15;
        } else if primary == Some("Single") || primary == Some("EP") {
            rank += 8;
        }
        let secondary = rel
            .get("release-group")
            .and_then(|rg| rg.get("secondary-types"))
            .and_then(Value::as_array);
        if secondary.is_some_and(|arr| {
            arr.iter()
                .any(|v| v.as_str() == Some("Compilation") || v.as_str() == Some("Live"))
        }) {
            rank -= 12;
        }
        if rel
            .get("date")
            .and_then(Value::as_str)
            .is_some_and(|d| !d.is_empty())
        {
            rank += 5;
        }
        rank
    })
}

fn extract_mb_track_position(release: &Value) -> (Option<u32>, Option<u32>) {
    let Some(medium) = release
        .get("media")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    else {
        return (None, None);
    };
    let track_total = medium
        .get("track-count")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0);
    let track_number = medium
        .get("track")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|t| t.get("number").and_then(Value::as_str))
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&n| n > 0);
    (track_number, track_total)
}

fn upgrade_itunes_artwork_url(url: &str) -> String {
    url.replace("100x100bb.jpg", "600x600bb.jpg")
        .replace("100x100bb.png", "600x600bb.png")
}

fn title_case_genre(raw: &str) -> String {
    raw.split_whitespace()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned)
}

fn escape_lucene(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"")
}

fn pace(slot: &Mutex<Option<Instant>>, min_interval: Duration) {
    if let Ok(mut guard) = slot.lock() {
        if let Some(prev) = *guard {
            let elapsed = prev.elapsed();
            if elapsed < min_interval {
                std::thread::sleep(min_interval.saturating_sub(elapsed));
            }
        }
        *guard = Some(Instant::now());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::path::PathBuf;

    use musictag_core::{AudioFormat, AudioProperties, DiskSnapshot, FileId, TagFormat};

    use super::*;

    fn dummy_file(name: &str, title: Option<&str>, artist: Option<&str>, dur_ms: u64) -> AudioFile {
        let meta = TrackMetadata {
            title: title.map(ToOwned::to_owned),
            artists: artist.map_or_else(Vec::new, |a| vec![a.to_owned()]),
            ..TrackMetadata::default()
        };
        AudioFile::new(
            FileId(1),
            PathBuf::from(format!("/music/{name}")),
            AudioFormat::Mp3,
            Some(TagFormat::Id3v24),
            AudioProperties {
                duration_ms: dur_ms,
                ..AudioProperties::default()
            },
            meta,
            DiskSnapshot::default(),
        )
    }

    #[test]
    fn extracts_filename_hints_and_rejects_generic_track_placeholders() {
        let f = dummy_file(
            "05 - Daft Punk - Instant Crush (Official Audio).mp3",
            None,
            None,
            337_000,
        );
        let q = TrackLookupQuery::from_audio_file(&f);
        assert_eq!(q.artist.as_deref(), Some("Daft Punk"));
        assert_eq!(q.title.as_deref(), Some("Instant Crush"));
        assert!(q.has_usable_hint());

        let unknown = dummy_file("Track_07_unknown.mp3", None, Some("   "), 240_000);
        let q2 = TrackLookupQuery::from_audio_file(&unknown);
        assert!(!q2.has_usable_hint());
    }

    #[test]
    fn parses_musicbrainz_recordings_and_prefers_official_studio_album() {
        let json = r#"{
          "recordings": [
            {
              "id": "rec-123",
              "title": "Instant Crush",
              "length": 337500,
              "artist-credit": [{"name": "Daft Punk", "joinphrase": ""}],
              "isrcs": ["USQX91300105"],
              "tags": [{"count": 4, "name": "electronic"}],
              "releases": [
                {
                  "id": "rel-comp",
                  "title": "Now Hits 2013",
                  "status": "Official",
                  "date": "2013-11-01",
                  "release-group": {"primary-type": "Album", "secondary-types": ["Compilation"]}
                },
                {
                  "id": "rel-album",
                  "title": "Random Access Memories",
                  "status": "Official",
                  "date": "2013-05-17",
                  "release-group": {"primary-type": "Album", "secondary-types": []},
                  "media": [{"track-count": 13, "track": [{"number": "5"}]}]
                }
              ]
            }
          ]
        }"#;
        let query = TrackLookupQuery {
            title: Some("Instant Crush".to_owned()),
            artist: Some("Daft Punk".to_owned()),
            album: None,
            duration_ms: Some(337_000),
        };
        let list = parse_musicbrainz_recordings(json, &query).expect("parse mb");
        let best = pick_best_candidate(list).expect("match");
        assert_eq!(best.source, LookupSource::MusicBrainz);
        assert_eq!(best.album.as_deref(), Some("Random Access Memories"));
        assert_eq!(best.musicbrainz_release_id.as_deref(), Some("rel-album"));
        assert_eq!(best.track_number, Some(5));
        assert_eq!(best.track_total, Some(13));
        assert_eq!(best.genre.as_deref(), Some("Electronic"));
        assert!(best.confidence >= 85);
    }

    #[test]
    fn parses_deezer_and_itunes_payloads_and_upgrades_artwork_url() {
        let deezer_json = r#"{
          "data": [
            {
              "title": "Midnight City",
              "duration": 243,
              "track_position": 2,
              "disk_number": 1,
              "bpm": 105.0,
              "artist": {"name": "M83"},
              "album": {
                "title": "Hurry Up, We're Dreaming",
                "cover_xl": "https://cdn-images.example.com/1000x1000.jpg"
              }
            }
          ]
        }"#;
        let q = TrackLookupQuery {
            title: Some("Midnight City".to_owned()),
            artist: Some("M83".to_owned()),
            album: None,
            duration_ms: Some(244_000),
        };
        let dz = pick_best_candidate(parse_deezer_search_json(deezer_json, &q).expect("dz"))
            .expect("dz match");
        assert_eq!(dz.source, LookupSource::Deezer);
        assert_eq!(dz.bpm, Some(105));
        assert_eq!(
            dz.cover_art_url.as_deref(),
            Some("https://cdn-images.example.com/1000x1000.jpg")
        );

        let itunes_json = r#"{
          "results": [
            {
              "trackName": "Midnight City",
              "artistName": "M83",
              "collectionName": "Hurry Up, We're Dreaming",
              "primaryGenreName": "Electronic",
              "releaseDate": "2011-10-18T12:00:00Z",
              "trackNumber": 2,
              "trackCount": 22,
              "discNumber": 1,
              "discCount": 2,
              "trackTimeMillis": 243960,
              "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/100x100bb.jpg"
            }
          ]
        }"#;
        let it = pick_best_candidate(parse_itunes_search_json(itunes_json, &q).expect("it"))
            .expect("it match");
        assert_eq!(it.source, LookupSource::ITunes);
        assert_eq!(it.release_date.as_deref(), Some("2011-10-18"));
        assert_eq!(it.track_total, Some(22));
        assert_eq!(
            it.cover_art_url.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/600x600bb.jpg")
        );
    }

    #[test]
    fn apply_lookup_fills_whitespace_only_tags_and_preserves_or_overwrites() {
        let base = TrackMetadata {
            title: Some("Old Title".to_owned()),
            artists: vec!["      ".to_owned()],
            ..TrackMetadata::default()
        };
        let found = TrackLookupMatch {
            source: LookupSource::MusicBrainz,
            confidence: 95,
            title: Some("Midnight City".to_owned()),
            artist: Some("M83".to_owned()),
            album: Some("Hurry Up, We're Dreaming".to_owned()),
            album_artist: Some("M83".to_owned()),
            genre: Some("Electronic".to_owned()),
            release_date: Some("2011-10-18".to_owned()),
            track_number: Some(2),
            track_total: Some(22),
            disc_number: Some(1),
            disc_total: Some(2),
            bpm: Some(105),
            isrc: None,
            publisher: None,
            cover_art_url: None,
            musicbrainz_recording_id: Some("rec-1".to_owned()),
            musicbrainz_release_id: Some("rel-1".to_owned()),
            duration_ms: Some(244_000),
        };
        let (filled, cnt) = apply_lookup_to_metadata(&base, &found, None, false);
        assert_eq!(filled.title.as_deref(), Some("Old Title"));
        assert_eq!(filled.artists, vec!["M83"]);
        assert_eq!(filled.album_artists, vec!["M83"]);
        assert!(cnt >= 10);

        let (overwritten, _) = apply_lookup_to_metadata(&base, &found, None, true);
        assert_eq!(overwritten.title.as_deref(), Some("Midnight City"));
    }
}
