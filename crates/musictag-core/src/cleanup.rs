//! Bulk metadata cleanup & spam sanitization rules for **MusicTag**.
//!
//! Cleans real-world audio library issues in bulk while preserving legitimate metadata:
//! - Strips website URLs, bare spam domains (e.g. `example.com`),
//!   social handles (`@example`), and release-group junk across all text metadata fields
//!   (`Title`, `Artist`, `Album`, `Album Artist`, `Genre`, `Composer`, `Original Artist`,
//!   `Publisher`, `Copyright`, `Comment`, `Lyrics`, `Encoded By`, and `URL`).
//! - Cleans artist names polluted with leading track numbers (`01. Inna`), audio tags
//!   (`(Acapella) Mya`), or jammed artist/title pairs (`Xzibit-Los Angeles Times`), without
//!   harming legitimate numeric/hyphenated artists (`50 Cent`, `2Pac`, `Jay-Z`, `Ne-Yo`).
//! - Optionally splits compilation `Title - Artist` (or `Artist - Title`) entries when
//!   `Artist` is `"Various"` or blank.

use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::TrackMetadata;

/// How to handle `"Left - Right"` titles when the track's `Artist` is blank or `"Various"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompilationTitleSplit {
    /// Do not split `Title` on `" - "`.
    Off,
    /// Interpret `"Left - Right"` as `"Title - Artist"` (e.g. `"If I Go - Ella Eyre"`).
    #[default]
    TitleDashArtist,
    /// Interpret `"Left - Right"` as `"Artist - Title"` (e.g. `"Ella Eyre - If I Go"`).
    ArtistDashTitle,
}

/// Configurable rules for bulk tag cleanup & spam removal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct TagCleanupOptions {
    /// Strip URLs, bare website domains, emails, and `@handles` from metadata fields
    /// (including bracketed `[site.com]` tags inside Album/Title/Artist).
    pub strip_urls_and_handles: bool,
    /// Clear scene release-group copyright junk (e.g. `©EX-RG`, `Rip by ...`).
    pub clear_junk_copyright: bool,
    /// Strip leading track numbers from Artist / Album Artist (e.g. `01. Inna` -> `Inna`),
    /// while preserving real numeric artist names (`50 Cent`, `2Pac`, `3 Doors Down`).
    pub strip_artist_track_numbers: bool,
    /// Strip leading bracketed audio labels from Artist (e.g. `(Acapella) Mya` -> `Mya`).
    pub strip_artist_prefix_tags: bool,
    /// Split jammed `Artist - Song` or `Artist-Multi Word Song` inside the Artist field
    /// (e.g. `Xzibit-Los Angeles Times` -> Artist `Xzibit`, Title `Los Angeles Times`).
    pub split_artist_song_jam: bool,
    /// Split `Title` when `Artist` is blank or `"Various"` / `"Various Artists"`.
    pub compilation_split: CompilationTitleSplit,
    /// Clear the `Comment` field completely across all target files.
    pub clear_comment: bool,
    /// Clear the `Copyright` field completely across all target files.
    pub clear_copyright: bool,
    /// Clear the `Lyrics` field completely across all target files.
    pub clear_lyrics: bool,
    /// Trim leading/trailing spaces and collapse repeated internal spaces.
    pub trim_and_collapse_whitespace: bool,
}

impl Default for TagCleanupOptions {
    fn default() -> Self {
        Self {
            strip_urls_and_handles: true,
            clear_junk_copyright: true,
            strip_artist_track_numbers: true,
            strip_artist_prefix_tags: true,
            split_artist_song_jam: true,
            compilation_split: CompilationTitleSplit::TitleDashArtist,
            clear_comment: false,
            clear_copyright: false,
            clear_lyrics: false,
            trim_and_collapse_whitespace: true,
        }
    }
}

