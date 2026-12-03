//! UTF-8-safe text processing, capitalization, whitespace normalization, and filename sanitization.

use regex::RegexBuilder;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// Minor English words typically kept lowercase in title case (unless first or last word).
const TITLE_CASE_EXEMPT_WORDS: &[&str] = &[
    "a", "an", "and", "as", "at", "by", "feat.", "for", "in", "nor", "of", "on", "or", "so", "the",
    "to", "v.", "vs.", "with", "yet",
];

/// Capitalization transformation strategy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CaseMode {
    /// Leave letter casing unchanged.
    #[default]
    Unchanged,
    /// Convert all characters to uppercase.
    Uppercase,
    /// Convert all characters to lowercase.
    Lowercase,
    /// Capitalize only the first alphabetic character of the string (and standalone `"I"`).
    SentenceCase,
    /// Capitalize each word with optional exempt prepositions and Roman numeral preservation.
    TitleCase {
        /// When `true`, capitalize exempt prepositions/conjunctions too.
        uppercase_prepositions: bool,
        /// When `true`, keep valid Roman numerals (e.g., `II`, `IV`, `IX`) uppercase.
        preserve_roman_numerals: bool,
    },
}

/// Whitespace and separator normalization strategy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WhitespaceMode {
    /// Leave spaces and underscores unchanged.
    #[default]
    Unchanged,
    /// Replace underscores (`_`) and URL-encoded spaces (`%20`) with ASCII spaces.
    UnderscoresToSpaces,
    /// Replace ASCII spaces with underscores (`_`).
    SpacesToUnderscores,
    /// Collapse runs of consecutive whitespace into a single space.
    CollapseSpaces,
    /// Remove all whitespace characters.
    RemoveAllSpaces,
}

/// Literal or regular-expression find-and-replace rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindReplaceRule {
    /// Search pattern (literal substring or regex).
    pub pattern: String,
    /// Replacement string.
    pub replacement: String,
    /// Interpret `pattern` as a regular expression when `true`.
    pub use_regex: bool,
    /// Match case-sensitively when `true`.
    pub case_sensitive: bool,
}

/// Composable batch text-processing options.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextTransformOptions {
    /// Optional find-and-replace rule applied first.
    pub find_replace: Option<FindReplaceRule>,
    /// Whitespace / underscore normalization mode.
    pub whitespace_mode: WhitespaceMode,
    /// Insert a space before internal uppercase letters (camelCase splitting).
    pub insert_space_before_capitals: bool,
    /// Letter capitalization mode.
    pub case_mode: CaseMode,
    /// Trim leading and trailing whitespace after transformations.
    pub trim: bool,
}

/// Applies the configured UTF-8-safe text transformations in deterministic order.
pub fn apply_text_transform(
    input: &str,
    options: &TextTransformOptions,
) -> Result<String, CoreError> {
    let mut current = input.to_owned();

    if let Some(rule) = &options.find_replace
        && !rule.pattern.is_empty()
    {
        current = apply_find_replace(&current, rule)?;
    }

    current = match options.whitespace_mode {
        WhitespaceMode::Unchanged => current,
        WhitespaceMode::UnderscoresToSpaces => current.replace("%20", " ").replace('_', " "),
        WhitespaceMode::SpacesToUnderscores => current.replace(' ', "_"),
        WhitespaceMode::CollapseSpaces => collapse_whitespace(&current),
        WhitespaceMode::RemoveAllSpaces => current.chars().filter(|c| !c.is_whitespace()).collect(),
    };

    if options.insert_space_before_capitals {
        current = insert_spaces_before_capitals(&current);
    }

    current = match options.case_mode {
        CaseMode::Unchanged => current,
        CaseMode::Uppercase => current.to_uppercase(),
        CaseMode::Lowercase => current.to_lowercase(),
        CaseMode::SentenceCase => to_sentence_case(&current),
        CaseMode::TitleCase {
            uppercase_prepositions,
            preserve_roman_numerals,
        } => to_title_case(&current, uppercase_prepositions, preserve_roman_numerals),
    };

    if options.trim {
        return Ok(current.trim().to_owned());
    }

    Ok(current)
}

