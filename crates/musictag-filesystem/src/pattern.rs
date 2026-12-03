//! Pattern template parser for filling tags from filenames and rendering filenames from tags.
//!
//! Supports both percent shorthand tokens (`%a`, `%b`, `%n`, `%t`, …) and readable
//! modern braced tokens (`{artist}`, `{album}`, `{track}`, `{title}`, …).

use std::path::{Path, PathBuf};

use musictag_core::{
    CoreError, ReleaseDate, TextTransformOptions, TrackMetadata, WhitespaceMode,
    apply_text_transform, sanitize_filename,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// Common preset patterns for extracting tags from filenames/paths.
pub const DEFAULT_TAG_PATTERNS: &[&str] = &[
    "%a - %b/%n - %t",
    "%a/%b/%n - %t",
    "%n - %t",
    "%n. %t",
    "%a - %t",
    "{artist}/{album}/{track} - {title}",
    "{track} - {artist} - {title}",
];

/// Common preset templates for rendering filenames/paths from tags.
pub const DEFAULT_RENAME_PATTERNS: &[&str] = &[
    "%n - %t",
    "%n - %a - %t",
    "%d-%n - %t",
    "%a/%b/%n - %t",
    "{track} - {title}",
    "{artist}/{year} - {album}/{track} - {title}",
];

/// Metadata field referenced by a pattern placeholder token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PatternToken {
    /// Track artist (`%a` / `{artist}`).
    Artist,
    /// Album artist (`%z` / `{album_artist}`).
    AlbumArtist,
    /// Album title (`%b` / `{album}`).
    Album,
    /// Track title (`%t` / `{title}`).
    Title,
    /// Track number (`%n` / `{track}`).
    Track,
    /// Total track count (`%l` / `{track_total}`).
    TrackTotal,
    /// Disc number (`%d` / `{disc}`).
    Disc,
    /// Total disc count (`%x` / `{disc_total}`).
    DiscTotal,
    /// Release year or date (`%y` / `{year}` / `{date}`).
    YearOrDate,
    /// Genre (`%g` / `{genre}`).
    Genre,
    /// Comment (`%c` / `{comment}`).
    Comment,
    /// Composer (`%p` / `{composer}`).
    Composer,
    /// Original artist (`%o` / `{original_artist}`).
    OriginalArtist,
    /// Copyright (`%r` / `{copyright}`).
    Copyright,
    /// URL (`%u` / `{url}`).
    Url,
    /// Encoded by (`%e` / `{encoded_by}`).
    EncodedBy,
    /// Ignored wildcard capture (`%i` / `{ignore}`).
    Ignore,
}

/// One parsed element of a [`PatternTemplate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternSegment {
    /// Verbatim literal text (including `/` path separators).
    Literal(String),
    /// Placeholder field token.
    Token(PatternToken),
}

/// Extension casing policy when rendering destination filenames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtensionCase {
    /// Keep original file extension casing untouched.
    #[default]
    Preserve,
    /// Force lowercase extension (e.g., `.FLAC` -> `.flac`).
    Lowercase,
    /// Force uppercase extension (e.g., `.flac` -> `.FLAC`).
    Uppercase,
}

/// Rendering options when formatting filenames or paths from [`TrackMetadata`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderOptions {
    /// Zero-padding width for track numbers (e.g., `2` -> `"01"`).
    pub track_pad_width: usize,
    /// Zero-padding width for disc numbers (e.g., `1` -> `"1"`, `2` -> `"01"`).
    pub disc_pad_width: usize,
    /// Whitespace normalization applied to rendered segments.
    pub whitespace_mode: WhitespaceMode,
    /// Replacement character for illegal filesystem characters in rendered segments.
    pub illegal_char_replacement: char,
    /// Output extension casing strategy.
    pub extension_case: ExtensionCase,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            track_pad_width: 2,
            disc_pad_width: 1,
            whitespace_mode: WhitespaceMode::Unchanged,
            illegal_char_replacement: '_',
            extension_case: ExtensionCase::Preserve,
        }
    }
}

/// Compiled pattern template supporting both tag extraction and filename rendering.
#[derive(Debug, Clone)]
pub struct PatternTemplate {
    raw: String,
    segments: Vec<PatternSegment>,
    dir_separator_count: usize,
    extraction_regex: Regex,
}

