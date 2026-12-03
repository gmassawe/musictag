//! Optional AcoustID v2 audio-fingerprint lookup client and response parser.

use std::time::Duration;

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::error::ProviderError;

const ACOUSTID_LOOKUP_URL: &str = "https://api.acoustid.org/v2/lookup";

/// Match candidate returned by AcoustID v2 lookup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcoustIdMatch {
    /// AcoustID UUID.
    pub acoustid: String,
    /// Confidence score (`0.0..=1.0`).
    pub score: f64,
    /// Associated MusicBrainz Recording IDs.
    pub recording_ids: Vec<String>,
}

/// Optional AcoustID v2 client (requires a user-supplied AcoustID application API key).
pub struct AcoustIdClient {
    http: Client,
    api_key: String,
    endpoint: String,
}

impl AcoustIdClient {
    /// Creates an AcoustID client configured with an application API key.
    pub fn new(api_key: String, contact_url: &str) -> Result<Self, ProviderError> {
        if api_key.trim().is_empty() {
            return Err(ProviderError::InvalidQuery {
                provider: "AcoustID",
                message: "AcoustID API key is required".to_owned(),
            });
        }
        let user_agent = format!("MusicTag/{} ({contact_url})", env!("CARGO_PKG_VERSION"));
        let http = Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|err| ProviderError::Http {
                provider: "AcoustID",
                message: err.to_string(),
            })?;
        Ok(Self {
            http,
            api_key,
            endpoint: ACOUSTID_LOOKUP_URL.to_owned(),
        })
    }

    /// Queries AcoustID using a Chromaprint fingerprint and track duration in seconds.
    pub fn lookup_fingerprint(
        &self,
        duration_secs: u32,
        fingerprint: &str,
    ) -> Result<Vec<AcoustIdMatch>, ProviderError> {
        if fingerprint.trim().is_empty() {
            return Err(ProviderError::InvalidQuery {
                provider: "AcoustID",
                message: "Chromaprint fingerprint cannot be empty".to_owned(),
            });
        }

        let resp = self
            .http
            .get(&self.endpoint)
            .query(&[
                ("client", self.api_key.as_str()),
                ("meta", "recordingids"),
                ("duration", &duration_secs.to_string()),
                ("fingerprint", fingerprint),
            ])
            .send()
            .map_err(|err| ProviderError::Http {
                provider: "AcoustID",
                message: err.to_string(),
            })?;

        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::HttpStatus {
                provider: "AcoustID",
                status: status.as_u16(),
            });
        }

        let body = resp.text().map_err(|err| ProviderError::Http {
            provider: "AcoustID",
            message: err.to_string(),
        })?;
        parse_acoustid_response(&body)
    }
}

/// Parses an AcoustID v2 JSON lookup payload.
pub fn parse_acoustid_response(raw: &str) -> Result<Vec<AcoustIdMatch>, ProviderError> {
    #[derive(Deserialize)]
    struct Response {
        status: String,
        #[serde(default)]
        results: Vec<RawResult>,
    }

    #[derive(Deserialize)]
    struct RawResult {
        id: String,
        score: f64,
        #[serde(default)]
        recordings: Vec<RawRecording>,
    }

    #[derive(Deserialize)]
    struct RawRecording {
        id: String,
    }

    let parsed: Response = serde_json::from_str(raw).map_err(|err| ProviderError::Parse {
        provider: "AcoustID",
        message: err.to_string(),
    })?;

    if parsed.status != "ok" {
        return Err(ProviderError::Parse {
            provider: "AcoustID",
            message: format!("API returned non-ok status '{}'", parsed.status),
        });
    }

    Ok(parsed
        .results
        .into_iter()
        .map(|r| AcoustIdMatch {
            acoustid: r.id,
            score: r.score,
            recording_ids: r.recordings.into_iter().map(|rec| rec.id).collect(),
        })
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_acoustid_json_response() {
        let json = r#"{
            "status": "ok",
            "results": [
                {
                    "id": "acoust-1234",
                    "score": 0.96,
                    "recordings": [{"id": "mb-rec-1"}, {"id": "mb-rec-2"}]
                }
            ]
        }"#;
        let matches = parse_acoustid_response(json).expect("parse");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].acoustid, "acoust-1234");
        assert_eq!(matches[0].recording_ids, vec!["mb-rec-1", "mb-rec-2"]);
    }
}