/// Applies bulk cleanup rules to `meta`, returning the sanitized [`TrackMetadata`] and whether
/// any field actually changed.
pub fn clean_track_metadata(
    meta: &TrackMetadata,
    opts: &TagCleanupOptions,
) -> (TrackMetadata, bool) {
    let mut next = meta.clone();

    // 1. Optional full clears for Comment, Copyright, Lyrics
    if opts.clear_comment {
        next.comment = None;
    }
    if opts.clear_copyright {
        next.copyright = None;
    }
    if opts.clear_lyrics {
        next.lyrics = None;
    }

    // 2. Strip bracketed/inline URLs, domains, and handles across all text metadata fields
    if opts.strip_urls_and_handles {
        next.title = clean_core_opt(next.title.as_deref(), opts.trim_and_collapse_whitespace);
        next.album = clean_core_opt(next.album.as_deref(), opts.trim_and_collapse_whitespace);
        next.artists = clean_core_vec(&next.artists, opts.trim_and_collapse_whitespace);
        next.album_artists = clean_core_vec(&next.album_artists, opts.trim_and_collapse_whitespace);
        next.genres = clean_spam_vec(&next.genres, opts.trim_and_collapse_whitespace);
        next.composers = clean_spam_vec(&next.composers, opts.trim_and_collapse_whitespace);
        next.original_artist = clean_core_opt(
            next.original_artist.as_deref(),
            opts.trim_and_collapse_whitespace,
        );

        next.publisher =
            clean_spam_field(next.publisher.as_deref(), opts.trim_and_collapse_whitespace);
        next.copyright =
            clean_spam_field(next.copyright.as_deref(), opts.trim_and_collapse_whitespace);
        next.encoded_by = clean_spam_field(
            next.encoded_by.as_deref(),
            opts.trim_and_collapse_whitespace,
        );
        next.url = clean_spam_field(next.url.as_deref(), opts.trim_and_collapse_whitespace);
        next.comment = clean_spam_field(next.comment.as_deref(), opts.trim_and_collapse_whitespace);
        next.lyrics = clean_lyrics_field(next.lyrics.as_deref(), opts.trim_and_collapse_whitespace);
    }

    // 3. Clear release-group copyright junk (e.g. `©EX-RG`)
    if opts.clear_junk_copyright
        && let Some(ref copy) = next.copyright
        && is_release_group_junk(copy)
    {
        next.copyright = None;
    }

    // 4. Clean messy Artist & Album Artist names
    if opts.strip_artist_track_numbers || opts.strip_artist_prefix_tags {
        next.artists = next
            .artists
            .iter()
            .filter_map(|a| clean_artist_name(a, opts))
            .collect();
        next.album_artists = next
            .album_artists
            .iter()
            .filter_map(|a| clean_artist_name(a, opts))
            .collect();
    }

    // 5. Split jammed `Artist-Song Title` inside Artist (e.g. `Xzibit-Los Angeles Times`)
    if opts.split_artist_song_jam && next.artists.len() == 1 {
        let current_artist = next.artists[0].clone();
        if let Some((clean_artist, extracted_title)) =
            split_jammed_artist(&current_artist, next.title.as_deref())
        {
            next.artists = vec![clean_artist];
            let should_fill_title = next.title.as_deref().is_none_or(|t| {
                let trimmed = t.trim();
                trimmed.is_empty() || trimmed.eq_ignore_ascii_case(&current_artist)
            });
            if should_fill_title {
                next.title = Some(extracted_title);
            }
        }
    }

    // 6. Split compilation `Title - Artist` / `Artist - Title` when Artist is blank or "Various"
    if opts.compilation_split != CompilationTitleSplit::Off {
        let is_placeholder_artist = next.artists.is_empty()
            || (next.artists.len() == 1 && is_generic_artist_placeholder(&next.artists[0]));
        if is_placeholder_artist
            && let Some(ref raw_title) = next.title.clone()
            && let Some((left, right)) = split_spaced_dash(raw_title)
        {
            let (new_title, new_artist) = match opts.compilation_split {
                CompilationTitleSplit::TitleDashArtist => (left, right),
                CompilationTitleSplit::ArtistDashTitle => (right, left),
                CompilationTitleSplit::Off => unreachable!(),
            };
            if !new_title.is_empty() && !new_artist.is_empty() {
                next.title = Some(new_title);
                next.artists = vec![new_artist];
            }
        }
    }

    // 7. Final whitespace normalization if requested
    if opts.trim_and_collapse_whitespace {
        next.title = normalize_opt(next.title.as_deref());
        next.album = normalize_opt(next.album.as_deref());
        next.original_artist = normalize_opt(next.original_artist.as_deref());
        next.publisher = normalize_opt(next.publisher.as_deref());
        next.copyright = normalize_opt(next.copyright.as_deref());
        next.encoded_by = normalize_opt(next.encoded_by.as_deref());
        next.url = normalize_opt(next.url.as_deref());
        next.comment = normalize_opt(next.comment.as_deref());
        next.artists = normalize_vec(&next.artists);
        next.album_artists = normalize_vec(&next.album_artists);
        next.genres = normalize_vec(&next.genres);
        next.composers = normalize_vec(&next.composers);
    }

    let changed = next != *meta;
    (next, changed)
}

