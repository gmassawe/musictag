//! Optional Shazam audio recognition client ([shazam-api.com](https://shazam-api.com/))
//! and offline-testable v2 async polling parser.
//!
//! Implements the `shazam-api.com` v2 workflow:
//! 1. `POST /api/v2/recognize` with `Authorization: Bearer <API_KEY>` and multipart audio `file`.
//! 2. When the API responds with `status: "processing"` and `resultsUrl` / `uuid`, polls
//!    `GET /api/v2/results/{uuid}` (respecting `Retry-After` and cooperative cancellation)
//!    until `status` becomes `"success"`, `"no_matches"`, or `"failed"`.
//!
//! Never executes network calls automatically or in the background during folder scans
//! unless explicitly triggered by the user.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use musictag_core::{Artwork, ArtworkType, ImageFormat, ReleaseDate, TrackMetadata};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ProviderError;

/// Default Shazam recognition API endpoint (`https://shazam-api.com/api/v2/recognize`).
pub const DEFAULT_SHAZAM_ENDPOINT: &str = "https://shazam-api.com/api/v2/recognize";

/// Upper bound on raw audio bytes uploaded in a single Shazam recognition request (`15 MiB`).
pub const MAX_SHAZAM_UPLOAD_BYTES: usize = 15 * 1024 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(1_500);
const POLL_CANCEL_SLICE: Duration = Duration::from_millis(200);
const MAX_POLL_WAIT: Duration = Duration::from_secs(90);

/// Structured track metadata returned by Shazam audio recognition.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ShazamMatch {
    /// Recognized track title.
    pub title: Option<String>,
    /// Recognized primary artist string.
    pub artist: Option<String>,
    /// Recognized album or release title, if supplied.
    pub album: Option<String>,
    /// Recognized primary genre, if supplied.
    pub genre: Option<String>,
    /// Release year or date string (`YYYY` or `YYYY-MM-DD`), if supplied.
    pub release_date: Option<String>,
    /// Record label / publisher name, if supplied.
    pub label: Option<String>,
    /// International Standard Recording Code (ISRC), if supplied.
    pub isrc: Option<String>,
    /// Direct cover artwork URL, if supplied.
    pub cover_art_url: Option<String>,
    /// Matched offset inside the audio file in seconds, if supplied.
    pub timecode_secs: Option<f64>,
    /// Optional Spotify outbound link.
    pub spotify_url: Option<String>,
    /// Optional Apple Music outbound link.
    pub apple_music_url: Option<String>,
}

impl ShazamMatch {
    /// Returns `true` when at least one core track identifier (`title` or `artist`) is present.
    pub fn has_core_metadata(&self) -> bool {
        self.title.is_some() || self.artist.is_some()
    }
}

/// Complete Shazam recognition outcome including the top match and optional downloaded cover art.
#[derive(Debug, Clone, PartialEq)]
pub struct ShazamRecognition {
    /// Primary recognized track candidate.
    pub best_match: ShazamMatch,
    /// All recognized candidates returned by the API.
    pub all_matches: Vec<ShazamMatch>,
    /// Optional downloaded front cover artwork ready to embed.
    pub artwork: Option<Artwork>,
}

/// Parsed state of a Shazam v2 recognize or poll response.
#[derive(Debug, Clone, PartialEq)]
pub enum ShazamPollState {
    /// Recognition is still running on the server; poll `results_url` again.
    Processing {
        /// Resolved or relative URL to poll for results (e.g. `/api/v2/results/<uuid>`).
        results_url: String,
    },
    /// Recognition completed with one or more track matches.
    Success(Vec<ShazamMatch>),
    /// Recognition completed cleanly, but no matching song was found.
    NoMatches,
    /// Recognition failed with a clean human-readable error message.
    Failed(String),
}

/// Optional HTTP client for the Shazam recognition API (`https://shazam-api.com/`).
pub struct ShazamClient {
    http: Client,
    api_key: String,
    endpoint: String,
}

