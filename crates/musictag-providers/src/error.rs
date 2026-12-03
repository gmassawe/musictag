//! Typed errors for optional online metadata providers.

use thiserror::Error;

/// Error returned by optional online metadata lookup providers.
#[derive(Debug, Error)]
pub enum ProviderError {
    /// HTTP client construction or network request error.
    #[error("HTTP request to {provider} failed: {message}")]
    Http {
        /// Provider name (e.g., `"MusicBrainz"`).
        provider: &'static str,
        /// Underlying failure details.
        message: String,
    },

    /// Provider returned a non-success HTTP status code.
    #[error("{provider} returned HTTP status {status}")]
    HttpStatus {
        /// Provider name.
        provider: &'static str,
        /// HTTP status code.
        status: u16,
    },

    /// Failed to parse JSON payload from provider.
    #[error("failed to parse {provider} response: {message}")]
    Parse {
        /// Provider name.
        provider: &'static str,
        /// Parse error details.
        message: String,
    },

    /// Required input parameter (e.g., AcoustID API key or query) was missing.
    #[error("invalid query for {provider}: {message}")]
    InvalidQuery {
        /// Provider name.
        provider: &'static str,
        /// Explanation of the missing/invalid parameter.
        message: String,
    },

    /// Human-readable API or account error reported by a provider.
    #[error("{message}")]
    Api {
        /// Provider name.
        provider: &'static str,
        /// Clean user-facing error message (without raw HTTP status codes).
        message: String,
    },
}