fn clean_core_opt(raw: Option<&str>, normalize_ws: bool) -> Option<String> {
    let text = raw?;
    let stripped = strip_bracketed_spam(text);
    let stripped = strip_inline_urls_and_handles(&stripped);
    let cleaned = tidy_leftover_punctuation(&stripped, normalize_ws);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn clean_core_vec(items: &[String], normalize_ws: bool) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| clean_core_opt(Some(item.as_str()), normalize_ws))
        .collect()
}

fn clean_spam_vec(items: &[String], normalize_ws: bool) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| clean_spam_field(Some(item.as_str()), normalize_ws))
        .collect()
}

fn clean_spam_field(raw: Option<&str>, normalize_ws: bool) -> Option<String> {
    let text = raw?;
    if text.trim().is_empty() {
        return None;
    }
    let stripped = strip_bracketed_spam(text);
    let stripped = strip_inline_urls_and_handles(&stripped);
    let stripped = strip_promo_phrases(&stripped);
    let cleaned = tidy_leftover_punctuation(&stripped, normalize_ws);
    if cleaned.is_empty() || !cleaned.chars().any(char::is_alphanumeric) {
        None
    } else {
        Some(cleaned)
    }
}

fn clean_lyrics_field(raw: Option<&str>, normalize_ws: bool) -> Option<String> {
    let text = raw?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Preserve legitimate multi-line lyrics; only strip spam lines inside them.
    let mut kept_lines = Vec::new();
    let mut had_spam = false;
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() {
            if !kept_lines.is_empty() {
                kept_lines.push(String::new());
            }
            continue;
        }
        let cleaned_line = clean_spam_field(Some(l), normalize_ws);
        match cleaned_line {
            Some(c) => {
                if c != l {
                    had_spam = true;
                }
                kept_lines.push(c);
            }
            None => {
                had_spam = true;
            }
        }
    }

    while kept_lines.last().is_some_and(String::is_empty) {
        kept_lines.pop();
    }

    if kept_lines.is_empty() {
        None
    } else if !had_spam {
        Some(text.to_owned())
    } else {
        Some(kept_lines.join("\n"))
    }
}

fn clean_artist_name(raw: &str, opts: &TagCleanupOptions) -> Option<String> {
    let mut current = raw.trim().to_owned();
    if current.is_empty() {
        return None;
    }

    // Loop up to 3 times in case both track number and prefix tag exist (e.g. `01. (Acapella) Mya`)
    for _ in 0..3 {
        let before = current.clone();
        if opts.strip_artist_track_numbers {
            let stripped = track_prefix_re().replace(&current, "").trim().to_owned();
            current = stripped;
        }
        if opts.strip_artist_prefix_tags {
            let stripped = artist_prefix_tag_re()
                .replace(&current, "")
                .trim()
                .to_owned();
            current = stripped;
        }
        if current == before {
            break;
        }
    }

    if current.is_empty() {
        None
    } else {
        Some(current)
    }
}

