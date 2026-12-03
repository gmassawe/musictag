//! Verified format capability definitions for the `lofty`-backed metadata engine.

use musictag_core::{AudioFormat, FormatCapabilities, TagFormat};

/// Returns the read, write, tag-standard, artwork, and custom-field capabilities
/// supported by MusicTag's `lofty` metadata engine for `format`.
pub fn format_capabilities(format: AudioFormat) -> FormatCapabilities {
    match format {
        AudioFormat::Mp3 | AudioFormat::Mp2 => FormatCapabilities {
            format,
            can_read: true,
            can_write: true,
            supported_tags: vec![
                TagFormat::Id3v24,
                TagFormat::Id3v23,
                TagFormat::Id3v22,
                TagFormat::Id3v1,
                TagFormat::ApeV2,
            ],
            supports_artwork: true,
            supports_multiple_artworks: true,
            supports_custom_fields: true,
        },
        AudioFormat::Flac | AudioFormat::OggVorbis | AudioFormat::Opus | AudioFormat::Speex => {
            FormatCapabilities {
                format,
                can_read: true,
                can_write: true,
                supported_tags: vec![TagFormat::VorbisComments],
                supports_artwork: true,
                supports_multiple_artworks: true,
                supports_custom_fields: true,
            }
        }
        AudioFormat::Mp4 => FormatCapabilities {
            format,
            can_read: true,
            can_write: true,
            supported_tags: vec![TagFormat::Mp4Ilst],
            supports_artwork: true,
            supports_multiple_artworks: true,
            supports_custom_fields: true,
        },
        AudioFormat::Aac => FormatCapabilities {
            format,
            can_read: true,
            can_write: true,
            supported_tags: vec![TagFormat::Id3v24, TagFormat::Id3v23, TagFormat::Id3v1],
            supports_artwork: true,
            supports_multiple_artworks: true,
            supports_custom_fields: true,
        },
        AudioFormat::Wav => FormatCapabilities {
            format,
            can_read: true,
            can_write: true,
            supported_tags: vec![TagFormat::Id3v24, TagFormat::Id3v23, TagFormat::RiffInfo],
            supports_artwork: true,
            supports_multiple_artworks: true,
            supports_custom_fields: true,
        },
        AudioFormat::Aiff => FormatCapabilities {
            format,
            can_read: true,
            can_write: true,
            supported_tags: vec![TagFormat::Id3v24, TagFormat::Id3v23, TagFormat::AiffText],
            supports_artwork: true,
            supports_multiple_artworks: true,
            supports_custom_fields: true,
        },
        AudioFormat::WavPack | AudioFormat::Musepack | AudioFormat::MonkeysAudio => {
            FormatCapabilities {
                format,
                can_read: true,
                can_write: true,
                supported_tags: vec![TagFormat::ApeV2, TagFormat::Id3v1],
                supports_artwork: true,
                supports_multiple_artworks: true,
                supports_custom_fields: true,
            }
        }
        // Not built into lofty 0.25.x; left honestly disabled until dedicated adapters exist.
        AudioFormat::Wma | AudioFormat::Dsf | AudioFormat::Unknown => FormatCapabilities {
            format,
            can_read: false,
            can_write: false,
            supported_tags: Vec::new(),
            supports_artwork: false,
            supports_multiple_artworks: false,
            supports_custom_fields: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_and_unsupported_capabilities_are_accurate() {
        let flac = format_capabilities(AudioFormat::Flac);
        assert!(flac.can_read);
        assert!(flac.can_write);
        assert!(flac.supports_multiple_artworks);

        let wma = format_capabilities(AudioFormat::Wma);
        assert!(!wma.can_read);
        assert!(!wma.can_write);
    }
}