impl ShazamClient {
    /// Creates a Shazam API client configured with a Bearer API key and optional custom endpoint.
    pub fn new(
        api_key: &str,
        endpoint: Option<&str>,
        contact_url: &str,
    ) -> Result<Self, ProviderError> {
        let trimmed_key = api_key.trim().to_owned();
        if trimmed_key.is_empty() {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: "Missing Shazam API key - configure it in Settings -> Artwork & Online"
                    .to_owned(),
            });
        }
        let resolved_endpoint = endpoint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_SHAZAM_ENDPOINT)
            .to_owned();
        if !resolved_endpoint.starts_with("https://") && !resolved_endpoint.starts_with("http://") {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: "Shazam endpoint URL must begin with https:// or http://".to_owned(),
            });
        }

        let user_agent = format!("MusicTag/{} ({contact_url})", env!("CARGO_PKG_VERSION"));
        let http = Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(45))
            .build()
            .map_err(|err| ProviderError::Api {
                provider: "Shazam",
                message: format!("Could not initialize Shazam connection: {err}"),
            })?;

        Ok(Self {
            http,
            api_key: trimmed_key,
            endpoint: resolved_endpoint,
        })
    }

    /// Returns the configured Shazam recognition endpoint URL.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Uploads an audio file (capped at [`MAX_SHAZAM_UPLOAD_BYTES`]) and polls until recognition
    /// finishes, returning all matches.
    pub fn recognize_file(&self, path: &Path) -> Result<Vec<ShazamMatch>, ProviderError> {
        self.recognize_file_cancellable(path, &|| false)
    }

    /// Uploads an audio file and polls until recognition finishes or `is_cancelled()` returns `true`.
    pub fn recognize_file_cancellable(
        &self,
        path: &Path,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<ShazamMatch>, ProviderError> {
        let mut file = File::open(path).map_err(|err| ProviderError::Api {
            provider: "Shazam",
            message: format!("Could not open audio file: {err}"),
        })?;

        let mut audio_bytes = Vec::new();
        file.by_ref()
            .take(MAX_SHAZAM_UPLOAD_BYTES as u64)
            .read_to_end(&mut audio_bytes)
            .map_err(|err| ProviderError::Api {
                provider: "Shazam",
                message: format!("Could not read audio file: {err}"),
            })?;

        if audio_bytes.is_empty() {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: "Audio file is empty".to_owned(),
            });
        }

        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio.mp3");
        let mime = audio_mime_for_path(path);
        let boundary = make_multipart_boundary();
        let payload = build_multipart_file_body(&boundary, "file", filename, mime, &audio_bytes);

        let resp = self
            .http
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(payload)
            .send()
            .map_err(|err| ProviderError::Api {
                provider: "Shazam",
                message: friendly_transport_error(&err),
            })?;

        let status = resp.status();
        let body = resp.text().map_err(|err| ProviderError::Api {
            provider: "Shazam",
            message: format!("Could not read Shazam response: {err}"),
        })?;
        if !status.is_success() {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: friendly_http_error(status.as_u16(), &body),
            });
        }

        match parse_shazam_poll_state(&body)? {
            ShazamPollState::Success(matches) => Ok(matches),
            ShazamPollState::NoMatches => Ok(Vec::new()),
            ShazamPollState::Failed(msg) => Err(ProviderError::Api {
                provider: "Shazam",
                message: msg,
            }),
            ShazamPollState::Processing { results_url } => {
                let full_url = resolve_results_url(&self.endpoint, &results_url);
                self.poll_results(&full_url, is_cancelled)
            }
        }
    }

    /// Recognizes a track from a public media URL (such as a video or streaming link)
    /// and polls until completion.
    pub fn recognize_url(&self, media_url: &str) -> Result<Vec<ShazamMatch>, ProviderError> {
        let trimmed = media_url.trim();
        if trimmed.is_empty() {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: "Media URL cannot be empty".to_owned(),
            });
        }

        let resp = self
            .http
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .form(&[("url", trimmed)])
            .send()
            .map_err(|err| ProviderError::Api {
                provider: "Shazam",
                message: friendly_transport_error(&err),
            })?;

        let status = resp.status();
        let body = resp.text().map_err(|err| ProviderError::Api {
            provider: "Shazam",
            message: format!("Could not read Shazam response: {err}"),
        })?;
        if !status.is_success() {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: friendly_http_error(status.as_u16(), &body),
            });
        }

        match parse_shazam_poll_state(&body)? {
            ShazamPollState::Success(matches) => Ok(matches),
            ShazamPollState::NoMatches => Ok(Vec::new()),
            ShazamPollState::Failed(msg) => Err(ProviderError::Api {
                provider: "Shazam",
                message: msg,
            }),
            ShazamPollState::Processing { results_url } => {
                let full_url = resolve_results_url(&self.endpoint, &results_url);
                self.poll_results(&full_url, &|| false)
            }
        }
    }

    fn poll_results(
        &self,
        results_url: &str,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<ShazamMatch>, ProviderError> {
        let started = Instant::now();
        let mut next_delay = POLL_INTERVAL;

        loop {
            if !sleep_cancellable(next_delay, is_cancelled) {
                return Ok(Vec::new());
            }
            if started.elapsed() >= MAX_POLL_WAIT {
                return Err(ProviderError::Api {
                    provider: "Shazam",
                    message: "Shazam recognition timed out while processing audio".to_owned(),
                });
            }

            let resp = self
                .http
                .get(results_url)
                .bearer_auth(&self.api_key)
                .send()
                .map_err(|err| ProviderError::Api {
                    provider: "Shazam",
                    message: friendly_transport_error(&err),
                })?;

            let status = resp.status();
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|secs| Duration::from_secs(secs.clamp(2, 15)));
            let body = resp.text().map_err(|err| ProviderError::Api {
                provider: "Shazam",
                message: format!("Could not read Shazam poll response: {err}"),
            })?;

            if status.as_u16() == 429 {
                next_delay = retry_after.unwrap_or(Duration::from_secs(3));
                continue;
            }
            if !status.is_success() {
                return Err(ProviderError::Api {
                    provider: "Shazam",
                    message: friendly_http_error(status.as_u16(), &body),
                });
            }

            next_delay = POLL_INTERVAL;
            match parse_shazam_poll_state(&body)? {
                ShazamPollState::Processing { .. } => {}
                ShazamPollState::Success(matches) => return Ok(matches),
                ShazamPollState::NoMatches => return Ok(Vec::new()),
                ShazamPollState::Failed(msg) => {
                    return Err(ProviderError::Api {
                        provider: "Shazam",
                        message: msg,
                    });
                }
            }
        }
    }

    /// Downloads cover artwork returned by Shazam and wraps it as an [`Artwork`].
    pub fn fetch_artwork(&self, cover_url: &str) -> Result<Artwork, ProviderError> {
        let trimmed = cover_url.trim();
        if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: "Cover artwork URL must begin with https:// or http://".to_owned(),
            });
        }

        let resp = self
            .http
            .get(trimmed)
            .send()
            .map_err(|err| ProviderError::Api {
                provider: "Shazam",
                message: friendly_transport_error(&err),
            })?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: "Could not download cover artwork from Shazam".to_owned(),
            });
        }
        let bytes = resp
            .bytes()
            .map_err(|err| ProviderError::Api {
                provider: "Shazam",
                message: format!("Could not read cover artwork bytes: {err}"),
            })?
            .to_vec();
        if bytes.is_empty() {
            return Err(ProviderError::Api {
                provider: "Shazam",
                message: "Downloaded cover artwork was empty".to_owned(),
            });
        }
        let format = ImageFormat::from_magic_bytes(&bytes);
        Ok(Artwork {
            artwork_type: ArtworkType::FrontCover,
            mime_type: format.mime_type().to_owned(),
            description: "Shazam Cover Art".to_owned(),
            data: bytes,
            width: None,
            height: None,
        })
    }

    /// Recognizes an audio file (polling asynchronously if needed) and optionally downloads cover art.
    pub fn recognize_and_enrich(
        &self,
        path: &Path,
        fetch_artwork: bool,
    ) -> Result<Option<ShazamRecognition>, ProviderError> {
        self.recognize_and_enrich_cancellable(path, fetch_artwork, &|| false)
    }

    /// Recognizes an audio file with cooperative cancellation support and optional cover art fetch.
    pub fn recognize_and_enrich_cancellable(
        &self,
        path: &Path,
        fetch_artwork: bool,
        is_cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<ShazamRecognition>, ProviderError> {
        let matches = self.recognize_file_cancellable(path, is_cancelled)?;
        let Some(best_match) = matches
            .iter()
            .find(|m| m.has_core_metadata())
            .cloned()
            .or_else(|| matches.first().cloned())
        else {
            return Ok(None);
        };

        let artwork = if fetch_artwork
            && !is_cancelled()
            && let Some(url) = best_match.cover_art_url.as_deref()
        {
            self.fetch_artwork(url).ok()
        } else {
            None
        };

        Ok(Some(ShazamRecognition {
            best_match,
            all_matches: matches,
            artwork,
        }))
    }
}