impl PatternTemplate {
    /// Parses a pattern string containing `%` and/or `{name}` tokens.
    pub fn parse(pattern: &str) -> Result<Self, CoreError> {
        let mut segments = Vec::new();
        let mut literal = String::new();
        let mut chars = pattern.chars().peekable();

        while let Some(ch) = chars.next() {
            if ch == '%' {
                match chars.peek().copied() {
                    Some('%') => {
                        chars.next();
                        literal.push('%');
                    }
                    Some(code) => {
                        if let Some(tok) = parse_percent_token(code) {
                            chars.next();
                            push_literal(&mut segments, &mut literal);
                            segments.push(PatternSegment::Token(tok));
                        } else {
                            return Err(CoreError::Filesystem {
                                path: PathBuf::from(pattern),
                                message: format!("unknown pattern specifier '%{code}'"),
                            });
                        }
                    }
                    None => literal.push('%'),
                }
            } else if ch == '{' {
                let mut name = String::new();
                let mut closed = false;
                for inner in chars.by_ref() {
                    if inner == '}' {
                        closed = true;
                        break;
                    }
                    name.push(inner);
                }
                if !closed {
                    return Err(CoreError::Filesystem {
                        path: PathBuf::from(pattern),
                        message: "unclosed '{' in pattern template".to_owned(),
                    });
                }
                let tok = parse_named_token(&name).ok_or_else(|| CoreError::Filesystem {
                    path: PathBuf::from(pattern),
                    message: format!("unknown named pattern token '{{{name}}}'"),
                })?;
                push_literal(&mut segments, &mut literal);
                segments.push(PatternSegment::Token(tok));
            } else {
                literal.push(ch);
            }
        }

        push_literal(&mut segments, &mut literal);
        let dir_separator_count = segments
            .iter()
            .filter_map(|seg| match seg {
                PatternSegment::Literal(lit) => Some(lit.matches('/').count()),
                PatternSegment::Token(_) => None,
            })
            .sum();

        let extraction_regex = compile_extraction_regex(&segments)?;

        Ok(Self {
            raw: pattern.to_owned(),
            segments,
            dir_separator_count,
            extraction_regex,
        })
    }

    /// Returns the original raw pattern string.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Returns parsed segments.
    pub fn segments(&self) -> &[PatternSegment] {
        &self.segments
    }

    /// Extracts metadata fields from `path` (using as many trailing directory components
    /// as `/` separators appear in the pattern, plus the filename stem without extension).
    ///
    /// Returns `Ok(None)` when the path does not match the pattern.
    pub fn extract_from_path(
        &self,
        path: &Path,
        base: &TrackMetadata,
        overwrite_existing: bool,
        whitespace_mode: WhitespaceMode,
    ) -> Result<Option<TrackMetadata>, CoreError> {
        let Some(candidate) = extract_matching_tail(path, self.dir_separator_count) else {
            return Ok(None);
        };

        let Some(captures) = self.extraction_regex.captures(&candidate) else {
            return Ok(None);
        };

        let mut updated = base.clone();
        let transform_opts = TextTransformOptions {
            whitespace_mode,
            trim: true,
            ..TextTransformOptions::default()
        };

        let mut group_idx = 1usize;
        for seg in &self.segments {
            let PatternSegment::Token(token) = seg else {
                continue;
            };
            if let Some(matched) = captures.get(group_idx) {
                let raw_val = matched.as_str();
                let cleaned = apply_text_transform(raw_val, &transform_opts)?;
                if !cleaned.is_empty() {
                    apply_extracted_token(&mut updated, *token, cleaned, overwrite_existing);
                }
            }
            group_idx += 1;
        }

        Ok(Some(updated))
    }

