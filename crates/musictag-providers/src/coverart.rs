//! Optional Cover Art Archive client for fetching release artwork by MusicBrainz Release ID.

use std::time::Duration;

use musictag_core::{Artwork, ArtworkType, ImageFormat};
use reqwest::blocking::Client;

use crate::error::ProviderError;

const COVER_ART_BASE_URL: &str = "https://coverartarchive.org";

/// HTTP client for the Internet Archive / MusicBrainz Cover Art Archive.
pub struct CoverArtArchiveClient {
    http: Client,
    base_url: String,
}

impl CoverArtArchiveClient {
    /// Creates a new Cover Art Archive client.
    pub fn new(contact_url: &str) -> Result<Self, ProviderError> {
        let user_agent = format!("MusicTag/{} ({contact_url})", env!("CARGO_PKG_VERSION"));
        let http = Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|err| ProviderError::Http {
                provider: "CoverArtArchive",
                message: err.to_string(),
            })?;
        Ok(Self {
            http,
            base_url: COVER_ART_BASE_URL.to_owned(),
        })
    }

    /// Builds the canonical front-cover URL for a MusicBrainz release MBID.
    pub fn front_cover_url(&self, release_mbid: &str) -> Result<String, ProviderError> {
        let trimmed = release_mbid.trim();
        if trimmed.is_empty() {
            return Err(ProviderError::InvalidQuery {
                provider: "CoverArtArchive",
                message: "release MBID cannot be empty".to_owned(),
            });
        }
        Ok(format!("{}/release/{trimmed}/front", self.base_url))
    }

    /// Downloads the front cover image for `release_mbid` and wraps it as an [`Artwork`].
    pub fn fetch_front_cover(&self, release_mbid: &str) -> Result<Artwork, ProviderError> {
        let url = self.front_cover_url(release_mbid)?;
        let resp = self
            .http
            .get(&url)
            .send()
            .map_err(|err| ProviderError::Http {
                provider: "CoverArtArchive",
                message: err.to_string(),
            })?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ProviderError::HttpStatus {
                provider: "CoverArtArchive",
                status: status.as_u16(),
            });
        }
        let bytes = resp
            .bytes()
            .map_err(|err| ProviderError::Http {
                provider: "CoverArtArchive",
                message: err.to_string(),
            })?
            .to_vec();
        let format = ImageFormat::from_magic_bytes(&bytes);
        Ok(Artwork {
            artwork_type: ArtworkType::FrontCover,
            mime_type: format.mime_type().to_owned(),
            description: "Cover Art Archive".to_owned(),
            data: bytes,
            width: None,
            height: None,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn constructs_canonical_front_cover_url() {
        let client = CoverArtArchiveClient::new("https://musictag.dev").expect("client");
        let url = client
            .front_cover_url("33333333-4444-5555-6666-777777777777")
            .expect("url");
        assert_eq!(
            url,
            "https://coverartarchive.org/release/33333333-4444-5555-6666-777777777777/front"
        );
        assert!(client.front_cover_url("  ").is_err());
    }
}
