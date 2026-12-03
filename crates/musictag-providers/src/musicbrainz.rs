//! Optional MusicBrainz WS/2 metadata search client and response parser.
//!
//! Complies with MusicBrainz API rules by sending a descriptive `User-Agent` header
//! (`MusicTag/<version>`) and rate-limiting outgoing HTTP requests to <= 1 request/second.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::error::ProviderError;

const MUSICBRAINZ_BASE_URL: &str = "https://musicbrainz.org/ws/2";
const MIN_REQUEST_INTERVAL: Duration = Duration::from_millis(1_100);

/// Search query parameters for MusicBrainz release lookups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseSearchQuery {
    /// Artist name filter.
    pub artist: Option<String>,
    /// Release / album title filter.
    pub release: Option<String>,
    /// Maximum results to request (`1..=25`).
    pub limit: u8,
}

/// Candidate release returned by MusicBrainz.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCandidate {
    /// MusicBrainz Release UUID.
    pub mbid: String,
    /// Release title.
    pub title: String,
    /// Primary credited artist string.
    pub artist: String,
    /// Optional release date string (`YYYY` or `YYYY-MM-DD`).
    pub date: Option<String>,
    /// Optional ISO country code.
    pub country: Option<String>,
    /// Reported track count.
    pub track_count: Option<u32>,
    /// Search relevance score (`0..=100`).
    pub score: Option<u8>,
}

/// Rate-limited MusicBrainz WS/2 HTTP client.
pub struct MusicBrainzClient {
    http: Client,
    base_url: String,
    last_request: Mutex<Option<Instant>>,
}

impl MusicBrainzClient {
    /// Creates a client using MusicTag's compliant `User-Agent` header.
    pub fn new(contact_url: &str) -> Result<Self, ProviderError> {
        let user_agent = format!("MusicTag/{} ({contact_url})", env!("CARGO_PKG_VERSION"));
        let http = Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|err| ProviderError::Http {
                provider: "MusicBrainz",
                message: err.to_string(),
            })?;
        Ok(Self {
            http,
            base_url: MUSICBRAINZ_BASE_URL.to_owned(),
            last_request: Mutex::new(None),
        })
    }

    /// Queries MusicBrainz WS/2 `/release` search endpoint with Lucene syntax.
    pub fn search_releases(
        &self,
        query: &ReleaseSearchQuery,
    ) -> Result<Vec<ReleaseCandidate>, ProviderError> {
        let lucene = build_lucene_query(query)?;
        let limit = query.limit.clamp(1, 25);
        self.enforce_rate_limit();

        let url = format!("{}/release", self.base_url);
        let resp = self
            .http
            .get(&url)
            .query(&[
                ("query", lucene.as_str()),
                ("fmt", "json"),
                ("limit", &limit.to_string()),
            ])
            .send()
            .map_err(|err| ProviderError::Http {
                provider: "MusicBrainz",
                message: err.to_string(),
            })?;

        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::HttpStatus {
                provider: "MusicBrainz",
                status: status.as_u16(),
            });
        }

        let body = resp.text().map_err(|err| ProviderError::Http {
            provider: "MusicBrainz",
            message: err.to_string(),
        })?;
        parse_release_search_json(&body)
    }

    fn enforce_rate_limit(&self) {
        if let Ok(mut guard) = self.last_request.lock() {
            if let Some(prev) = *guard {
                let elapsed = prev.elapsed();
                if let Some(remaining) = MIN_REQUEST_INTERVAL.checked_sub(elapsed) {
                    if !remaining.is_zero() {
                        std::thread::sleep(remaining);
                    }
                }
            }
            *guard = Some(Instant::now());
        }
    }
}

/// Builds a MusicBrainz Lucene search expression from structured query fields.
pub fn build_lucene_query(query: &ReleaseSearchQuery) -> Result<String, ProviderError> {
    let mut clauses = Vec::new();
    if let Some(artist) = query
        .artist
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        clauses.push(format!("artist:\"{}\"", escape_lucene(artist)));
    }
    if let Some(release) = query
        .release
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        clauses.push(format!("release:\"{}\"", escape_lucene(release)));
    }
    if clauses.is_empty() {
        return Err(ProviderError::InvalidQuery {
            provider: "MusicBrainz",
            message: "at least one of artist or release must be provided".to_owned(),
        });
    }
    Ok(clauses.join(" AND "))
}

/// Parses a MusicBrainz WS/2 `/release?fmt=json` response payload.
pub fn parse_release_search_json(raw: &str) -> Result<Vec<ReleaseCandidate>, ProviderError> {
    #[derive(Deserialize)]
    struct Response {
        #[serde(default)]
        releases: Vec<RawRelease>,
    }

    #[derive(Deserialize)]
    struct RawRelease {
        id: String,
        title: String,
        date: Option<String>,
        country: Option<String>,
        score: Option<u8>,
        #[serde(rename = "track-count")]
        track_count: Option<u32>,
        #[serde(rename = "artist-credit", default)]
        artist_credit: Vec<ArtistCredit>,
    }

    #[derive(Deserialize)]
    struct ArtistCredit {
        name: String,
        #[serde(default)]
        joinphrase: String,
    }

    let parsed: Response = serde_json::from_str(raw).map_err(|err| ProviderError::Parse {
        provider: "MusicBrainz",
        message: err.to_string(),
    })?;

    Ok(parsed
        .releases
        .into_iter()
        .map(|rel| {
            let mut artist = String::new();
            for credit in rel.artist_credit {
                artist.push_str(&credit.name);
                artist.push_str(&credit.joinphrase);
            }
            ReleaseCandidate {
                mbid: rel.id,
                title: rel.title,
                artist,
                date: rel.date,
                country: rel.country,
                track_count: rel.track_count,
                score: rel.score,
            }
        })
        .collect())
}

fn escape_lucene(input: &str) -> String {
    input.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn builds_lucene_query_and_parses_musicbrainz_json() {
        let q = build_lucene_query(&ReleaseSearchQuery {
            artist: Some("The Signals".to_owned()),
            release: Some("Northern Lights".to_owned()),
            limit: 5,
        })
        .expect("query");
        assert_eq!(q, "artist:\"The Signals\" AND release:\"Northern Lights\"");

        let sample_json = r#"{
            "releases": [
                {
                    "id": "33333333-4444-5555-6666-777777777777",
                    "title": "Northern Lights",
                    "date": "2026-11-28",
                    "country": "US",
                    "score": 98,
                    "track-count": 8,
                    "artist-credit": [
                        {"name": "The Signals", "joinphrase": " feat. "},
                        {"name": "Élodie", "joinphrase": ""}
                    ]
                }
            ]
        }"#;

        let releases = parse_release_search_json(sample_json).expect("parse json");
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].title, "Northern Lights");
        assert_eq!(releases[0].artist, "The Signals feat. Élodie");
        assert_eq!(releases[0].track_count, Some(8));
        assert_eq!(releases[0].score, Some(98));
    }
}