fn split_jammed_artist(artist: &str, existing_title: Option<&str>) -> Option<(String, String)> {
    // 1. Spaced dash: `Artist - Song Title`
    if let Some((left, right)) = split_spaced_dash(artist) {
        let title_matches_or_missing = existing_title.is_none_or(|t| {
            let trimmed = t.trim();
            trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case(&right)
                || trimmed.eq_ignore_ascii_case(artist)
        });
        if title_matches_or_missing && !left.is_empty() && !right.is_empty() {
            return Some((left, right));
        }
    }

    // 2. Unspaced hyphen: `Xzibit-Los Angeles Times`
    // Only split when the right-hand side is clearly a multi-word song title (or matches existing Title),
    // so genuine hyphenated artist names like `Jay-Z`, `Ne-Yo`, `T-Pain`, `A-Ha`, `Alt-J`, `blink-182`
    // are NEVER split.
    if let Some((raw_left, raw_right)) = artist.split_once('-') {
        let left = raw_left.trim();
        let right = raw_right.trim();
        if left.len() >= 2 && right.len() >= 3 {
            let right_word_count = right.split_whitespace().count();
            let title_matches = existing_title.is_some_and(|t| {
                let trimmed = t.trim();
                !trimmed.is_empty()
                    && (trimmed.eq_ignore_ascii_case(right) || trimmed.eq_ignore_ascii_case(artist))
            });
            let left_is_single_word = !left.contains(' ');
            if title_matches
                || (left_is_single_word
                    && right_word_count >= 2
                    && !is_known_hyphenated_artist(artist))
            {
                return Some((left.to_owned(), right.to_owned()));
            }
        }
    }

    None
}

fn is_known_hyphenated_artist(artist: &str) -> bool {
    let lower = artist.to_ascii_lowercase();
    lower.starts_with("wu-tang")
        || lower.starts_with("a-ha")
        || lower.starts_with("jay-z")
        || lower.starts_with("ne-yo")
        || lower.starts_with("t-pain")
        || lower.starts_with("g-eazy")
        || lower.starts_with("alt-j")
        || lower.starts_with("b-52")
        || lower.starts_with("blink-182")
        || lower.starts_with("k-ci")
        || lower.starts_with("ol'")
}

fn is_generic_artist_placeholder(artist: &str) -> bool {
    let lower = artist.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "" | "various"
            | "various artists"
            | "va"
            | "v.a."
            | "v/a"
            | "unknown"
            | "unknown artist"
            | "artist"
            | "none"
    )
}

fn is_release_group_junk(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    release_group_re().is_match(trimmed)
}

fn split_spaced_dash(input: &str) -> Option<(String, String)> {
    for sep in [" - ", " – ", " — "] {
        if let Some((left, right)) = input.split_once(sep) {
            let l = left.trim();
            let r = right.trim();
            if !l.is_empty() && !r.is_empty() {
                return Some((l.to_owned(), r.to_owned()));
            }
        }
    }
    None
}

fn strip_bracketed_spam(input: &str) -> String {
    bracketed_spam_re().replace_all(input, "").into_owned()
}

fn strip_inline_urls_and_handles(input: &str) -> String {
    let no_urls = url_and_domain_re().replace_all(input, " ");
    let no_emails = email_re().replace_all(&no_urls, " ");
    handle_re().replace_all(&no_emails, " ").into_owned()
}

fn strip_promo_phrases(input: &str) -> String {
    promo_phrase_re().replace_all(input, " ").into_owned()
}

fn tidy_leftover_punctuation(input: &str, normalize_ws: bool) -> String {
    let no_empty_brackets = empty_brackets_re().replace_all(input, " ");
    let collapsed = if normalize_ws {
        collapse_spaces(&no_empty_brackets)
    } else {
        no_empty_brackets.into_owned()
    };
    collapsed
        .trim_matches(|c: char| {
            c.is_whitespace() || matches!(c, '-' | '–' | '—' | '|' | '/' | ':' | ';' | '©' | '®')
        })
        .trim()
        .to_owned()
}

fn collapse_spaces(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn normalize_opt(raw: Option<&str>) -> Option<String> {
    let trimmed = collapse_spaces(raw?).trim().to_owned();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn normalize_vec(items: &[String]) -> Vec<String> {
    items
        .iter()
        .filter_map(|s| normalize_opt(Some(s.as_str())))
        .collect()
}

fn compile_static<'a>(cell: &'a OnceLock<Regex>, pattern: &str) -> &'a Regex {
    cell.get_or_init(|| {
        #[allow(clippy::expect_used)]
        Regex::new(pattern).expect("static cleanup regex must compile")
    })
}

