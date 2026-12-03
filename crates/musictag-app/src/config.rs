//! Application configuration model and cross-platform TOML persistence.

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use musictag_core::{CaseMode, CoreError, WhitespaceMode, WriteOptions};
use musictag_filesystem::{DEFAULT_RENAME_PATTERNS, DEFAULT_TAG_PATTERNS, RenderOptions};
use serde::{Deserialize, Serialize};

use crate::batch::{BatchFieldPatch, TextTargetField};

/// Reusable named tagging preset persisted in TOML configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaggingPreset {
    /// Human-readable preset name (e.g., `"Electronic Compilation"`).
    pub name: String,
    /// Shared field patch applied when running the preset.
    pub patch: BatchFieldPatch,
    /// Optional fill-from-filename pattern associated with this preset.
    pub tag_pattern: Option<String>,
    /// Optional rename-from-tags template associated with this preset.
    pub rename_pattern: Option<String>,
}

/// Maximum number of recently opened directories retained in configuration.
pub const MAX_RECENT_DIRECTORIES: usize = 15;

/// User-selectable application visual theme.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThemeMode {
    /// Follow host operating system color theme (Ubuntu / GNOME / Windows / macOS).
    #[default]
    System,
    /// Ubuntu Yaru dark theme.
    Dark,
    /// Ubuntu Yaru light theme.
    Light,
}

/// Configuration for **Fill Tag from Filename** operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FillTagConfig {
    /// Overwrite existing non-empty tag fields when filling from filenames.
    pub overwrite_existing: bool,
    /// Whitespace normalization applied to extracted tag tokens.
    pub whitespace_mode: WhitespaceMode,
    /// Trim leading and trailing whitespace on extracted values.
    pub trim_whitespace: bool,
}

impl Default for FillTagConfig {
    fn default() -> Self {
        Self {
            overwrite_existing: true,
            whitespace_mode: WhitespaceMode::UnderscoresToSpaces,
            trim_whitespace: true,
        }
    }
}

/// Configuration for **Process Fields** batch text transformations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ProcessFieldsConfig {
    /// Default capitalization strategy.
    pub case_mode: CaseMode,
    /// Default whitespace transformation rule.
    pub whitespace_mode: WhitespaceMode,
    /// Insert spaces before uppercase letters (CamelCase splitting).
    pub insert_space_before_capitals: bool,
    /// Trim leading and trailing spaces.
    pub trim: bool,
    /// Process Title field.
    pub process_title: bool,
    /// Process Artist field.
    pub process_artists: bool,
    /// Process Album field.
    pub process_album: bool,
    /// Process Album Artist field.
    pub process_album_artists: bool,
    /// Process Genre field.
    pub process_genres: bool,
    /// Process Composer field.
    pub process_composers: bool,
    /// Process Comment field.
    pub process_comment: bool,
    /// Default find text/regex pattern.
    pub default_find: String,
    /// Default replacement text.
    pub default_replace: String,
    /// Interpret `default_find` as a regular expression.
    pub use_regex: bool,
    /// Match case during find & replace.
    pub case_sensitive: bool,
}

impl Default for ProcessFieldsConfig {
    fn default() -> Self {
        Self {
            case_mode: CaseMode::TitleCase {
                uppercase_prepositions: false,
                preserve_roman_numerals: true,
            },
            whitespace_mode: WhitespaceMode::Unchanged,
            insert_space_before_capitals: false,
            trim: true,
            process_title: true,
            process_artists: true,
            process_album: true,
            process_album_artists: true,
            process_genres: false,
            process_composers: false,
            process_comment: false,
            default_find: String::new(),
            default_replace: String::new(),
            use_regex: false,
            case_sensitive: false,
        }
    }
}

impl ProcessFieldsConfig {
    /// Returns the enabled [`TextTargetField`]s selected for batch text processing.
    pub fn target_fields(&self) -> Vec<TextTargetField> {
        let mut fields = Vec::with_capacity(7);
        if self.process_title {
            fields.push(TextTargetField::Title);
        }
        if self.process_artists {
            fields.push(TextTargetField::Artists);
        }
        if self.process_album {
            fields.push(TextTargetField::Album);
        }
        if self.process_album_artists {
            fields.push(TextTargetField::AlbumArtists);
        }
        if self.process_genres {
            fields.push(TextTargetField::Genres);
        }
        if self.process_composers {
            fields.push(TextTargetField::Composers);
        }
        if self.process_comment {
            fields.push(TextTargetField::Comment);
        }
        fields
    }
}

/// Configuration for embedded album artwork handling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtworkConfig {
    /// Automatically infer cover type (`Front`, `Back`, `Media`) from image filename.
    pub auto_detect_type_from_filename: bool,
    /// Optional maximum pixel dimension (`None` keeps original resolution).
    pub max_dimension_px: Option<u32>,
    /// JPEG compression quality (`1..=100`) when converting/resizing to JPEG.
    pub jpeg_quality: u8,
}