    /// Renders a destination path for `original_path` using `metadata` and `options`.
    ///
    /// - If the template contains no `/` separators, the rendered filename replaces only the
    ///   file name within `original_path`'s parent directory.
    /// - If the template contains `/` separators, the rendered relative path is anchored inside
    ///   `base_root` (or `original_path`'s parent directory if `base_root` is `None`).
    pub fn render_destination_path(
        &self,
        original_path: &Path,
        base_root: Option<&Path>,
        metadata: &TrackMetadata,
        options: &RenderOptions,
    ) -> Result<PathBuf, CoreError> {
        let mut rendered = String::new();
        for seg in &self.segments {
            match seg {
                PatternSegment::Literal(lit) => rendered.push_str(lit),
                PatternSegment::Token(tok) => {
                    // Sanitize each token value before joining so '/' or '..' inside a tag
                    // (e.g. artist "AC/DC") can never inject unexpected subdirectories.
                    let raw_val = format_token_value(*tok, metadata, options);
                    let safe_val = sanitize_filename(&raw_val, options.illegal_char_replacement);
                    rendered.push_str(&safe_val);
                }
            }
        }

        let transform_opts = TextTransformOptions {
            whitespace_mode: options.whitespace_mode,
            trim: true,
            ..TextTransformOptions::default()
        };

        let raw_parts: Vec<&str> = rendered.split('/').collect();
        let mut clean_parts = Vec::with_capacity(raw_parts.len());
        for part in raw_parts {
            let transformed = apply_text_transform(part, &transform_opts)?;
            let safe = sanitize_filename(&transformed, options.illegal_char_replacement);
            if safe.is_empty() {
                return Err(CoreError::Filesystem {
                    path: original_path.to_path_buf(),
                    message: format!(
                        "pattern '{}' rendered an empty path component for file",
                        self.raw
                    ),
                });
            }
            clean_parts.push(safe);
        }

        let extension = original_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|ext| match options.extension_case {
                ExtensionCase::Preserve => ext.to_owned(),
                ExtensionCase::Lowercase => ext.to_ascii_lowercase(),
                ExtensionCase::Uppercase => ext.to_ascii_uppercase(),
            });

        if let Some(last) = clean_parts.last_mut()
            && let Some(ext) = extension
            && !ext.is_empty()
        {
            last.push('.');
            last.push_str(&ext);
        }

        let anchor = if self.dir_separator_count > 0 {
            base_root
                .or_else(|| original_path.parent())
                .unwrap_or_else(|| Path::new("."))
        } else {
            original_path.parent().unwrap_or_else(|| Path::new("."))
        };

        let mut dest = anchor.to_path_buf();
        for part in clean_parts {
            dest.push(part);
        }
        Ok(dest)
    }
}

fn compile_extraction_regex(segments: &[PatternSegment]) -> Result<Regex, CoreError> {
    let mut pattern = String::from("^");
    for seg in segments {
        match seg {
            PatternSegment::Literal(lit) => pattern.push_str(&regex::escape(lit)),
            PatternSegment::Token(
                PatternToken::Track
                | PatternToken::TrackTotal
                | PatternToken::Disc
                | PatternToken::DiscTotal,
            ) => {
                pattern.push_str(r"(\d+)");
            }
            PatternSegment::Token(PatternToken::YearOrDate) => {
                pattern.push_str(r"(\d{4}(?:-\d{1,2}(?:-\d{1,2})?)?)");
            }
            PatternSegment::Token(_) => {
                pattern.push_str(r"([^/]+?)");
            }
        }
    }
    pattern.push('$');

    Regex::new(&pattern).map_err(|source| CoreError::InvalidRegex { pattern, source })
}

fn push_literal(segments: &mut Vec<PatternSegment>, literal: &mut String) {
    if !literal.is_empty() {
        segments.push(PatternSegment::Literal(std::mem::take(literal)));
    }
}

const fn parse_percent_token(code: char) -> Option<PatternToken> {
    match code {
        'a' => Some(PatternToken::Artist),
        'z' => Some(PatternToken::AlbumArtist),
        'b' => Some(PatternToken::Album),
        't' => Some(PatternToken::Title),
        'n' => Some(PatternToken::Track),
        'l' => Some(PatternToken::TrackTotal),
        'd' => Some(PatternToken::Disc),
        'x' => Some(PatternToken::DiscTotal),
        'y' => Some(PatternToken::YearOrDate),
        'g' => Some(PatternToken::Genre),
        'c' => Some(PatternToken::Comment),
        'p' => Some(PatternToken::Composer),
        'o' => Some(PatternToken::OriginalArtist),
        'r' => Some(PatternToken::Copyright),
        'u' => Some(PatternToken::Url),
        'e' => Some(PatternToken::EncodedBy),
        'i' => Some(PatternToken::Ignore),
        _ => None,
    }
}