fn bracketed_spam_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(
        &RE,
        r"(?i)\s*[\(\[][^\)\]]*(?:https?://|www\.|@[a-z0-9_]{2,}|\b[a-z0-9-]+\.(?:com|net|org|info|biz|io|me|tv|co|cc|to|ru|uk|de|fr|pl|nl|xyz|club|music|fm|gg)\b)[^\)\]]*[\)\]]",
    )
}

fn url_and_domain_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(
        &RE,
        r"(?i)(?:https?://\S+|www\.\S+|\b(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+(?:com|net|org|info|biz|io|me|tv|co|cc|to|ru|uk|de|fr|pl|nl|xyz|club|music|fm|gg)(?:/\S*)?\b)",
    )
}

fn email_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(&RE, r"(?i)\b[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}\b")
}

fn handle_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(&RE, r"(?i)(?:^|\s)@[a-z0-9_]{2,30}\b")
}

fn promo_phrase_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(
        &RE,
        r"(?i)\b(?:downloaded\s+from|visit\s+us\s+at|visit|follow\s+us\s+on|follow|ripped\s+by|rip\s+by|uploaded\s+by|brought\s+to\s+you\s+by|powered\s+by|for\s+more\s+music|for\s+more|twitter|instagram|facebook|telegram)\b",
    )
}

fn empty_brackets_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(&RE, r"\(\s*\)|\[\s*\]")
}

fn track_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(&RE, r"^\s*\d{1,3}\s*(?:[.)_]|-\s+)\s*")
}

fn artist_prefix_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(
        &RE,
        r"(?i)^\s*[\(\[]\s*(?:acapella|a\s*capella|instrumental|remix|clean|dirty|explicit|radio\s*edit|extended|original|intro|outro|mashup|bootleg|live|demo|bonus|promo|exclusive|hq|hd|cdq|mp3|flac)\b[^\)\]]*[\)\]]\s*[-–—:|]?\s*",
    )
}