/// Returns `true` when an error message indicates a fatal account/key problem (invalid key or
/// out of balance) so batch lookups can stop immediately instead of repeating failing requests.
pub fn is_fatal_account_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("invalid api key")
        || lower.contains("invalid shazam api key")
        || lower.contains("missing api key")
        || lower.contains("missing or invalid")
        || lower.contains("out of balance")
        || lower.contains("suspended")
        || lower.contains("unauthorized")
}

/// Resolves a relative Shazam `resultsUrl` (such as `"/api/v2/results/9c1e4d7a"`) against the
/// configured recognition endpoint origin.
pub fn resolve_results_url(endpoint: &str, results_url: &str) -> String {
    let trimmed = results_url.trim();
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return trimmed.to_owned();
    }
    let origin = extract_origin(endpoint);
    if trimmed.starts_with('/') {
        format!("{origin}{trimmed}")
    } else {
        format!("{origin}/{trimmed}")
    }
}

fn extract_origin(url: &str) -> &str {
    if let Some(scheme_end) = url.find("://") {
        let after_scheme = &url[scheme_end + 3..];
        if let Some(path_start) = after_scheme.find('/') {
            return &url[..scheme_end + 3 + path_start];
        }
    }
    url.trim_end_matches('/')
}

fn sleep_cancellable(total: Duration, is_cancelled: &dyn Fn() -> bool) -> bool {
    let mut remaining = total;
    while !remaining.is_zero() {
        if is_cancelled() {
            return false;
        }
        let step = remaining.min(POLL_CANCEL_SLICE);
        std::thread::sleep(step);
        remaining = remaining.saturating_sub(step);
    }
    !is_cancelled()
}