fn parse_named_token(name: &str) -> Option<PatternToken> {
    match name.trim().to_ascii_lowercase().as_str() {
        "artist" => Some(PatternToken::Artist),
        "album_artist" | "albumartist" => Some(PatternToken::AlbumArtist),
        "album" => Some(PatternToken::Album),
        "title" => Some(PatternToken::Title),
        "track" | "track_number" => Some(PatternToken::Track),
        "track_total" => Some(PatternToken::TrackTotal),
        "disc" | "disc_number" => Some(PatternToken::Disc),
        "disc_total" => Some(PatternToken::DiscTotal),
        "year" | "date" => Some(PatternToken::YearOrDate),
        "genre" => Some(PatternToken::Genre),
        "comment" => Some(PatternToken::Comment),
        "composer" => Some(PatternToken::Composer),
        "original_artist" => Some(PatternToken::OriginalArtist),
        "copyright" => Some(PatternToken::Copyright),
        "url" => Some(PatternToken::Url),
        "encoded_by" => Some(PatternToken::EncodedBy),
        "ignore" => Some(PatternToken::Ignore),
        _ => None,
    }
}

fn extract_matching_tail(path: &Path, dir_levels: usize) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    if dir_levels == 0 {
        return Some(stem.to_owned());
    }

    let mut parts = vec![stem.to_owned()];
    let mut current = path.parent();
    for _ in 0..dir_levels {
        let dir = current?;
        let name = dir.file_name()?.to_str()?;
        parts.push(name.to_owned());
        current = dir.parent();
    }
    parts.reverse();
    Some(parts.join("/"))
}

fn apply_extracted_token(
    meta: &mut TrackMetadata,
    token: PatternToken,
    value: String,
    overwrite: bool,
) {
    match token {
        PatternToken::Artist if overwrite || meta.artists.is_empty() => {
            meta.artists = vec![value];
        }
        PatternToken::AlbumArtist if overwrite || meta.album_artists.is_empty() => {
            meta.album_artists = vec![value];
        }
        PatternToken::Album if overwrite || meta.album.is_none() => {
            meta.album = Some(value);
        }
        PatternToken::Title if overwrite || meta.title.is_none() => {
            meta.title = Some(value);
        }
        PatternToken::Track if overwrite || meta.track.number.is_none() => {
            if let Ok(num) = value.parse::<u32>() {
                meta.track.number = Some(num);
            }
        }
        PatternToken::TrackTotal if overwrite || meta.track.total.is_none() => {
            if let Ok(num) = value.parse::<u32>() {
                meta.track.total = Some(num);
            }
        }
        PatternToken::Disc if overwrite || meta.disc.number.is_none() => {
            if let Ok(num) = value.parse::<u32>() {
                meta.disc.number = Some(num);
            }
        }
        PatternToken::DiscTotal if overwrite || meta.disc.total.is_none() => {
            if let Ok(num) = value.parse::<u32>() {
                meta.disc.total = Some(num);
            }
        }
        PatternToken::YearOrDate if overwrite || meta.release_date.is_none() => {
            if let Ok(date) = ReleaseDate::parse(&value) {
                meta.release_date = Some(date);
            }
        }
        PatternToken::Genre if overwrite || meta.genres.is_empty() => {
            meta.genres = vec![value];
        }
        PatternToken::Comment if overwrite || meta.comment.is_none() => {
            meta.comment = Some(value);
        }
        PatternToken::Composer if overwrite || meta.composers.is_empty() => {
            meta.composers = vec![value];
        }
        PatternToken::OriginalArtist if overwrite || meta.original_artist.is_none() => {
            meta.original_artist = Some(value);
        }
        PatternToken::Copyright if overwrite || meta.copyright.is_none() => {
            meta.copyright = Some(value);
        }
        PatternToken::Url if overwrite || meta.url.is_none() => {
            meta.url = Some(value);
        }
        PatternToken::EncodedBy if overwrite || meta.encoded_by.is_none() => {
            meta.encoded_by = Some(value);
        }
        _ => {}
    }
}

