//! Metadata and filename validation rules.

use serde::{Deserialize, Serialize};

use crate::model::{FormatCapabilities, ImageFormat, TrackMetadata};

/// Severity of a validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValidationSeverity {
    /// Non-blocking recommendation or format-compatibility caveat.
    Warning,
    /// Invalid data that should be corrected before writing.
    Error,
}

/// Structured validation finding tied to a specific metadata or filename field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// Logical field identifier (e.g., `"track"`, `"isrc"`, `"filename"`).
    pub field: String,
    /// Issue severity.
    pub severity: ValidationSeverity,
    /// Human-readable description of the problem.
    pub message: String,
}

impl ValidationIssue {
    fn warning(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            severity: ValidationSeverity::Warning,
            message: message.into(),
        }
    }

    fn error(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            severity: ValidationSeverity::Error,
            message: message.into(),
        }
    }
}

/// Validates a [`TrackMetadata`] record, optionally considering target [`FormatCapabilities`].
pub fn validate_metadata(
    metadata: &TrackMetadata,
    capabilities: Option<&FormatCapabilities>,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    if let (Some(num), Some(total)) = (metadata.track.number, metadata.track.total) {
        if num == 0 {
            issues.push(ValidationIssue::warning(
                "track",
                "Track number is 0; standard track numbering starts at 1",
            ));
        }
        if total > 0 && num > total {
            issues.push(ValidationIssue::warning(
                "track",
                format!("Track number ({num}) exceeds total tracks ({total})"),
            ));
        }
    }

    if let (Some(num), Some(total)) = (metadata.disc.number, metadata.disc.total)
        && total > 0
        && num > total
    {
        issues.push(ValidationIssue::warning(
            "disc",
            format!("Disc number ({num}) exceeds total discs ({total})"),
        ));
    }

    if let Some(date) = metadata.release_date
        && !(1000..=2999).contains(&date.year)
    {
        issues.push(ValidationIssue::warning(
            "release_date",
            format!("Unusual release year: {}", date.year),
        ));
    }

    if let Some(bpm) = metadata.bpm
        && (bpm == 0 || bpm > 999)
    {
        issues.push(ValidationIssue::warning(
            "bpm",
            format!("BPM value ({bpm}) is outside the typical 1-999 range"),
        ));
    }

    if let Some(isrc) = &metadata.isrc {
        let normalized: String = isrc.chars().filter(|c| *c != '-').collect();
        if !is_valid_isrc(&normalized) {
            issues.push(ValidationIssue::warning(
                "isrc",
                format!("ISRC '{isrc}' does not match ISO 3901 (12 chars: CCXXXYYNNNNN)"),
            ));
        }
    }

    for (idx, artwork) in metadata.artworks.iter().enumerate() {
        if artwork.data.is_empty() {
            issues.push(ValidationIssue::error(
                format!("artworks[{idx}]"),
                "Embedded artwork contains 0 bytes",
            ));
        } else if artwork.detected_format() == ImageFormat::Unknown {
            issues.push(ValidationIssue::warning(
                format!("artworks[{idx}]"),
                "Embedded artwork does not match known JPEG/PNG/GIF/WebP/BMP magic bytes",
            ));
        }
    }

    if let Some(caps) = capabilities {
        if !caps.can_write {
            issues.push(ValidationIssue::error(
                "format",
                format!("Writing metadata to {} is not supported", caps.format),
            ));
        }
        if !metadata.artworks.is_empty() && !caps.supports_artwork {
            issues.push(ValidationIssue::warning(
                "artworks",
                format!("{} does not support embedded artwork", caps.format),
            ));
        } else if metadata.artworks.len() > 1 && !caps.supports_multiple_artworks {
            issues.push(ValidationIssue::warning(
                "artworks",
                format!(
                    "{} only supports a single artwork image; extra entries may be ignored",
                    caps.format
                ),
            ));
        }
        if !metadata.custom_fields.is_empty() && !caps.supports_custom_fields {
            issues.push(ValidationIssue::warning(
                "custom_fields",
                format!("{} does not support arbitrary custom fields", caps.format),
            ));
        }
    }

    issues
}