/// Merges a [`ShazamRecognition`] onto a clone of `base` [`TrackMetadata`], returning the updated
/// metadata and the number of fields populated or updated.
///
/// When `overwrite_existing` is `false`, only missing/empty fields (and empty artwork) are filled.
pub fn apply_shazam_to_metadata(
    base: &TrackMetadata,
    recognition: &ShazamRecognition,
    overwrite_existing: bool,
) -> (TrackMetadata, usize) {
    let mut next = base.clone();
    let mut changed = 0usize;
    let m = &recognition.best_match;

    if let Some(title) = &m.title
        && (overwrite_existing || next.title.as_deref().is_none_or(|s| s.trim().is_empty()))
        && next.title.as_deref() != Some(title.as_str())
    {
        next.title = Some(title.clone());
        changed += 1;
    }

    if let Some(artist) = &m.artist
        && (overwrite_existing || next.artists.iter().all(|s| s.trim().is_empty()))
    {
        let next_artists = vec![artist.clone()];
        if next.artists != next_artists {
            next.artists = next_artists;
            changed += 1;
        }
    }

    if let Some(artist) = &m.artist
        && (overwrite_existing || next.album_artists.iter().all(|s| s.trim().is_empty()))
    {
        let next_album_artists = vec![artist.clone()];
        if next.album_artists != next_album_artists {
            next.album_artists = next_album_artists;
            changed += 1;
        }
    }

    if let Some(album) = &m.album
        && (overwrite_existing || next.album.as_deref().is_none_or(|s| s.trim().is_empty()))
        && next.album.as_deref() != Some(album.as_str())
    {
        next.album = Some(album.clone());
        changed += 1;
    }

    if let Some(genre) = &m.genre
        && (overwrite_existing || next.genres.iter().all(|s| s.trim().is_empty()))
    {
        let next_genres = vec![genre.clone()];
        if next.genres != next_genres {
            next.genres = next_genres;
            changed += 1;
        }
    }

    if let Some(raw_date) = &m.release_date
        && let Ok(parsed_date) = ReleaseDate::parse(raw_date)
        && (overwrite_existing || next.release_date.is_none())
        && next.release_date != Some(parsed_date)
    {
        next.release_date = Some(parsed_date);
        changed += 1;
    }

    if let Some(label) = &m.label
        && (overwrite_existing
            || next
                .publisher
                .as_deref()
                .is_none_or(|s| s.trim().is_empty()))
        && next.publisher.as_deref() != Some(label.as_str())
    {
        next.publisher = Some(label.clone());
        changed += 1;
    }

    if let Some(isrc) = &m.isrc
        && (overwrite_existing || next.isrc.as_deref().is_none_or(|s| s.trim().is_empty()))
        && next.isrc.as_deref() != Some(isrc.as_str())
    {
        next.isrc = Some(isrc.clone());
        changed += 1;
    }

    if let Some(art) = &recognition.artwork
        && (overwrite_existing || next.artworks.is_empty())
    {
        next.artworks = vec![art.clone()];
        changed += 1;
    }

    (next, changed)
}

