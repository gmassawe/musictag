//! Optional online metadata provider adapters for **MusicTag**.
//!
//! Includes rate-limit-compliant clients and offline-testable parsers for:
//! - **Free Lookup Waterfall** ([`free_lookup`]): MusicBrainz + Cover Art Archive -> Deezer -> iTunes (zero API keys).
//! - **Shazam** audio recognition via `shazam-api.com` ([`shazam`], optional API key fallback).
//! - **MusicBrainz** WS/2 release search ([`musicbrainz`]).
//! - **Cover Art Archive** front-cover artwork lookup ([`coverart`]).
//! - **AcoustID** v2 audio fingerprint lookup ([`acoustid`]).
//!
//! Online providers are strictly optional; MusicTag's core application works 100% offline.

pub mod acoustid;
pub mod coverart;
pub mod error;
pub mod free_lookup;
pub mod musicbrainz;
pub mod shazam;

pub use acoustid::{AcoustIdClient, AcoustIdMatch, parse_acoustid_response};
pub use coverart::CoverArtArchiveClient;
pub use error::ProviderError;
pub use free_lookup::{
    FreeLookupClient, FreeLookupResult, LookupSource, TrackLookupMatch, TrackLookupQuery,
    apply_lookup_to_metadata, build_deezer_query, build_recording_lucene_query,
    parse_deezer_search_json, parse_itunes_search_json, parse_musicbrainz_recordings,
};
pub use musicbrainz::{
    MusicBrainzClient, ReleaseCandidate, ReleaseSearchQuery, build_lucene_query,
    parse_release_search_json,
};
pub use shazam::{
    DEFAULT_SHAZAM_ENDPOINT, MAX_SHAZAM_UPLOAD_BYTES, ShazamClient, ShazamMatch, ShazamPollState,
    ShazamRecognition, apply_shazam_to_metadata, build_multipart_file_body, friendly_http_error,
    is_fatal_account_error, parse_shazam_poll_state, parse_shazam_response, resolve_results_url,
};