impl Default for ArtworkConfig {
    fn default() -> Self {
        Self {
            auto_detect_type_from_filename: true,
            max_dimension_px: None,
            jpeg_quality: 90,
        }
    }
}

/// Default Shazam audio recognition endpoint (`https://shazam-api.com/api/v2/recognize`).
pub const DEFAULT_SHAZAM_ENDPOINT: &str = "https://shazam-api.com/api/v2/recognize";

/// Configuration for optional online metadata providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ProviderConfig {
    /// Optional contact email or URL included in the MusicBrainz `User-Agent` header.
    pub musicbrainz_contact: String,
    /// Optional AcoustID API key for fingerprint lookups.
    pub acoustid_api_key: String,
    /// Optional Shazam API key (`https://shazam-api.com/`) for audio recognition.
    pub shazam_api_key: String,
    /// Shazam recognition API endpoint URL (defaults to `https://shazam-api.com/api/v2/recognize`).
    pub shazam_endpoint: String,
    /// Automatically download and embed cover artwork when Shazam returns one.
    pub shazam_fetch_artwork: bool,
    /// Overwrite existing non-empty tag fields with Shazam recognition results.
    pub shazam_overwrite_existing: bool,
    /// Automatically run Shazam on tracks with missing core tags after opening/scanning a folder.
    pub shazam_auto_discover: bool,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            musicbrainz_contact: String::new(),
            acoustid_api_key: String::new(),
            shazam_api_key: String::new(),
            shazam_endpoint: DEFAULT_SHAZAM_ENDPOINT.to_owned(),
            shazam_fetch_artwork: true,
            shazam_overwrite_existing: false,
            shazam_auto_discover: false,
        }
    }
}

/// Performance & network-share scanning options (SMB/NFS/NAS optimization).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct ScanPerformanceConfig {
    /// Persist incremental `(path, size, mtime)` metadata cache in local SSD SQLite (WAL).
    pub enable_local_cache: bool,
    /// Defer embedded cover art loading until a track is selected or saved (always auto-enabled on SMB/NFS).
    pub lazy_cover_art: bool,
    /// Automatically detect SMB/NFS/GVFS/FUSE network mounts and apply 128 KiB buffered reads + bounded concurrency.
    pub auto_tune_network_shares: bool,
    /// Optional explicit worker thread cap (`None` = automatic).
    pub max_scan_concurrency: Option<usize>,
}

impl Default for ScanPerformanceConfig {
    fn default() -> Self {
        Self {
            enable_local_cache: true,
            lazy_cover_art: false,
            auto_tune_network_shares: true,
            max_scan_concurrency: None,
        }
    }
}

/// Persistent user configuration serialized as TOML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct AppConfig {
    /// UI theme preference.
    pub theme: ThemeMode,
    /// Optional default directory loaded at startup.
    pub default_directory: Option<PathBuf>,
    /// Most-recently-opened directories (newest first).
    pub recent_directories: Vec<PathBuf>,
    /// Traverse subdirectories recursively when opening a folder.
    pub scan_recursive: bool,
    /// Include hidden files and folders during directory scans.
    pub show_hidden: bool,
    /// Follow symbolic links during directory traversal.
    pub follow_symlinks: bool,
    /// Prompt before closing or switching folders when unsaved edits exist.
    pub confirm_unsaved_on_exit: bool,
    /// Starting track number for sequential auto-numbering.
    pub auto_number_start: u32,
    /// Populate total track count during auto-numbering.
    pub auto_number_set_total: bool,
    /// Reset track numbering sequence per directory.
    pub auto_number_reset_per_folder: bool,
    /// Metadata write options (ID3v2 version, ID3v1, unknown preservation, mtime).
    pub write_options: WriteOptions,
    /// Filename rendering options (padding widths, sanitization, extension casing).
    pub render_options: RenderOptions,
    /// Fill-tag-from-filename options.
    pub fill_tag: FillTagConfig,
    /// Batch process-fields options.
    pub process_fields: ProcessFieldsConfig,
    /// Embedded artwork options.
    pub artwork: ArtworkConfig,
    /// Network-share & local SQLite scan performance options.
    pub scan_perf: ScanPerformanceConfig,
    /// Optional online metadata provider settings.
    pub providers: ProviderConfig,
    /// Saved tag-from-filename pattern presets.
    pub tag_patterns: Vec<String>,
    /// Saved filename-from-tag rename template presets.
    pub rename_patterns: Vec<String>,
    /// Saved reusable tagging presets.
    pub presets: Vec<TaggingPreset>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            default_directory: None,
            recent_directories: Vec::new(),
            scan_recursive: true,
            show_hidden: false,
            follow_symlinks: false,
            confirm_unsaved_on_exit: true,
            auto_number_start: 1,
            auto_number_set_total: true,
            auto_number_reset_per_folder: true,
            write_options: WriteOptions::default(),
            render_options: RenderOptions::default(),
            fill_tag: FillTagConfig::default(),
            process_fields: ProcessFieldsConfig::default(),
            artwork: ArtworkConfig::default(),
            scan_perf: ScanPerformanceConfig::default(),
            providers: ProviderConfig::default(),
            tag_patterns: DEFAULT_TAG_PATTERNS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            rename_patterns: DEFAULT_RENAME_PATTERNS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            presets: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Records `dir` at the front of `recent_directories`, deduplicating and capping length.
    pub fn record_recent_directory(&mut self, dir: PathBuf) {
        self.recent_directories.retain(|p| p != &dir);
        self.recent_directories.insert(0, dir);
        self.recent_directories.truncate(MAX_RECENT_DIRECTORIES);
    }
}