/// Parses a Shazam v2 recognize or poll JSON payload into a [`ShazamPollState`].
pub fn parse_shazam_poll_state(raw: &str) -> Result<ShazamPollState, ProviderError> {
    let root: Value = serde_json::from_str(raw).map_err(|err| ProviderError::Api {
        provider: "Shazam",
        message: format!("Unexpected response from Shazam: {err}"),
    })?;

    if let Some(status) = root.get("status").and_then(Value::as_str) {
        match status.to_ascii_lowercase().as_str() {
            "processing" | "queued" | "pending" => {
                let results_url = first_non_empty_str(&root, &["resultsUrl", "results_url"])
                    .or_else(|| {
                        first_non_empty_str(&root, &["uuid"])
                            .map(|uuid| format!("/api/v2/results/{uuid}"))
                    });
                return match results_url {
                    Some(url) => Ok(ShazamPollState::Processing { results_url: url }),
                    None => Ok(ShazamPollState::Failed(
                        "Shazam returned processing status without a results URL".to_owned(),
                    )),
                };
            }
            "no_matches" | "no_match" => return Ok(ShazamPollState::NoMatches),
            "not_found" => {
                return Ok(ShazamPollState::Failed(
                    "Recognition job not found for this Shazam account".to_owned(),
                ));
            }
            "failed" | "error" | "fail" => {
                let msg = extract_error_message_from_value(&root).unwrap_or_else(|| {
                    "Shazam could not process or recognize the audio".to_owned()
                });
                return Ok(ShazamPollState::Failed(msg));
            }
            _ => {}
        }
    }

    let matches = extract_matches_from_value(&root);
    if matches.is_empty() {
        Ok(ShazamPollState::NoMatches)
    } else {
        Ok(ShazamPollState::Success(matches))
    }
}

/// Parses a completed Shazam recognition API JSON payload into structured [`ShazamMatch`] records.
///
/// Supports both `shazam-api.com` v2 `{"status": "success", "results": [...]}` payloads
/// and standard Shazam `{"track": {...}}` payloads.
pub fn parse_shazam_response(raw: &str) -> Result<Vec<ShazamMatch>, ProviderError> {
    match parse_shazam_poll_state(raw)? {
        ShazamPollState::Success(matches) => Ok(matches),
        ShazamPollState::NoMatches => Ok(Vec::new()),
        ShazamPollState::Processing { .. } => Err(ProviderError::Api {
            provider: "Shazam",
            message: "Shazam recognition is still processing".to_owned(),
        }),
        ShazamPollState::Failed(msg) => Err(ProviderError::Api {
            provider: "Shazam",
            message: msg,
        }),
    }
}

fn extract_matches_from_value(root: &Value) -> Vec<ShazamMatch> {
    let mut matches = Vec::new();

    if let Some(arr) = root.get("results").and_then(Value::as_array) {
        for item in arr {
            let candidate = parse_match_object(item);
            if candidate.has_core_metadata() {
                matches.push(candidate);
            }
        }
    } else if let Some(track) = root.get("track").and_then(Value::as_object) {
        let candidate = parse_match_object(&Value::Object(track.clone()));
        if candidate.has_core_metadata() {
            matches.push(candidate);
        }
    } else if let Some(data) = root.get("data") {
        if let Some(arr) = data.as_array() {
            for item in arr {
                let candidate = parse_match_object(item);
                if candidate.has_core_metadata() {
                    matches.push(candidate);
                }
            }
        } else if data.is_object() {
            let candidate = parse_match_object(data);
            if candidate.has_core_metadata() {
                matches.push(candidate);
            }
        }
    } else if root.is_object() {
        let candidate = parse_match_object(root);
        if candidate.has_core_metadata() {
            matches.push(candidate);
        }
    }

    matches
}

