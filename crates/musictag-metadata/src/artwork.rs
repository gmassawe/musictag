//! Embedded album artwork inspection, resizing, format conversion, and disk import/export.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ImageFormat as ImgFormat, ImageReader};
use musictag_core::{Artwork, ArtworkType, CoreError, ImageFormat};

/// Target encoding format for [`convert_artwork`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetImageFormat {
    /// JPEG encoding with explicit quality (`1..=100`, recommended `85..=92`).
    Jpeg {
        /// Encoder quality factor (`1..=100`).
        quality: u8,
    },
    /// Lossless PNG encoding.
    Png,
}

/// Inspects `(width, height)` pixel dimensions of encoded image bytes without full decoding.
pub fn inspect_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    let reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    reader.into_dimensions().ok()
}

/// Loads an image file from disk into an [`Artwork`], inferring its MIME type, pixel dimensions,
/// and default [`ArtworkType`] from the filename (unless overridden).
pub fn load_artwork_from_path(
    path: &Path,
    artwork_type: Option<ArtworkType>,
    description: String,
) -> Result<Artwork, CoreError> {
    let data = fs::read(path).map_err(|err| CoreError::Filesystem {
        path: path.to_path_buf(),
        message: format!("failed to read artwork image: {err}"),
    })?;

    if data.is_empty() {
        return Err(CoreError::MetadataBackend {
            path: path.to_path_buf(),
            message: "artwork image file is empty".to_owned(),
        });
    }

    let detected = ImageFormat::from_magic_bytes(&data);
    if detected == ImageFormat::Unknown {
        return Err(CoreError::MetadataBackend {
            path: path.to_path_buf(),
            message: "unsupported or unrecognized image format".to_owned(),
        });
    }

    let (width, height) =
        inspect_dimensions(&data).map_or((None, None), |(w, h)| (Some(w), Some(h)));

    let inferred_type = artwork_type.unwrap_or_else(|| {
        path.file_name()
            .and_then(|n| n.to_str())
            .map_or(ArtworkType::FrontCover, ArtworkType::infer_from_filename)
    });

    Ok(Artwork {
        artwork_type: inferred_type,
        mime_type: detected.mime_type().to_owned(),
        description,
        data,
        width,
        height,
    })
}

/// Extracts an embedded [`Artwork`] to a file on disk without silently overwriting
/// unless `overwrite` is `true`.
pub fn extract_artwork_to_path(
    artwork: &Artwork,
    destination: &Path,
    overwrite: bool,
) -> Result<(), CoreError> {
    if !overwrite && destination.exists() {
        return Err(CoreError::FilenameConflict {
            path: destination.to_path_buf(),
        });
    }

    fs::write(destination, &artwork.data).map_err(|err| CoreError::Filesystem {
        path: destination.to_path_buf(),
        message: format!("failed to write extracted artwork: {err}"),
    })
}

/// Resizes an [`Artwork`] so its longest edge does not exceed `max_dimension` pixels,
/// preserving aspect ratio and re-encoding in `target_format`.
///
/// Images already within `max_dimension` are returned unchanged if their format matches
/// `target_format`, or converted without upscaling otherwise.
pub fn resize_artwork(
    artwork: &Artwork,
    max_dimension: u32,
    target_format: TargetImageFormat,
) -> Result<Artwork, CoreError> {
    if max_dimension == 0 {
        return Err(CoreError::MetadataBackend {
            path: Path::new("<artwork>").to_path_buf(),
            message: "max_dimension must be greater than 0".to_owned(),
        });
    }

    let img = image::load_from_memory(&artwork.data).map_err(|err| CoreError::MetadataBackend {
        path: Path::new("<artwork>").to_path_buf(),
        message: format!("failed to decode artwork for resizing: {err}"),
    })?;

    let resized = if img.width() > max_dimension || img.height() > max_dimension {
        img.resize(max_dimension, max_dimension, FilterType::Lanczos3)
    } else {
        img
    };

    encode_dynamic_image(&resized, artwork, target_format)
}