/// Returns `true` if `word` is a standard uppercase/lowercase Roman numeral (I..MMMCMXCIX).
pub fn is_roman_numeral(word: &str) -> bool {
    if word.is_empty() || word.len() > 15 {
        return false;
    }
    let upper = word.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    if !bytes
        .iter()
        .all(|b| matches!(b, b'I' | b'V' | b'X' | b'L' | b'C' | b'D' | b'M'))
    {
        return false;
    }

    // Validate canonical Roman numeral grammar (M{0,3}(CM|CD|D?C{0,3})(XC|XL|L?X{0,3})(IX|IV|V?I{0,3}))
    let mut idx = 0usize;
    let consume = |idx: &mut usize, pat: &[u8]| -> bool {
        if bytes[*idx..].starts_with(pat) {
            *idx += pat.len();
            true
        } else {
            false
        }
    };

    for _ in 0..3 {
        if !consume(&mut idx, b"M") {
            break;
        }
    }
    if !consume(&mut idx, b"CM") && !consume(&mut idx, b"CD") {
        let _ = consume(&mut idx, b"D");
        for _ in 0..3 {
            if !consume(&mut idx, b"C") {
                break;
            }
        }
    }
    if !consume(&mut idx, b"XC") && !consume(&mut idx, b"XL") {
        let _ = consume(&mut idx, b"L");
        for _ in 0..3 {
            if !consume(&mut idx, b"X") {
                break;
            }
        }
    }
    if !consume(&mut idx, b"IX") && !consume(&mut idx, b"IV") {
        let _ = consume(&mut idx, b"V");
        for _ in 0..3 {
            if !consume(&mut idx, b"I") {
                break;
            }
        }
    }

    idx == bytes.len()
}

/// Replaces filesystem-unsafe characters in a single filename component (not a full path).
pub fn sanitize_filename(name: &str, replacement: char) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        let unsafe_char = matches!(
            ch,
            '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\0'
        ) || ch.is_control();
        if unsafe_char {
            out.push(replacement);
        } else {
            out.push(ch);
        }
    }
    out.trim_end_matches([' ', '.']).to_owned()
}

fn apply_find_replace(input: &str, rule: &FindReplaceRule) -> Result<String, CoreError> {
    if rule.use_regex {
        let regex = RegexBuilder::new(&rule.pattern)
            .case_insensitive(!rule.case_sensitive)
            .build()
            .map_err(|source| CoreError::InvalidRegex {
                pattern: rule.pattern.clone(),
                source,
            })?;
        Ok(regex
            .replace_all(input, rule.replacement.as_str())
            .into_owned())
    } else if rule.case_sensitive {
        Ok(input.replace(&rule.pattern, &rule.replacement))
    } else {
        let escaped = regex::escape(&rule.pattern);
        let regex = RegexBuilder::new(&escaped)
            .case_insensitive(true)
            .build()
            .map_err(|source| CoreError::InvalidRegex {
                pattern: rule.pattern.clone(),
                source,
            })?;
        Ok(regex
            .replace_all(input, regex::NoExpand(&rule.replacement))
            .into_owned())
    }
}

fn collapse_whitespace(input: &str) -> String {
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

fn insert_spaces_before_capitals(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev: Option<char> = None;
    for ch in input.chars() {
        if let Some(p) = prev
            && ch.is_uppercase()
            && p.is_lowercase()
        {
            out.push(' ');
        }
        out.push(ch);
        prev = Some(ch);
    }
    out
}

fn to_sentence_case(input: &str) -> String {
    let lower = input.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut seen_alpha = false;

    for ch in lower.chars() {
        if !seen_alpha && ch.is_alphabetic() {
            out.extend(ch.to_uppercase());
            seen_alpha = true;
        } else {
            out.push(ch);
        }
    }

    out
}

fn to_title_case(
    input: &str,
    uppercase_prepositions: bool,
    preserve_roman_numerals: bool,
) -> String {
    let mut tokens: Vec<&str> = Vec::new();
    let mut start = 0usize;
    let mut in_ws = false;

    for (idx, ch) in input.char_indices() {
        let ch_ws = ch.is_whitespace();
        if idx == 0 {
            in_ws = ch_ws;
        } else if ch_ws != in_ws {
            tokens.push(&input[start..idx]);
            start = idx;
            in_ws = ch_ws;
        }
    }
    if start < input.len() {
        tokens.push(&input[start..]);
    }

    let word_indices: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.chars().all(char::is_whitespace))
        .map(|(i, _)| i)
        .collect();
    let first_word_idx = word_indices.first().copied();
    let last_word_idx = word_indices.last().copied();

    let mut out = String::with_capacity(input.len());
    for (idx, token) in tokens.iter().enumerate() {
        if token.chars().all(char::is_whitespace) {
            out.push_str(token);
            continue;
        }

        let is_edge = Some(idx) == first_word_idx || Some(idx) == last_word_idx;
        let lower = token.to_lowercase();
        let core = lower.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '"' | '\''));

        if preserve_roman_numerals && is_roman_numeral(core) && core != "i" {
            out.push_str(&token.to_uppercase());
        } else if !uppercase_prepositions && !is_edge && TITLE_CASE_EXEMPT_WORDS.contains(&core) {
            out.push_str(&lower);
        } else {
            out.push_str(&capitalize_word(&lower));
        }
    }

    out
}