fn parse_match_object(obj: &Value) -> ShazamMatch {
    let target = obj.get("track").filter(|v| v.is_object()).unwrap_or(obj);

    let title = first_non_empty_str(target, &["title", "song", "name"])
        .or_else(|| first_non_empty_str(obj, &["title", "song", "name"]));
    let artist = first_non_empty_str(target, &["artist", "subtitle", "artists"])
        .or_else(|| first_non_empty_str(obj, &["artist", "subtitle"]));
    let mut album = first_non_empty_str(target, &["album", "release"])
        .or_else(|| first_non_empty_str(obj, &["album", "release"]));
    let mut label = first_non_empty_str(target, &["label", "publisher"])
        .or_else(|| first_non_empty_str(obj, &["label", "publisher"]));
    let mut release_date =
        first_non_empty_str(target, &["release_date", "releaseDate", "released", "year"]).or_else(
            || first_non_empty_str(obj, &["release_date", "releaseDate", "released", "year"]),
        );
    let genre = first_non_empty_str(target, &["genre"])
        .or_else(|| {
            target
                .get("genres")
                .and_then(|g| first_non_empty_str(g, &["primary", "name"]))
        })
        .or_else(|| first_non_empty_str(obj, &["genre"]));
    let isrc =
        first_non_empty_str(target, &["isrc"]).or_else(|| first_non_empty_str(obj, &["isrc"]));

    if let Some(sections) = target.get("sections").and_then(Value::as_array) {
        for sec in sections {
            if let Some(meta_list) = sec.get("metadata").and_then(Value::as_array) {
                for entry in meta_list {
                    let key = entry
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let val = entry
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    if let Some(v) = val {
                        match key.as_str() {
                            "album" if album.is_none() => album = Some(v),
                            "label" | "publisher" if label.is_none() => label = Some(v),
                            "released" | "release date" | "year" if release_date.is_none() => {
                                release_date = Some(v);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    let cover_art_url = extract_cover_art_url(target, obj);

    let timecode_secs = obj
        .get("timecode")
        .or_else(|| target.get("timecode"))
        .and_then(Value::as_f64);

    let links = obj.get("links").or_else(|| target.get("links"));
    let spotify_url = links.and_then(|l| first_non_empty_str(l, &["spotify"]));
    let apple_music_url =
        links.and_then(|l| first_non_empty_str(l, &["appleMusic", "apple_music", "apple"]));

    ShazamMatch {
        title,
        artist,
        album,
        genre,
        release_date,
        label,
        isrc,
        cover_art_url,
        timecode_secs,
        spotify_url,
        apple_music_url,
    }
}

fn extract_cover_art_url(target: &Value, obj: &Value) -> Option<String> {
    const KEYS: &[&str] = &[
        "coverArt",
        "coverart",
        "cover_art",
        "cover",
        "artworkUrl",
        "artwork_url",
        "artwork",
        "imageUrl",
        "image_url",
        "image",
        "thumbnail",
    ];
    first_non_empty_str(target, KEYS)
        .or_else(|| {
            target.get("images").and_then(|imgs| {
                first_non_empty_str(imgs, &["coverarthq", "coverart", "coverArt", "background"])
            })
        })
        .or_else(|| first_non_empty_str(obj, KEYS))
}

fn first_non_empty_str(obj: &Value, keys: &[&str]) -> Option<String> {
    for &key in keys {
        if let Some(val) = obj.get(key) {
            if let Some(s) = val.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            } else if let Some(n) = val.as_u64() {
                return Some(n.to_string());
            }
        }
    }
    None
}

fn friendly_transport_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "Shazam request timed out - check your internet connection".to_owned()
    } else if err.is_connect() {
        "Could not connect to Shazam API - check your internet connection".to_owned()
    } else {
        format!("Shazam network error: {err}")
    }
}

/// Maps a Shazam HTTP status and optional JSON response body into a clean human-readable message
/// (never exposing bare HTTP status numbers).
pub fn friendly_http_error(status: u16, body: &str) -> String {
    if let Some(msg) = extract_error_message(body) {
        return msg;
    }
    match status {
        400 => "File rejected by Shazam (unsupported format or exceeds plan size/duration limit)"
            .to_owned(),
        401 => "Missing or invalid Shazam API key - check Settings -> Artwork & Online".to_owned(),
        403 => "Shazam account is out of balance or suspended".to_owned(),
        404 => "Shazam recognition job not found for this account".to_owned(),
        422 => "Invalid request metadata sent to Shazam".to_owned(),
        429 => "Shazam rate limit exceeded or queue is full - please try again shortly".to_owned(),
        500..=599 => "Shazam service is temporarily unavailable - please try again".to_owned(),
        _ => "Shazam request could not be completed".to_owned(),
    }
}

fn extract_error_message(body: &str) -> Option<String> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| extract_error_message_from_value(&v))
}

fn extract_error_message_from_value(val: &Value) -> Option<String> {
    if let Some(msg) = first_non_empty_str(val, &["message", "error", "detail"]) {
        return Some(msg);
    }
    if let Some(code) = first_non_empty_str(val, &["code"]) {
        let readable = code.replace(['_', '-'], " ");
        return Some(format!("Shazam failed to recognize audio ({readable})"));
    }
    None
}

fn make_multipart_boundary() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("----MusicTagShazamBoundary{nanos:x}")
}

/// Builds a compliant RFC 7578 `multipart/form-data` payload for uploading an audio file.
pub fn build_multipart_file_body(
    boundary: &str,
    field_name: &str,
    filename: &str,
    content_type: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let safe_filename: String = filename
        .chars()
        .map(|c| match c {
            '"' | '\r' | '\n' | '\\' => '_',
            other => other,
        })
        .collect();

    let header = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"{field_name}\"; filename=\"{safe_filename}\"\r\n\
         Content-Type: {content_type}\r\n\r\n"
    );
    let footer = format!("\r\n--{boundary}--\r\n");

    let mut body = Vec::with_capacity(header.len() + bytes.len() + footer.len());
    body.extend_from_slice(header.as_bytes());
    body.extend_from_slice(bytes);
    body.extend_from_slice(footer.as_bytes());
    body
}