/// Checks whether a filename stem/component (without directory separators) is cross-platform safe.
pub fn validate_filename(filename: &str) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    if filename.is_empty() {
        issues.push(ValidationIssue::error(
            "filename",
            "Filename cannot be empty",
        ));
        return issues;
    }

    if filename == "." || filename == ".." {
        issues.push(ValidationIssue::error(
            "filename",
            "Filename cannot be '.' or '..'",
        ));
    }

    if filename.contains('\0') {
        issues.push(ValidationIssue::error(
            "filename",
            "Filename cannot contain NUL bytes",
        ));
    }

    if filename.contains('/') || filename.contains('\\') {
        issues.push(ValidationIssue::error(
            "filename",
            "Filename cannot contain path separators ('/' or '\\')",
        ));
    }

    let illegal_win_chars = ['<', '>', ':', '"', '|', '?', '*'];
    if filename
        .chars()
        .any(|c| illegal_win_chars.contains(&c) || c.is_control())
    {
        issues.push(ValidationIssue::warning(
            "filename",
            "Filename contains characters that are invalid on Windows/FAT filesystems",
        ));
    }

    if filename.ends_with(' ') || filename.ends_with('.') {
        issues.push(ValidationIssue::warning(
            "filename",
            "Filename ends with a space or period, which is problematic on Windows",
        ));
    }

    let stem = filename
        .split('.')
        .next()
        .unwrap_or(filename)
        .to_ascii_uppercase();
    if is_windows_reserved_name(&stem) {
        issues.push(ValidationIssue::warning(
            "filename",
            format!("'{stem}' is a reserved device name on Windows"),
        ));
    }

    issues
}

fn is_valid_isrc(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 12 {
        return false;
    }
    bytes[0..2].iter().all(u8::is_ascii_alphabetic)
        && bytes[2..5].iter().all(u8::is_ascii_alphanumeric)
        && bytes[5..12].iter().all(u8::is_ascii_digit)
}

fn is_windows_reserved_name(upper_stem: &str) -> bool {
    matches!(
        upper_stem,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Artwork, ArtworkType, AudioFormat, DiscNumber, TrackNumber};

    #[test]
    fn validates_track_isrc_and_artwork() {
        let meta = TrackMetadata {
            track: TrackNumber {
                number: Some(15),
                total: Some(10),
            },
            disc: DiscNumber {
                number: Some(2),
                total: Some(1),
            },
            isrc: Some("US-RC1-76-07839".to_owned()),
            artworks: vec![Artwork {
                artwork_type: ArtworkType::FrontCover,
                mime_type: "image/jpeg".to_owned(),
                description: String::new(),
                data: Vec::new(),
                width: None,
                height: None,
            }],
            ..TrackMetadata::default()
        };

        let issues = validate_metadata(&meta, None);
        assert!(issues.iter().any(|i| i.field == "track"));
        assert!(issues.iter().any(|i| i.field == "disc"));
        assert!(!issues.iter().any(|i| i.field == "isrc"));
        assert!(
            issues
                .iter()
                .any(|i| i.field == "artworks[0]" && i.severity == ValidationSeverity::Error)
        );
    }

    #[test]
    fn validates_capabilities_and_filenames() {
        let caps = FormatCapabilities {
            format: AudioFormat::Wav,
            can_read: true,
            can_write: true,
            supported_tags: Vec::new(),
            supports_artwork: false,
            supports_multiple_artworks: false,
            supports_custom_fields: false,
        };
        let meta = TrackMetadata {
            artworks: vec![Artwork {
                artwork_type: ArtworkType::FrontCover,
                mime_type: "image/png".to_owned(),
                description: String::new(),
                data: b"\x89PNG\r\n\x1a\n1234".to_vec(),
                width: None,
                height: None,
            }],
            ..TrackMetadata::default()
        };
        let issues = validate_metadata(&meta, Some(&caps));
        assert!(issues.iter().any(|i| i.field == "artworks"));

        assert!(
            validate_filename("CON.mp3")
                .iter()
                .any(|i| i.severity == ValidationSeverity::Warning)
        );
        assert!(
            validate_filename("bad/name.mp3")
                .iter()
                .any(|i| i.severity == ValidationSeverity::Error)
        );
        assert_eq!(validate_filename("01 - Northern Lights.flac"), Vec::new());
    }
}