fn capitalize_word(lower_word: &str) -> String {
    let mut out = String::with_capacity(lower_word.len());
    let mut capitalize_next = true;

    for ch in lower_word.chars() {
        if capitalize_next && ch.is_alphabetic() {
            out.extend(ch.to_uppercase());
            capitalize_next = false;
        } else {
            out.push(ch);
            if matches!(ch, '(' | '[' | '{' | '"' | '-' | ':' | '/') {
                capitalize_next = true;
            } else if ch.is_alphanumeric() {
                capitalize_next = false;
            }
        }
    }

    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn title_case_handles_exempt_words_roman_numerals_and_unicode() {
        let opts = TextTransformOptions {
            case_mode: CaseMode::TitleCase {
                uppercase_prepositions: false,
                preserve_roman_numerals: true,
            },
            ..TextTransformOptions::default()
        };

        assert_eq!(
            apply_text_transform("symphony no. iv in e minor", &opts).expect("transform"),
            "Symphony No. IV in E Minor"
        );
        assert_eq!(
            apply_text_transform("the lord of the rings (part ii)", &opts).expect("transform"),
            "The Lord of the Rings (Part II)"
        );
        // Multibyte UTF-8 where uppercase expands byte length (ß -> SS)
        assert_eq!(
            apply_text_transform("straße", &opts).expect("transform"),
            "Straße"
        );
        let upper_opts = TextTransformOptions {
            case_mode: CaseMode::Uppercase,
            ..TextTransformOptions::default()
        };
        assert_eq!(
            apply_text_transform("straße", &upper_opts).expect("transform"),
            "STRASSE"
        );
    }

    #[test]
    fn whitespace_and_regex_find_replace() {
        let opts = TextTransformOptions {
            find_replace: Some(FindReplaceRule {
                pattern: r"\s*\[remastered\]".to_owned(),
                replacement: " (Remastered)".to_owned(),
                use_regex: true,
                case_sensitive: false,
            }),
            whitespace_mode: WhitespaceMode::UnderscoresToSpaces,
            trim: true,
            ..TextTransformOptions::default()
        };

        assert_eq!(
            apply_text_transform("  01_Northern%20Lights [REMASTERED]  ", &opts)
                .expect("transform"),
            "01 Northern Lights (Remastered)"
        );
    }

    #[test]
    fn roman_numeral_validation() {
        assert!(is_roman_numeral("IV"));
        assert!(is_roman_numeral("xiv"));
        assert!(is_roman_numeral("MCMXCIX"));
        assert!(!is_roman_numeral("IIII"));
        assert!(!is_roman_numeral("VV"));
        assert!(!is_roman_numeral(""));
    }

    #[test]
    fn sanitize_filename_replaces_illegal_chars() {
        assert_eq!(
            sanitize_filename("AC/DC: Back*In?Black.", '_'),
            "AC_DC_ Back_In_Black"
        );
    }

    proptest! {
        #[test]
        fn sanitize_filename_never_contains_separators_or_nul(input in ".*") {
            let clean = sanitize_filename(&input, '_');
            prop_assert!(!clean.contains('/'));
            prop_assert!(!clean.contains('\\'));
            prop_assert!(!clean.contains('\0'));
            prop_assert!(!clean.ends_with('.'));
            prop_assert!(!clean.ends_with(' '));
        }

        #[test]
        fn title_case_never_panics_on_arbitrary_utf8(input in ".*") {
            let opts = TextTransformOptions {
                case_mode: CaseMode::TitleCase {
                    uppercase_prepositions: false,
                    preserve_roman_numerals: true,
                },
                whitespace_mode: WhitespaceMode::CollapseSpaces,
                insert_space_before_capitals: true,
                trim: true,
                find_replace: None,
            };
            let res = apply_text_transform(&input, &opts);
            prop_assert!(res.is_ok());
        }
    }
}