fn audio_mime_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" | "mp4" | "aac" => "audio/mp4",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "wv" => "audio/wavpack",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_v2_async_processing_and_resolves_results_url() {
        let json = r#"{
            "apiVersion": 2,
            "status": "processing",
            "uuid": "9c1e4d7a-1234",
            "resultsUrl": "/api/v2/results/9c1e4d7a-1234"
        }"#;
        let state = parse_shazam_poll_state(json).expect("poll state");
        assert_eq!(
            state,
            ShazamPollState::Processing {
                results_url: "/api/v2/results/9c1e4d7a-1234".to_owned()
            }
        );
        assert_eq!(
            resolve_results_url(DEFAULT_SHAZAM_ENDPOINT, "/api/v2/results/9c1e4d7a-1234"),
            "https://shazam-api.com/api/v2/results/9c1e4d7a-1234"
        );
    }

    #[test]
    fn parses_v2_no_matches_failed_code_and_friendly_http_errors() {
        let no_matches = r#"{"status": "no_matches"}"#;
        assert_eq!(
            parse_shazam_poll_state(no_matches).expect("no matches"),
            ShazamPollState::NoMatches
        );

        let failed = r#"{"status": "failed", "code": "audio_too_short"}"#;
        assert_eq!(
            parse_shazam_poll_state(failed).expect("failed"),
            ShazamPollState::Failed(
                "Shazam failed to recognize audio (audio too short)".to_owned()
            )
        );

        let err_401 = friendly_http_error(401, "");
        assert!(!err_401.contains("401"));
        assert!(err_401.contains("invalid Shazam API key"));

        let err_403 = friendly_http_error(403, "");
        assert!(!err_403.contains("403"));
        assert!(err_403.contains("out of balance"));

        let err_json = friendly_http_error(400, r#"{"error": "File exceeds plan limit"}"#);
        assert_eq!(err_json, "File exceeds plan limit");
    }

    #[test]
    fn parses_shazam_api_v2_results_payload() {
        let json = r#"{
            "status": "success",
            "results": [
                {
                    "title": "CHANEL",
                    "artist": "Tyla",
                    "album": "TYLA",
                    "genre": "Pop",
                    "release_date": "2025",
                    "label": "Epic Records",
                    "isrc": "USSM12503648",
                    "timecode": 48.85,
                    "coverart": "https://is1-ssl.mzstatic.com/image/thumb/cover.jpg",
                    "links": {
                        "spotify": "https://open.spotify.com/track/123",
                        "appleMusic": "https://music.apple.com/us/album/123"
                    }
                }
            ]
        }"#;

        let matches = parse_shazam_response(json).expect("parse v2 payload");
        assert_eq!(matches.len(), 1);
        let m = &matches[0];
        assert_eq!(m.title.as_deref(), Some("CHANEL"));
        assert_eq!(m.artist.as_deref(), Some("Tyla"));
        assert_eq!(m.album.as_deref(), Some("TYLA"));
        assert_eq!(m.genre.as_deref(), Some("Pop"));
        assert_eq!(m.release_date.as_deref(), Some("2025"));
        assert_eq!(m.label.as_deref(), Some("Epic Records"));
        assert_eq!(m.isrc.as_deref(), Some("USSM12503648"));
        assert_eq!(m.timecode_secs, Some(48.85));
        assert_eq!(
            m.cover_art_url.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/cover.jpg")
        );
        assert_eq!(
            m.spotify_url.as_deref(),
            Some("https://open.spotify.com/track/123")
        );
        assert_eq!(
            m.apple_music_url.as_deref(),
            Some("https://music.apple.com/us/album/123")
        );
    }

    #[test]
    fn parses_nested_shazam_track_and_sections_metadata() {
        let json = r#"{
            "track": {
                "title": "Northern Lights",
                "subtitle": "The Signals",
                "isrc": "USRC17607839",
                "genres": { "primary": "Electronic" },
                "images": { "coverarthq": "https://cdn.example.com/hq.jpg" },
                "sections": [
                    {
                        "type": "SONG",
                        "metadata": [
                            { "title": "Album", "text": "Midnight LP" },
                            { "title": "Label", "text": "Signal Wave" },
                            { "title": "Released", "text": "2024" }
                        ]
                    }
                ]
            }
        }"#;

        let matches = parse_shazam_response(json).expect("parse nested track");
        assert_eq!(matches.len(), 1);
        let m = &matches[0];
        assert_eq!(m.title.as_deref(), Some("Northern Lights"));
        assert_eq!(m.artist.as_deref(), Some("The Signals"));
        assert_eq!(m.album.as_deref(), Some("Midnight LP"));
        assert_eq!(m.label.as_deref(), Some("Signal Wave"));
        assert_eq!(m.release_date.as_deref(), Some("2024"));
        assert_eq!(m.genre.as_deref(), Some("Electronic"));
        assert_eq!(
            m.cover_art_url.as_deref(),
            Some("https://cdn.example.com/hq.jpg")
        );
    }

    #[test]
    fn handles_api_error_and_empty_results() {
        let err_json = r#"{"status": "error", "message": "Invalid API key"}"#;
        let err = parse_shazam_response(err_json).expect_err("must error");
        assert_eq!(err.to_string(), "Invalid API key");

        let empty_json = r#"{"status": "success", "results": []}"#;
        let empty = parse_shazam_response(empty_json).expect("empty ok");
        assert_eq!(empty, Vec::<ShazamMatch>::new());
    }

    #[test]
    fn builds_valid_multipart_payload_and_validates_key() {
        let body = build_multipart_file_body(
            "BOUND123",
            "file",
            "track \"01\".mp3",
            "audio/mpeg",
            b"ID3DATA",
        );
        let as_str = String::from_utf8(body).expect("utf8");
        assert!(as_str.starts_with("--BOUND123\r\n"));
        assert!(as_str.contains("filename=\"track _01_.mp3\""));
        assert!(as_str.contains("Content-Type: audio/mpeg\r\n\r\nID3DATA\r\n--BOUND123--\r\n"));

        assert!(ShazamClient::new("   ", None, "test").is_err());
        let client = ShazamClient::new("secret-key", None, "test").expect("client");
        assert_eq!(client.endpoint(), DEFAULT_SHAZAM_ENDPOINT);
    }

    #[test]
    fn apply_shazam_respects_overwrite_flag() {
        let base = TrackMetadata {
            title: Some("Existing Title".to_owned()),
            artists: vec!["          ".to_owned()],
            ..TrackMetadata::default()
        };
        let rec = ShazamRecognition {
            best_match: ShazamMatch {
                title: Some("Shazam Title".to_owned()),
                artist: Some("Shazam Artist".to_owned()),
                album: Some("Shazam Album".to_owned()),
                genre: Some("Pop".to_owned()),
                release_date: Some("2025".to_owned()),
                label: Some("Label".to_owned()),
                isrc: Some("USSM12503648".to_owned()),
                ..ShazamMatch::default()
            },
            all_matches: Vec::new(),
            artwork: None,
        };

        let (merged_fill, filled_count) = apply_shazam_to_metadata(&base, &rec, false);
        assert_eq!(merged_fill.title.as_deref(), Some("Existing Title"));
        assert_eq!(merged_fill.artists, vec!["Shazam Artist"]);
        assert_eq!(merged_fill.album_artists, vec!["Shazam Artist"]);
        assert_eq!(merged_fill.album.as_deref(), Some("Shazam Album"));
        assert_eq!(merged_fill.isrc.as_deref(), Some("USSM12503648"));
        assert_eq!(filled_count, 7);

        let (merged_overwrite, overwrite_count) = apply_shazam_to_metadata(&base, &rec, true);
        assert_eq!(merged_overwrite.title.as_deref(), Some("Shazam Title"));
        assert_eq!(overwrite_count, 8);
    }
}