/// Loads and atomically saves [`AppConfig`] to a TOML file.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    config_path: PathBuf,
}

impl ConfigStore {
    /// Creates a store targeting a specific TOML file path (useful for tests or portable mode).
    pub const fn with_path(config_path: PathBuf) -> Self {
        Self { config_path }
    }

    /// Creates a store targeting the platform-native configuration directory
    /// (`$XDG_CONFIG_HOME/musictag/config.toml` on Linux).
    pub fn platform_default() -> Option<Self> {
        let dirs = ProjectDirs::from("dev", "MusicTag", "MusicTag")?;
        Some(Self {
            config_path: dirs.config_dir().join("config.toml"),
        })
    }

    /// Returns the backing configuration file path.
    pub fn path(&self) -> &Path {
        &self.config_path
    }

    /// Loads configuration from disk, returning [`AppConfig::default`] if the file does not exist.
    pub fn load(&self) -> Result<AppConfig, CoreError> {
        if !self.config_path.exists() {
            return Ok(AppConfig::default());
        }
        let raw = fs::read_to_string(&self.config_path).map_err(|err| CoreError::Filesystem {
            path: self.config_path.clone(),
            message: format!("failed to read configuration file: {err}"),
        })?;
        toml::from_str(&raw).map_err(|err| CoreError::Filesystem {
            path: self.config_path.clone(),
            message: format!("failed to parse TOML configuration: {err}"),
        })
    }

    /// Serializes `config` to TOML and saves it atomically via a sibling temporary file.
    pub fn save(&self, config: &AppConfig) -> Result<(), CoreError> {
        let parent = self
            .config_path
            .parent()
            .ok_or_else(|| CoreError::Filesystem {
                path: self.config_path.clone(),
                message: "configuration path has no parent directory".to_owned(),
            })?;
        fs::create_dir_all(parent).map_err(|err| CoreError::Filesystem {
            path: parent.to_path_buf(),
            message: format!("failed to create config directory: {err}"),
        })?;

        let serialized = toml::to_string_pretty(config).map_err(|err| CoreError::Filesystem {
            path: self.config_path.clone(),
            message: format!("failed to serialize configuration to TOML: {err}"),
        })?;

        let tmp_path = parent.join(format!(".config.toml.tmp-{}", std::process::id()));
        fs::write(&tmp_path, serialized).map_err(|err| CoreError::Filesystem {
            path: tmp_path.clone(),
            message: format!("failed to write temporary config file: {err}"),
        })?;
        fs::rename(&tmp_path, &self.config_path).map_err(|err| CoreError::Filesystem {
            path: self.config_path.clone(),
            message: format!("failed to atomically replace config file: {err}"),
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn config_round_trip_and_recent_directories() {
        let dir = tempdir().expect("tempdir");
        let store = ConfigStore::with_path(dir.path().join("config.toml"));
        assert_eq!(store.load().expect("default load"), AppConfig::default());

        let mut cfg = AppConfig {
            theme: ThemeMode::Light,
            scan_recursive: false,
            ..AppConfig::default()
        };
        for i in 0..20 {
            cfg.record_recent_directory(PathBuf::from(format!("/music/folder_{i}")));
        }
        cfg.record_recent_directory(PathBuf::from("/music/folder_5"));
        assert_eq!(cfg.recent_directories.len(), MAX_RECENT_DIRECTORIES);
        assert_eq!(cfg.recent_directories[0], PathBuf::from("/music/folder_5"));
        cfg.providers.shazam_api_key = "shazam-demo-token".to_owned();
        cfg.providers.shazam_overwrite_existing = true;

        store.save(&cfg).expect("save toml");
        let reloaded = store.load().expect("reload toml");
        assert_eq!(reloaded, cfg);
        assert_eq!(reloaded.providers.shazam_api_key, "shazam-demo-token");
        assert!(reloaded.providers.shazam_overwrite_existing);
    }
}