/// Converts an [`Artwork`] into the requested [`TargetImageFormat`] without changing dimensions.
pub fn convert_artwork(
    artwork: &Artwork,
    target_format: TargetImageFormat,
) -> Result<Artwork, CoreError> {
    let img = image::load_from_memory(&artwork.data).map_err(|err| CoreError::MetadataBackend {
        path: Path::new("<artwork>").to_path_buf(),
        message: format!("failed to decode artwork for conversion: {err}"),
    })?;

    encode_dynamic_image(&img, artwork, target_format)
}

fn encode_dynamic_image(
    img: &image::DynamicImage,
    original: &Artwork,
    target_format: TargetImageFormat,
) -> Result<Artwork, CoreError> {
    let mut buffer = Vec::new();
    let mime_type = match target_format {
        TargetImageFormat::Jpeg { quality } => {
            let clamped = quality.clamp(1, 100);
            let rgb = img.to_rgb8();
            let mut encoder = JpegEncoder::new_with_quality(&mut buffer, clamped);
            encoder
                .encode_image(&rgb)
                .map_err(|err| CoreError::MetadataBackend {
                    path: Path::new("<artwork>").to_path_buf(),
                    message: format!("failed to encode JPEG artwork: {err}"),
                })?;
            ImageFormat::Jpeg.mime_type().to_owned()
        }
        TargetImageFormat::Png => {
            let mut cursor = Cursor::new(&mut buffer);
            img.write_to(&mut cursor, ImgFormat::Png).map_err(|err| {
                CoreError::MetadataBackend {
                    path: Path::new("<artwork>").to_path_buf(),
                    message: format!("failed to encode PNG artwork: {err}"),
                }
            })?;
            ImageFormat::Png.mime_type().to_owned()
        }
    };

    Ok(Artwork {
        artwork_type: original.artwork_type,
        mime_type,
        description: original.description.clone(),
        data: buffer,
        width: Some(img.width()),
        height: Some(img.height()),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use image::{DynamicImage, RgbImage};
    use tempfile::tempdir;

    use super::*;

    fn sample_png_artwork(width: u32, height: u32) -> Artwork {
        let img = DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([
                u8::try_from(x % 256).unwrap_or(0),
                u8::try_from(y % 256).unwrap_or(0),
                128,
            ])
        }));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), ImgFormat::Png)
            .expect("encode png");
        Artwork {
            artwork_type: ArtworkType::FrontCover,
            mime_type: "image/png".to_owned(),
            description: "Cover".to_owned(),
            data: bytes,
            width: Some(width),
            height: Some(height),
        }
    }

    #[test]
    fn resize_convert_and_extract_round_trip() {
        let original = sample_png_artwork(120, 60);
        assert_eq!(inspect_dimensions(&original.data), Some((120, 60)));

        let resized = resize_artwork(&original, 40, TargetImageFormat::Jpeg { quality: 85 })
            .expect("resize to jpeg");
        assert_eq!(resized.mime_type, "image/jpeg");
        assert_eq!(resized.detected_format(), ImageFormat::Jpeg);
        assert_eq!(resized.width, Some(40));
        assert_eq!(resized.height, Some(20));

        let converted = convert_artwork(&resized, TargetImageFormat::Png).expect("convert to png");
        assert_eq!(converted.detected_format(), ImageFormat::Png);
        assert_eq!(converted.width, Some(40));
        assert_eq!(converted.height, Some(20));

        let dir = tempdir().expect("tempdir");
        let file_path = dir.path().join("back_cover.png");
        extract_artwork_to_path(&converted, &file_path, false).expect("extract");
        assert!(extract_artwork_to_path(&converted, &file_path, false).is_err());

        let reloaded =
            load_artwork_from_path(&file_path, None, "Back".to_owned()).expect("load back");
        assert_eq!(reloaded.artwork_type, ArtworkType::BackCover);
        assert_eq!(reloaded.width, Some(40));
        assert_eq!(reloaded.height, Some(20));
    }
}