fn release_group_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile_static(
        &RE,
        r"(?i)^(?:©|\(c\)|copyright)?\s*(?:[a-z0-9]{2,6}[-_][a-z0-9]{2,5}|ripped\s+by\b.*|encoded\s+by\b.*)$",
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn cleans_website_spam_across_album_publisher_copyright_comment_and_lyrics() {
        let meta = TrackMetadata {
            title: Some("Took My Love (feat. Red Foo)".to_owned()),
            artists: vec!["Pitbull".to_owned()],
            album: Some("Planet Pit (Deluxe Edition) [example.com]".to_owned()),
            publisher: Some("example.com".to_owned()),
            copyright: Some("example.com".to_owned()),
            comment: Some("example.com".to_owned()),
            lyrics: Some("example.com".to_owned()),
            ..TrackMetadata::default()
        };

        let (cleaned, changed) = clean_track_metadata(&meta, &TagCleanupOptions::default());
        assert!(changed);
        assert_eq!(
            cleaned.album.as_deref(),
            Some("Planet Pit (Deluxe Edition)")
        );
        assert_eq!(cleaned.publisher, None);
        assert_eq!(cleaned.copyright, None);
        assert_eq!(cleaned.comment, None);
        assert_eq!(cleaned.lyrics, None);
    }

    #[test]
    fn cleans_urls_from_genre_composer_original_artist_encoded_by_and_url_fields() {
        let meta = TrackMetadata {
            title: Some("Open Wide (feat. Big Sean)".to_owned()),
            artists: vec!["Calvin Harris".to_owned()],
            genres: vec![
                "https://www.example.com/MUSICPAGE".to_owned(),
                "Electronic".to_owned(),
            ],
            composers: vec!["https://www.example.com/MUSICPAGE".to_owned()],
            original_artist: Some("www.example.com".to_owned()),
            encoded_by: Some("Downloaded from example.com".to_owned()),
            url: Some("https://example.com/track".to_owned()),
            ..TrackMetadata::default()
        };

        let (cleaned, changed) = clean_track_metadata(&meta, &TagCleanupOptions::default());
        assert!(changed);
        assert_eq!(cleaned.genres, vec!["Electronic"]);
        assert_eq!(cleaned.composers, Vec::<String>::new());
        assert_eq!(cleaned.original_artist, None);
        assert_eq!(cleaned.encoded_by, None);
        assert_eq!(cleaned.url, None);
    }

    #[test]
    fn cleans_spam_comment_and_social_handles_while_preserving_real_publisher_and_lyrics() {
        let meta = TrackMetadata {
            title: Some("Spectrum".to_owned()),
            artists: vec!["Zedd".to_owned()],
            publisher: Some("Interscope".to_owned()),
            comment: Some("example.com - Follow @example".to_owned()),
            lyrics: Some(
                "Line one of real lyrics\nVisit www.example.com\nLine two of real lyrics"
                    .to_owned(),
            ),
            ..TrackMetadata::default()
        };

        let (cleaned, changed) = clean_track_metadata(&meta, &TagCleanupOptions::default());
        assert!(changed);
        assert_eq!(cleaned.publisher.as_deref(), Some("Interscope"));
        assert_eq!(cleaned.comment, None);
        assert_eq!(
            cleaned.lyrics.as_deref(),
            Some("Line one of real lyrics\nLine two of real lyrics")
        );
    }

    #[test]
    fn cleans_compilation_title_artist_and_release_group_copyright() {
        let meta = TrackMetadata {
            title: Some("If I Go - Ella Eyre".to_owned()),
            artists: vec!["Various".to_owned()],
            album: Some("Now That's What I Call House - CD1".to_owned()),
            album_artists: vec!["Various".to_owned()],
            copyright: Some("©EX-RG".to_owned()),
            ..TrackMetadata::default()
        };

        let (cleaned, changed) = clean_track_metadata(&meta, &TagCleanupOptions::default());
        assert!(changed);
        assert_eq!(cleaned.title.as_deref(), Some("If I Go"));
        assert_eq!(cleaned.artists, vec!["Ella Eyre"]);
        assert_eq!(cleaned.album_artists, vec!["Various"]);
        assert_eq!(cleaned.copyright, None);
    }

    #[test]
    fn cleans_artist_track_numbers_prefix_tags_and_jammed_song_names_safely() {
        let opts = TagCleanupOptions::default();

        for (raw, expected) in [
            ("01. Inna feat. Bob Taylor", "Inna feat. Bob Taylor"),
            (
                "02. Tiesto feat. C. C. Sheffield",
                "Tiesto feat. C. C. Sheffield",
            ),
            ("03. Annagrace", "Annagrace"),
            ("05. Cascada", "Cascada"),
            ("(Acapella) Mya", "Mya"),
            ("[Instrumental] Drake", "Drake"),
            ("50 Cent", "50 Cent"),
            ("2Pac", "2Pac"),
            ("3 Doors Down", "3 Doors Down"),
            ("Jay-Z", "Jay-Z"),
            ("Ne-Yo", "Ne-Yo"),
            ("'Til Tuesday", "'Til Tuesday"),
            ("Showbiz and A.G.", "Showbiz and A.G."),
        ] {
            let meta = TrackMetadata {
                title: Some("Track".to_owned()),
                artists: vec![raw.to_owned()],
                ..TrackMetadata::default()
            };
            let (cleaned, _) = clean_track_metadata(&meta, &opts);
            assert_eq!(cleaned.artists, vec![expected], "failed for '{raw}'");
        }

        // Jammed `Artist-Song Title` inside Artist
        let jammed = TrackMetadata {
            title: None,
            artists: vec!["Xzibit-Los Angeles Times".to_owned()],
            ..TrackMetadata::default()
        };
        let (cleaned, changed) = clean_track_metadata(&jammed, &opts);
        assert!(changed);
        assert_eq!(cleaned.artists, vec!["Xzibit"]);
        assert_eq!(cleaned.title.as_deref(), Some("Los Angeles Times"));
    }
}