fn format_token_value(
    token: PatternToken,
    meta: &TrackMetadata,
    options: &RenderOptions,
) -> String {
    match token {
        PatternToken::Artist => meta.artist_display(),
        PatternToken::AlbumArtist => {
            if meta.album_artists.is_empty() {
                meta.artist_display()
            } else {
                meta.album_artist_display()
            }
        }
        PatternToken::Album => meta.album.clone().unwrap_or_default(),
        PatternToken::Title => meta.title.clone().unwrap_or_default(),
        PatternToken::Track => meta.track.number.map_or_else(String::new, |n| {
            let w = options.track_pad_width;
            format!("{n:0w$}")
        }),
        PatternToken::TrackTotal => meta.track.total.map_or_else(String::new, |n| {
            let w = options.track_pad_width;
            format!("{n:0w$}")
        }),
        PatternToken::Disc => meta.disc.number.map_or_else(String::new, |n| {
            let w = options.disc_pad_width;
            format!("{n:0w$}")
        }),
        PatternToken::DiscTotal => meta.disc.total.map_or_else(String::new, |n| {
            let w = options.disc_pad_width;
            format!("{n:0w$}")
        }),
        PatternToken::YearOrDate => meta
            .release_date
            .map_or_else(String::new, |d| d.year.to_string()),
        PatternToken::Genre => meta.genre_display(),
        PatternToken::Comment => meta.comment.clone().unwrap_or_default(),
        PatternToken::Composer => meta.composers.join("; "),
        PatternToken::OriginalArtist => meta.original_artist.clone().unwrap_or_default(),
        PatternToken::Copyright => meta.copyright.clone().unwrap_or_default(),
        PatternToken::Url => meta.url.clone().unwrap_or_default(),
        PatternToken::EncodedBy => meta.encoded_by.clone().unwrap_or_default(),
        PatternToken::Ignore => String::new(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use musictag_core::TrackNumber;
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn extracts_tags_from_legacy_and_named_patterns() {
        let pat = PatternTemplate::parse("%a/%y - %b/%n - %t").expect("parse");
        let path = Path::new("/music/The Signals/2026 - Northern Lights/02 - After_Hours.flac");
        let extracted = pat
            .extract_from_path(
                path,
                &TrackMetadata::default(),
                true,
                WhitespaceMode::UnderscoresToSpaces,
            )
            .expect("extract")
            .expect("matched");

        assert_eq!(extracted.artists, vec!["The Signals"]);
        assert_eq!(extracted.release_date, Some(ReleaseDate::from_year(2026)));
        assert_eq!(extracted.album.as_deref(), Some("Northern Lights"));
        assert_eq!(extracted.track.number, Some(2));
        assert_eq!(extracted.title.as_deref(), Some("After Hours"));

        let named = PatternTemplate::parse("{artist}/{album}/{track} - {title}").expect("named");
        let extracted2 = named
            .extract_from_path(
                Path::new("/lib/Élodie/Écho/07 - Nuit.mp3"),
                &TrackMetadata::default(),
                true,
                WhitespaceMode::Unchanged,
            )
            .expect("extract2")
            .expect("matched2");
        assert_eq!(extracted2.artists, vec!["Élodie"]);
        assert_eq!(extracted2.album.as_deref(), Some("Écho"));
        assert_eq!(extracted2.track.number, Some(7));
        assert_eq!(extracted2.title.as_deref(), Some("Nuit"));
    }

    #[test]
    fn renders_sanitized_filenames_with_padding_and_extension_case() {
        let pat = PatternTemplate::parse("{artist}/{track} - {title}").expect("parse");
        let meta = TrackMetadata {
            artists: vec!["AC/DC".to_owned()],
            title: Some("Back: In*Black?".to_owned()),
            track: TrackNumber {
                number: Some(3),
                total: Some(10),
            },
            ..TrackMetadata::default()
        };
        let opts = RenderOptions {
            track_pad_width: 2,
            extension_case: ExtensionCase::Lowercase,
            ..RenderOptions::default()
        };

        let dest = pat
            .render_destination_path(
                Path::new("/music/unsorted/track3.FLAC"),
                Some(Path::new("/music")),
                &meta,
                &opts,
            )
            .expect("render");
        assert_eq!(
            dest,
            PathBuf::from("/music/AC_DC/03 - Back_ In_Black_.flac")
        );
    }

    proptest! {
        #[test]
        fn render_never_creates_illegal_filename_chars(
            artist in "[a-zA-Z0-9 _:/?*\"<>|]{1,20}",
            title in "[a-zA-Z0-9 _:/?*\"<>|]{1,20}",
            track in 1u32..99u32,
        ) {
            let pat = PatternTemplate::parse("{track} - {artist} - {title}").expect("parse");
            let meta = TrackMetadata {
                artists: vec![artist],
                title: Some(title),
                track: TrackNumber { number: Some(track), total: None },
                ..TrackMetadata::default()
            };
            if let Ok(dest) = pat.render_destination_path(
                Path::new("/tmp/orig.mp3"),
                None,
                &meta,
                &RenderOptions::default(),
            ) {
                let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("");
                prop_assert!(!name.contains('/'));
                prop_assert!(!name.contains('\\'));
                prop_assert!(!name.contains('\0'));
                prop_assert!(
                    std::path::Path::new(name)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
                );
            }
        }
    }
}
