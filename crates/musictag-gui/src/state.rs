//! Elm application state and message handler for MusicTag's desktop GUI.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use iced::widget::image::Handle as ImageHandle;
use iced::{Subscription, Task, Theme, clipboard, event, keyboard, mouse, window};
use musictag_app::filesystem::{
    CancellationFlag, LocalFileSystem, PatternTemplate, ScanBatch, ScanOptions,
    detect_storage_profile, scan_directory_streaming,
};
use musictag_app::metadata::{
    LoftyMetadataEngine, extract_artwork_to_path, load_artwork_from_path,
};
use musictag_app::{
    AppConfig, BatchFieldPatch, CachedAudioEntry, ConfigStore, FieldUpdate, LibraryCache,
    LibraryFilter, MusicTagApp, SortDirection, SortField, TextTargetField, ThemeMode,
};
use musictag_core::{
    AudioFile, CaseMode, DiskSnapshot, FileId, MetadataReader, MetadataWriter, ReleaseDate,
    TagCleanupOptions, TextTransformOptions, TrackMetadata, WhitespaceMode, WriteOptions,
    clean_track_metadata,
};
use musictag_providers::{
    FreeLookupClient, FreeLookupResult, ShazamClient, ShazamMatch, ShazamRecognition,
    TrackLookupMatch, TrackLookupQuery, apply_lookup_to_metadata, apply_shazam_to_metadata,
    is_fatal_account_error,
};
use rayon::prelude::*;

use crate::message::{
    ActiveModal, EditorField, Message, SaveFileOutcome, SettingsTab, ToolsTab, TopMenu,
};
use crate::player::{AudioPlayer, PlaybackSnapshot};
use crate::theme;

/// Maximum rows rendered per virtualized window slice for smooth 100k-file responsiveness.
pub const ROWS_PER_PAGE: usize = 200;

/// Lock-free cursor & window dimension trackers updated on pointer movement without triggering
/// Iced `view()` re-renders on every mouse move.
static LAST_CURSOR_X: AtomicU32 = AtomicU32::new(0);
static LAST_CURSOR_Y: AtomicU32 = AtomicU32::new(0);
static LAST_WIN_W: AtomicU32 = AtomicU32::new(1280_f32.to_bits());
static LAST_WIN_H: AtomicU32 = AtomicU32::new(820_f32.to_bits());

/// Floating right-click context menu state anchored to a track row click position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowContextMenu {
    /// Track row that was right-clicked.
    pub file_id: FileId,
    /// Clamped horizontal offset in logical pixels.
    pub x: f32,
    /// Clamped vertical offset in logical pixels.
    pub y: f32,
}

/// Live form draft for the right-hand Tag Editor panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorDraft {
    /// Track title text.
    pub title: String,
    /// Semicolon-separated artists.
    pub artists: String,
    /// Album title text.
    pub album: String,
    /// Semicolon-separated album artists.
    pub album_artists: String,
    /// Semicolon-separated genres.
    pub genres: String,
    /// Track number text.
    pub track_number: String,
    /// Total tracks text.
    pub track_total: String,
    /// Disc number text.
    pub disc_number: String,
    /// Total discs text.
    pub disc_total: String,
    /// Release date string (`YYYY`, `YYYY-MM`, `YYYY-MM-DD`).
    pub release_date: String,
    /// Semicolon-separated composers.
    pub composers: String,
    /// Tempo BPM text.
    pub bpm: String,
    /// Publisher / label text.
    pub publisher: String,
    /// Copyright text.
    pub copyright: String,
    /// Comment text.
    pub comment: String,
    /// Lyrics text.
    pub lyrics: String,
    /// Whether any form field has been edited since loading the focused file.
    pub form_modified: bool,
}

impl EditorDraft {
    /// Populates the draft from a loaded [`AudioFile`]'s working metadata,
    /// stripping invisible leading/trailing whitespace so form cursors always start on the left.
    pub fn from_metadata(meta: &TrackMetadata) -> Self {
        let clean = |raw: &str| raw.trim().to_owned();
        let clean_opt = |opt: &Option<String>| opt.as_deref().map_or_else(String::new, clean);
        let clean_list = |items: &[String]| {
            items
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("; ")
        };
        Self {
            title: clean_opt(&meta.title),
            artists: clean_list(&meta.artists),
            album: clean_opt(&meta.album),
            album_artists: clean_list(&meta.album_artists),
            genres: clean_list(&meta.genres),
            track_number: meta
                .track
                .number
                .map_or_else(String::new, |n| n.to_string()),
            track_total: meta.track.total.map_or_else(String::new, |n| n.to_string()),
            disc_number: meta.disc.number.map_or_else(String::new, |n| n.to_string()),
            disc_total: meta.disc.total.map_or_else(String::new, |n| n.to_string()),
            release_date: meta
                .release_date
                .map_or_else(String::new, |d| d.to_string()),
            composers: clean_list(&meta.composers),
            bpm: meta.bpm.map_or_else(String::new, |b| b.to_string()),
            publisher: clean_opt(&meta.publisher),
            copyright: clean_opt(&meta.copyright),
            comment: clean_opt(&meta.comment),
            lyrics: meta
                .lyrics
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map_or_else(String::new, str::to_owned),
            form_modified: false,
        }
    }

    /// Applies draft values onto a clone of `base`, preserving artworks, MBIDs, and custom fields.
    pub fn apply_onto(&self, base: &TrackMetadata) -> Result<TrackMetadata, String> {
        let mut next = base.clone();
        next.title = opt_string(&self.title);
        next.artists = split_multi(&self.artists);
        next.album = opt_string(&self.album);
        next.album_artists = split_multi(&self.album_artists);
        next.genres = split_multi(&self.genres);
        next.composers = split_multi(&self.composers);
        next.publisher = opt_string(&self.publisher);
        next.copyright = opt_string(&self.copyright);
        next.comment = opt_string(&self.comment);
        next.lyrics = opt_string(&self.lyrics);

        next.track.number = parse_opt_u32("Track number", &self.track_number)?;
        next.track.total = parse_opt_u32("Track total", &self.track_total)?;
        next.disc.number = parse_opt_u32("Disc number", &self.disc_number)?;
        next.disc.total = parse_opt_u32("Disc total", &self.disc_total)?;

        next.bpm = match self.bpm.trim() {
            "" => None,
            raw => Some(
                raw.parse::<u16>()
                    .map_err(|_| format!("Invalid BPM '{raw}': expected an integer"))?,
            ),
        };

        next.release_date = match self.release_date.trim() {
            "" => None,
            raw => Some(ReleaseDate::parse(raw).map_err(|e| e.to_string())?),
        };

        Ok(next)
    }
}

/// Contextual online lookup / Shazam status card shown underneath the Tag Editor player
/// after the user clicks **Find Info** (free) or **Shazam** (API key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShazamCardStatus {
    /// Online lookup or Shazam recognition is currently running.
    Identifying {
        /// `true` while querying free databases (MusicBrainz -> Deezer -> iTunes); `false` for Shazam.
        is_free: bool,
        /// Total tracks queued in the active job.
        total: usize,
        /// Tracks completed so far.
        completed: usize,
    },
    /// A match was found (either via a free database or Shazam).
    Matched {
        /// File ID that matched.
        file_id: FileId,
        /// `true` when matched via a free database (MusicBrainz / Deezer / iTunes), `false` for Shazam.
        is_free: bool,
        /// Headline text (e.g. `"Matched via MusicBrainz (Free)"` or `"Shazam Match Found"`).
        headline: String,
        /// Compact match summary (e.g. `"M83 - Midnight City · Hurry Up, We're Dreaming (2011)"`).
        details: String,
        /// Subtle footnote (e.g. `"Form filled automatically - Ctrl+Z to undo"`).
        footnote: String,
    },
    /// Lookup completed without finding a matching track.
    NoMatch {
        /// File ID that was checked.
        file_id: FileId,
        /// `true` if checked via free databases (offers a one-click Try Shazam action).
        is_free: bool,
        /// Whether this no-match came from local cache (`0` API credits).
        from_cache: bool,
    },
    /// A configuration, network, or account error occurred.
    Error {
        /// Friendly user-facing error message.
        message: String,
    },
}

/// Top-level Elm state for MusicTag's desktop interface.
#[allow(clippy::struct_excessive_bools)]
pub struct MusicTagGui {
    /// Core GUI-independent application controller.
    pub app: MusicTagApp<LoftyMetadataEngine, LoftyMetadataEngine, LocalFileSystem>,
    /// Optional TOML config store for persisting user settings.
    pub config_store: Option<ConfigStore>,
    /// Optional local SSD SQLite metadata cache for fast SMB/NAS/large-library re-scans.
    pub cache: Option<LibraryCache>,
    /// Cached count of entries stored in `cache` (displayed in Settings -> Preferences).
    pub cache_entry_count: usize,
    /// Monotonic scan generation counter to discard stale batches from cancelled scans.
    pub scan_generation: u64,
    /// Cumulative non-fatal unreadable file count for the active streaming scan.
    pub scan_failed_count: usize,
    /// Total directories visited so far during the active scan.
    pub scan_dirs_visited: usize,
    /// Total candidate audio files discovered so far during the active scan.
    pub scan_discovered: usize,
    /// Total audio files processed (cached or parsed) so far during the active scan.
    pub scan_processed: usize,
    /// Total audio files served directly from the local metadata cache during the active scan.
    pub scan_cache_hits: usize,
    /// Whether filesystem traversal has finished and `scan_discovered` is the final total.
    pub scan_discovery_done: bool,
    /// Optional network filesystem badge (e.g. `"gvfs"`, `"cifs"`, `"nfs"`) for the active scan.
    pub scan_storage_badge: Option<String>,
    /// Smooth `0.0..=1.0` animation phase for the indeterminate scanning activity bar.
    pub scan_pulse_phase: f32,
    /// Whether an async Shazam recognition job is currently running.
    pub is_shazaming: bool,
    /// Monotonic Shazam job generation counter to discard stale callbacks.
    pub shazam_generation: u64,
    /// Cooperative cancellation flag for the active Shazam recognition job.
    pub shazam_cancel_flag: CancellationFlag,
    /// Total tracks queued in the active Shazam lookup job.
    pub shazam_total: usize,
    /// Tracks processed so far in the active Shazam lookup job.
    pub shazam_completed: usize,
    /// Tracks matched so far in the active Shazam lookup job.
    pub shazam_matched: usize,
    /// Tracks that errored so far in the active Shazam lookup job.
    pub shazam_failed: usize,
    /// Most recent human-readable error message from the active Shazam lookup job.
    pub shazam_last_error: Option<String>,
    /// In-memory session cache of completed Shazam lookups keyed by file path to prevent duplicate API calls.
    pub shazam_session_cache: HashMap<PathBuf, Option<ShazamRecognition>>,
    /// Whether the Shazam API key field in Settings is currently unmasked.
    pub shazam_key_visible: bool,
    /// Whether the active online lookup job is querying free databases (`true`) or Shazam (`false`).
    pub lookup_is_free: bool,
    /// Whether the active Shazam job should overwrite existing non-empty tags (always `true` for manual single-track Shazam clicks).
    pub shazam_overwrite_active: bool,
    /// Unmatched track IDs accumulated during a free lookup job, eligible for Shazam fallback in Auto-Discover.
    pub free_lookup_unmatched_ids: Vec<FileId>,
    /// Whether the active free lookup job is allowed to automatically fall back to Shazam (`false` for manual Find Info clicks).
    pub free_lookup_allow_shazam_fallback: bool,
    /// Optional inline Shazam / free-lookup status card displayed under the Tag Editor player.
    pub shazam_card: Option<ShazamCardStatus>,
    /// Last reported host OS dark-mode preference (used when `ThemeMode::System` is active).
    pub system_dark_mode: bool,
    /// Effective active dark/light mode flag.
    pub dark_mode: bool,
    /// Active search/filter criteria.
    pub filter: LibraryFilter,
    /// Active sort column.
    pub sort_field: SortField,
    /// Active sort direction.
    pub sort_direction: SortDirection,
    /// Cached ordered visible file IDs matching `filter` and sort.
    pub visible_ids: Vec<FileId>,
    /// Cached top-level subfolders `(name, full_path, count)` inside the currently open library.
    pub sidebar_subfolders: Vec<(String, PathBuf, usize)>,
    /// Cached distinct artist names for instant O(1) sidebar rendering on 100k-file libraries.
    pub sidebar_artists: Vec<String>,
    /// Standard OS quick-access folders (e.g. `Music`, `Downloads`) detected at startup.
    pub os_places: Vec<(String, PathBuf)>,
    /// Current virtualized window page index (each page displays up to `ROWS_PER_PAGE`).
    pub current_page: usize,
    /// Selected file IDs (supports single & multi-file batch editing).
    pub selected_ids: BTreeSet<FileId>,
    /// Currently focused file ID displayed in the right-hand Tag Editor.
    pub focused_id: Option<FileId>,
    /// Anchor file ID for contiguous `Shift+Click` and `Shift+Arrow` range selection.
    pub selection_anchor: Option<FileId>,
    /// Active keyboard modifier keys (`Shift`, `Ctrl`, `Alt`) tracked for mouse multi-select.
    pub active_modifiers: keyboard::Modifiers,
    /// Active right-click context menu overlay on the track table, if open.
    pub context_menu: Option<RowContextMenu>,
    /// Internal copied tag snapshot for Right-Click -> Copy / Paste Tags across tracks.
    pub copied_tags: Option<TrackMetadata>,
    /// Live Tag Editor form draft.
    pub editor: EditorDraft,
    /// Cached Iced image handle for the focused file's primary artwork.
    pub artwork_handle: Option<ImageHandle>,
    /// Cached Iced image handle for the MusicTag application icon (used in About dialog).
    pub app_icon_handle: ImageHandle,
    /// Lazy native audio preview player (`rodio` + `symphonia` on background thread).
    pub player: AudioPlayer,
    /// Latest audio preview playback state snapshot for rendering the preview controls.
    pub playback: PlaybackSnapshot,
    /// Whether an async background save job is currently writing modified files to disk.
    pub is_saving: bool,
    /// Monotonic generation counter to discard stale batches from cancelled saves.
    pub save_generation: u64,
    /// Cooperative cancellation flag for the active background save job.
    pub save_cancel_flag: CancellationFlag,
    /// Total dirty files queued in the active save job.
    pub save_total: usize,
    /// Files processed so far in the active save job.
    pub save_processed: usize,
    /// Files written successfully so far in the active save job.
    pub save_succeeded: usize,
    /// Files that failed to write so far in the active save job.
    pub save_failed: usize,
    /// First user-facing write error encountered during the active save job.
    pub save_first_error: Option<String>,
    /// File IDs with staged filename renames to commit once tag writes finish.
    pub save_rename_ids: Vec<FileId>,
    /// Whether a parallel background Bulk Tag Cleanup job is currently running.
    pub is_cleaning: bool,
    /// Monotonic generation counter for background tag cleanup jobs.
    pub cleanup_generation: u64,
    /// Total files being scanned by the active background tag cleanup job.
    pub cleanup_total: usize,
    /// Cached count of dirty/unsaved files for O(1) per-frame toolbar/sidebar/status rendering.
    pub cached_dirty_count: usize,
    /// Cached count of tracks missing Title, Artist, or Album for O(1) per-frame rendering.
    pub cached_missing_count: usize,
    /// Whether an async directory scan is currently running.
    pub is_scanning: bool,
    /// Cooperative cancellation flag for the active scan.
    pub cancel_flag: CancellationFlag,
    /// Active top-level dropdown menu.
    pub open_menu: TopMenu,
    /// Active modal overlay.
    pub active_modal: ActiveModal,
    /// Active tab inside the Tools modal.
    pub tools_tab: ToolsTab,
    /// Active category tab inside the Settings modal.
    pub settings_tab: SettingsTab,
    /// Tag-from-filename pattern draft.
    pub tag_pattern: String,
    /// Overwrite existing fields when filling tags from filenames.
    pub fill_overwrite: bool,
    /// Filename-from-tag template draft.
    pub rename_pattern: String,
    /// Case transformation mode in Process Text tab.
    pub process_case: CaseMode,
    /// Whitespace transformation mode in Process Text tab.
    pub process_whitespace: WhitespaceMode,
    /// Find pattern in Process Text tab.
    pub find_pattern: String,
    /// Replacement string in Process Text tab.
    pub replace_pattern: String,
    /// Use regex flag in Process Text tab.
    pub find_use_regex: bool,
    /// Bulk tag cleanup options in Clean Up Tags tab.
    pub cleanup_options: TagCleanupOptions,
    /// Whether Clean Up Tags runs across the entire loaded library (`true`) or selection (`false`).
    pub cleanup_entire_library: bool,
    /// Text draft for default startup directory in Settings -> Preferences.
    pub default_dir_input: String,
    /// Text draft for auto-number start index in Settings -> Tag Settings.
    pub auto_number_start_input: String,
    /// Draft input for adding a new saved tag pattern preset.
    pub new_tag_pattern_draft: String,
    /// Draft input for adding a new saved rename template preset.
    pub new_rename_pattern_draft: String,
    /// Status bar message text.
    pub status_message: String,
    /// Optional error banner message.
    pub last_error: Option<String>,
    /// Currently scanned target path (while `is_scanning == true`).
    pub pending_scan_root: Option<PathBuf>,
    /// Target directory/network share currently waiting to connect or mount (auto-retried every 2s).
    pub disconnected_root: Option<PathBuf>,
}

impl MusicTagGui {
    /// Boots the desktop GUI state and loads persisted TOML configuration if available.
    pub fn boot() -> (Self, Task<Message>) {
        let config_store = ConfigStore::platform_default();
        let config = config_store
            .as_ref()
            .and_then(|store| store.load().ok())
            .unwrap_or_default();

        let mut gui = Self::with_config(config, config_store);
        if let Ok(cache) = LibraryCache::open_default() {
            gui.cache_entry_count = cache.entry_count().unwrap_or(0);
            gui.cache = Some(cache);
        }
        let theme_task = iced::system::theme().map(Message::SystemThemeDetected);
        let dir_task = match gui.app.config().default_directory.clone() {
            Some(dir) if dir.is_dir() => Task::done(Message::OpenRecentFolder(dir)),
            Some(dir) => {
                gui.status_message = friendly_disconnected_message(&dir);
                gui.disconnected_root = Some(dir);
                Task::none()
            }
            None => Task::none(),
        };

        (gui, Task::batch([theme_task, dir_task]))
    }

    /// Constructs a [`MusicTagGui`] with explicit config and store (used by tests & `boot`).
    #[allow(clippy::too_many_lines)]
    pub fn with_config(config: AppConfig, config_store: Option<ConfigStore>) -> Self {
        let system_dark_mode = true;
        let dark_mode = match config.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => system_dark_mode,
        };
        let tag_pattern = config
            .tag_patterns
            .first()
            .cloned()
            .unwrap_or_else(|| "%a/%b/%n - %t".to_owned());
        let rename_pattern = config
            .rename_patterns
            .first()
            .cloned()
            .unwrap_or_else(|| "{track} - {title}".to_owned());

        let fill_overwrite = config.fill_tag.overwrite_existing;
        let process_case = config.process_fields.case_mode;
        let process_whitespace = config.process_fields.whitespace_mode;
        let find_pattern = config.process_fields.default_find.clone();
        let replace_pattern = config.process_fields.default_replace.clone();
        let find_use_regex = config.process_fields.use_regex;
        let default_dir_input = config
            .default_directory
            .as_ref()
            .map_or_else(String::new, |p| p.display().to_string());
        let auto_number_start_input = config.auto_number_start.to_string();

        let engine = LoftyMetadataEngine::new();
        let app = MusicTagApp::new(engine, engine, LocalFileSystem::new(), config);

        Self {
            app,
            config_store,
            cache: None,
            cache_entry_count: 0,
            scan_generation: 0,
            scan_failed_count: 0,
            scan_dirs_visited: 0,
            scan_discovered: 0,
            scan_processed: 0,
            scan_cache_hits: 0,
            scan_discovery_done: false,
            scan_storage_badge: None,
            scan_pulse_phase: 0.0,
            is_shazaming: false,
            shazam_generation: 0,
            shazam_cancel_flag: CancellationFlag::new(),
            shazam_total: 0,
            shazam_completed: 0,
            shazam_matched: 0,
            shazam_failed: 0,
            shazam_last_error: None,
            shazam_session_cache: HashMap::new(),
            shazam_key_visible: false,
            lookup_is_free: false,
            shazam_overwrite_active: false,
            free_lookup_unmatched_ids: Vec::new(),
            free_lookup_allow_shazam_fallback: false,
            shazam_card: None,
            system_dark_mode,
            dark_mode,
            filter: LibraryFilter::default(),
            sort_field: SortField::Filename,
            sort_direction: SortDirection::Ascending,
            visible_ids: Vec::new(),
            sidebar_subfolders: Vec::new(),
            sidebar_artists: Vec::new(),
            os_places: detect_os_places(),
            current_page: 0,
            selected_ids: BTreeSet::new(),
            focused_id: None,
            selection_anchor: None,
            active_modifiers: keyboard::Modifiers::empty(),
            context_menu: None,
            copied_tags: None,
            editor: EditorDraft::default(),
            artwork_handle: None,
            app_icon_handle: ImageHandle::from_bytes(crate::icons::APP_ICON_PNG_BYTES.to_vec()),
            player: AudioPlayer::new(),
            playback: PlaybackSnapshot::default(),
            is_saving: false,
            save_generation: 0,
            save_cancel_flag: CancellationFlag::new(),
            save_total: 0,
            save_processed: 0,
            save_succeeded: 0,
            save_failed: 0,
            save_first_error: None,
            save_rename_ids: Vec::new(),
            is_cleaning: false,
            cleanup_generation: 0,
            cleanup_total: 0,
            cached_dirty_count: 0,
            cached_missing_count: 0,
            is_scanning: false,
            cancel_flag: CancellationFlag::new(),
            open_menu: TopMenu::None,
            active_modal: ActiveModal::None,
            tools_tab: ToolsTab::FillFromFilename,
            settings_tab: SettingsTab::Preferences,
            tag_pattern,
            fill_overwrite,
            rename_pattern,
            process_case,
            process_whitespace,
            find_pattern,
            replace_pattern,
            find_use_regex,
            cleanup_options: TagCleanupOptions::default(),
            cleanup_entire_library: true,
            default_dir_input,
            auto_number_start_input,
            new_tag_pattern_draft: String::new(),
            new_rename_pattern_draft: String::new(),
            status_message: "Ready - Open a music folder to begin".to_owned(),
            last_error: None,
            pending_scan_root: None,
            disconnected_root: None,
        }
    }

    /// Application window title displayed in the top OS title bar.
    #[allow(clippy::unused_self)]
    pub fn title(&self) -> String {
        "MusicTag".to_owned()
    }

    /// Active Iced theme.
    pub fn theme(&self) -> Theme {
        theme::build_theme(self.dark_mode)
    }

    /// Subscribes to global keyboard shortcuts, drag-and-drop, OS theme changes, and active scan ticks.
    pub fn subscription(&self) -> Subscription<Message> {
        let window_and_keys = event::listen_with(|evt, status, _win_id| match evt {
            event::Event::Window(window::Event::FileDropped(path)) => {
                Some(Message::FileDropped(path))
            }
            event::Event::Window(window::Event::Resized(size)) => {
                LAST_WIN_W.store(size.width.to_bits(), Ordering::Relaxed);
                LAST_WIN_H.store(size.height.to_bits(), Ordering::Relaxed);
                None
            }
            event::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                LAST_CURSOR_X.store(position.x.to_bits(), Ordering::Relaxed);
                LAST_CURSOR_Y.store(position.y.to_bits(), Ordering::Relaxed);
                None
            }
            event::Event::Keyboard(keyboard::Event::ModifiersChanged(mods)) => {
                Some(Message::ModifiersChanged(mods))
            }
            event::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                map_keyboard_shortcut(&key, modifiers, status)
            }
            _ => None,
        });
        let system_theme = iced::system::theme_changes().map(Message::SystemThemeDetected);
        let mut subs = vec![window_and_keys, system_theme];
        if self.is_scanning || self.is_shazaming || self.is_saving || self.is_cleaning {
            subs.push(
                iced::time::every(Duration::from_millis(75)).map(|_| Message::ScanActivityTick),
            );
        }
        if self.playback.needs_ticks() {
            subs.push(iced::time::every(Duration::from_millis(200)).map(|_| Message::PlaybackTick));
        }
        if self.disconnected_root.is_some() && !self.is_scanning {
            subs.push(
                iced::time::every(Duration::from_secs(2)).map(|_| Message::CheckShareConnection),
            );
        }
        Subscription::batch(subs)
    }

    /// Main Elm message dispatcher.
    #[allow(clippy::too_many_lines)]
    pub fn update(&mut self, message: Message) -> Task<Message> {
        if matches!(message, Message::ScanActivityTick) {
            if self.is_scanning || self.is_shazaming || self.is_saving || self.is_cleaning {
                self.scan_pulse_phase = (self.scan_pulse_phase + 0.045) % 1.0;
            }
            return Task::none();
        }
        if matches!(message, Message::CheckShareConnection) {
            if let Some(dir) = self.disconnected_root.clone()
                && dir.is_dir()
            {
                return self.start_async_scan(dir);
            }
            return Task::none();
        }
        if matches!(message, Message::PlaybackTick) {
            let prev_err = self.playback.error.clone();
            self.playback = self.player.snapshot();
            if self.playback.error != prev_err
                && let Some(err) = self.playback.error.clone()
            {
                self.last_error = Some(err.clone());
                self.status_message = err;
            }
            return Task::none();
        }
        if let Message::ModifiersChanged(mods) = message {
            self.active_modifiers = mods;
            return Task::none();
        }
        self.last_error = None;
        if !matches!(message, Message::ToggleTopMenu(_)) {
            self.open_menu = TopMenu::None;
        }
        if !matches!(message, Message::OpenRowContextMenu(_)) {
            self.context_menu = None;
        }
        match message {
            Message::ToggleTopMenu(menu) => {
                self.open_menu = if self.open_menu == menu {
                    TopMenu::None
                } else {
                    menu
                };
                Task::none()
            }
            Message::CloseTopMenu => {
                self.open_menu = TopMenu::None;
                Task::none()
            }
            Message::OpenFolderRequested => self.handle_open_folder_dialog(),
            Message::BrowseDefaultDirRequested => self.handle_browse_default_dir_dialog(),
            Message::DefaultDirPicked(Some(dir)) => {
                self.default_dir_input = dir.display().to_string();
                self.app.config_mut().default_directory = Some(dir);
                Task::none()
            }
            Message::DefaultDirPicked(None)
            | Message::FolderPicked(None)
            | Message::ArtworkPicked(None)
            | Message::ArtworkExtractPicked(None) => Task::none(),
            Message::FolderPicked(Some(dir)) | Message::OpenRecentFolder(dir) => {
                self.start_async_scan(dir)
            }
            Message::RefreshLibrary => self.handle_refresh_library(),
            Message::ScanBatchReceived(scan_gen, batch) => self.handle_scan_batch(scan_gen, batch),
            Message::ScanFailed(scan_gen, err) => {
                if scan_gen == self.scan_generation {
                    self.is_scanning = false;
                    if let Some(root) = self.pending_scan_root.take()
                        && !root.is_dir()
                    {
                        self.status_message = friendly_disconnected_message(&root);
                        self.disconnected_root = Some(root);
                    } else {
                        let friendly = format_friendly_scan_error(&err);
                        self.last_error = Some(friendly.clone());
                        self.status_message = friendly;
                    }
                }
                Task::none()
            }
            Message::CancelScan => {
                self.cancel_flag.cancel();
                "Cancelling scan...".clone_into(&mut self.status_message);
                Task::none()
            }
            Message::ArtworkHydrated(id, result) => {
                if let Ok(artworks) = result {
                    self.app.apply_hydrated_artworks(id, artworks);
                    if self.focused_id == Some(id) {
                        self.refresh_artwork_handle();
                    }
                }
                Task::none()
            }
            Message::RowClicked(id, toggle_multi) => {
                self.commit_editor_draft_silently();
                let shift = self.active_modifiers.shift();
                let cmd = toggle_multi || self.active_modifiers.command();
                if shift {
                    self.select_range_to(id);
                } else {
                    self.select_row(id, cmd);
                }
                self.maybe_hydrate_focused_artwork()
            }
            Message::SelectDiffFile(id, close_modal) => {
                self.commit_editor_draft_silently();
                if let Some(pos) = self.visible_ids.iter().position(|&vid| vid == id) {
                    self.current_page = pos / ROWS_PER_PAGE;
                }
                self.select_row(id, false);
                if close_modal {
                    self.active_modal = ActiveModal::None;
                }
                self.maybe_hydrate_focused_artwork()
            }
            Message::MoveFocus(delta) => {
                self.commit_editor_draft_silently();
                self.move_focus(delta);
                self.maybe_hydrate_focused_artwork()
            }
            Message::ExtendSelection(delta) => {
                self.commit_editor_draft_silently();
                self.extend_selection(delta);
                self.maybe_hydrate_focused_artwork()
            }
            Message::OpenRowContextMenu(id) => {
                self.commit_editor_draft_silently();
                let hydrate = if self.selected_ids.contains(&id) {
                    self.focused_id = Some(id);
                    self.sync_editor_from_focused();
                    self.maybe_hydrate_focused_artwork()
                } else {
                    self.select_row(id, false);
                    self.maybe_hydrate_focused_artwork()
                };
                let raw_x = f32::from_bits(LAST_CURSOR_X.load(Ordering::Relaxed));
                let raw_y = f32::from_bits(LAST_CURSOR_Y.load(Ordering::Relaxed));
                let win_w = f32::from_bits(LAST_WIN_W.load(Ordering::Relaxed)).max(400.0);
                let win_h = f32::from_bits(LAST_WIN_H.load(Ordering::Relaxed)).max(400.0);
                let menu_w = 224.0_f32;
                let menu_h = 330.0_f32;
                let x = raw_x.clamp(8.0, (win_w - menu_w - 8.0).max(8.0));
                let y = raw_y.clamp(40.0, (win_h - menu_h - 32.0).max(40.0));
                self.context_menu = Some(RowContextMenu { file_id: id, x, y });
                hydrate
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
                Task::none()
            }
            Message::ContextPlayTrack(id) => {
                if self.focused_id != Some(id) {
                    self.commit_editor_draft_silently();
                    if self.selected_ids.contains(&id) {
                        self.focused_id = Some(id);
                        self.sync_editor_from_focused();
                    } else {
                        self.select_row(id, false);
                    }
                }
                self.handle_playback_toggle();
                Task::none()
            }
            Message::CopySelectedTracks => self.handle_copy_selected_tracks(),
            Message::PasteTagsToSelection => {
                self.handle_paste_tags_to_selection();
                Task::none()
            }
            Message::CopySelectedPaths => self.handle_copy_selected_paths(),
            Message::RequestDeleteSelectedFiles => {
                let ids = self.selected_or_focused_ids();
                if ids.is_empty() {
                    "Select one or more tracks to delete".clone_into(&mut self.status_message);
                } else {
                    self.active_modal = ActiveModal::ConfirmDeleteFiles;
                }
                Task::none()
            }
            Message::ConfirmDeleteSelectedFiles => {
                self.handle_delete_selected_files();
                Task::none()
            }
            Message::FileDropped(path) => self.handle_file_dropped(path),
            Message::ReplaceArtworkRequested => Self::handle_pick_artwork_dialog(),
            Message::ExtractArtworkRequested => self.handle_extract_artwork_dialog(),
            Message::FindTrackInfoFree => self.start_free_lookup(),
            Message::FreeLookupTrackCompleted(job_gen, file_id, result) => {
                self.handle_free_lookup_track_completed(job_gen, file_id, result);
                Task::none()
            }
            Message::FreeLookupJobFinished(job_gen, cancelled) => {
                self.handle_free_lookup_job_finished(job_gen, cancelled)
            }
            Message::IdentifyWithShazam => self.start_shazam_lookup(),
            Message::AutoDiscoverMissingWithShazam => self.start_auto_discover_missing(),
            Message::ShazamTrackCompleted(job_gen, file_id, result) => {
                self.handle_shazam_track_completed(job_gen, file_id, result);
                Task::none()
            }
            Message::ShazamJobFinished(job_gen, cancelled) => {
                self.handle_shazam_job_finished(job_gen, cancelled);
                Task::none()
            }
            Message::CancelShazam => {
                self.shazam_cancel_flag.cancel();
                "Cancelling Shazam lookup...".clone_into(&mut self.status_message);
                Task::none()
            }
            Message::DismissShazamCard => {
                self.shazam_card = None;
                Task::none()
            }
            Message::SaveRequested => {
                if self.commit_editor_draft_for_save() {
                    self.start_async_save_ids(None)
                } else {
                    Task::none()
                }
            }
            Message::SaveSelected => {
                if self.commit_editor_draft_for_save() {
                    let ids = self.selected_or_focused_ids();
                    if ids.is_empty() {
                        "Select a track to save".clone_into(&mut self.status_message);
                        Task::none()
                    } else {
                        self.start_async_save_ids(Some(&ids))
                    }
                } else {
                    Task::none()
                }
            }
            Message::SaveBatchCompleted(job_gen, outcomes) => {
                self.handle_save_batch_completed(job_gen, outcomes);
                Task::none()
            }
            Message::SaveJobFinished(job_gen, cancelled) => {
                self.handle_save_job_finished(job_gen, cancelled);
                Task::none()
            }
            Message::CancelSave => {
                self.save_cancel_flag.cancel();
                "Cancelling save (already written files are preserved)..."
                    .clone_into(&mut self.status_message);
                Task::none()
            }
            Message::ExecuteTagCleanup => self.start_tag_cleanup(),
            Message::TagCleanupCompleted(job_gen, total_checked, updates) => {
                self.handle_tag_cleanup_completed(job_gen, total_checked, updates);
                Task::none()
            }
            Message::PlaybackTogglePlay => {
                self.handle_playback_toggle();
                Task::none()
            }
            Message::PlaybackStop => {
                self.player.stop();
                self.playback = self.player.snapshot();
                Task::none()
            }
            Message::PlaybackSeek(secs) => {
                let pos = Duration::from_secs_f32(secs.max(0.0));
                self.player.seek(pos);
                self.playback = self.player.snapshot();
                Task::none()
            }
            Message::PlaybackVolumeChanged(vol) => {
                self.player.set_volume(vol);
                self.playback = self.player.snapshot();
                Task::none()
            }
            Message::PlaybackToggleMute => {
                self.player.toggle_mute();
                self.playback = self.player.snapshot();
                Task::none()
            }
            other => {
                self.handle_sync_message(other);
                Task::none()
            }
        }
    }

    fn handle_sync_message(&mut self, message: Message) {
        match message {
            Message::SearchChanged(q) => {
                self.filter.search_query = q;
                self.current_page = 0;
                self.refresh_visible_ids();
            }
            Message::QuickFilterSelected(qf) => {
                self.filter.quick_filter = qf;
                self.current_page = 0;
                self.refresh_visible_ids();
            }
            Message::FolderFilterSelected(folder) => {
                self.filter.folder_prefix = if self.filter.folder_prefix == folder {
                    None
                } else {
                    folder
                };
                self.current_page = 0;
                self.refresh_visible_ids();
            }
            Message::ArtistFilterSelected(artist) => {
                self.filter.artist = artist;
                self.current_page = 0;
                self.refresh_visible_ids();
            }
            Message::SortBy(field) => {
                if self.sort_field == field {
                    self.sort_direction = match self.sort_direction {
                        SortDirection::Ascending => SortDirection::Descending,
                        SortDirection::Descending => SortDirection::Ascending,
                    };
                } else {
                    self.sort_field = field;
                    self.sort_direction = SortDirection::Ascending;
                }
                self.refresh_visible_ids();
            }
            Message::PageDelta(delta) => {
                let total_pages = self.total_pages();
                self.current_page = self
                    .current_page
                    .saturating_add_signed(delta)
                    .min(total_pages.saturating_sub(1));
            }
            Message::SelectAllVisible => {
                self.selected_ids = self.visible_ids.iter().copied().collect();
                if self.focused_id.is_none() {
                    self.focused_id = self.visible_ids.first().copied();
                    self.selection_anchor = self.focused_id;
                    self.sync_editor_from_focused();
                }
                self.status_message = format!("Selected {} track(s)", self.selected_ids.len());
            }
            Message::ClearSelection => {
                self.commit_editor_draft_silently();
                self.selected_ids.clear();
                self.focused_id = None;
                self.selection_anchor = None;
                self.editor = EditorDraft::default();
                self.artwork_handle = None;
            }
            other => self.handle_editor_and_actions(other),
        }
    }

    fn handle_editor_and_actions(&mut self, message: Message) {
        match message {
            Message::EditorFieldChanged(field, val) => self.set_editor_field(field, val),
            Message::ApplyEditorChanges => self.commit_editor_draft_with_feedback(),
            Message::ApplyFieldToSelection(field) => self.apply_single_field_to_selection(field),
            Message::ArtworkPicked(Some(path)) => self.apply_artwork_from_path(&path),
            Message::ArtworkExtractPicked(Some(dest)) => self.extract_focused_artwork(&dest),
            Message::RemoveArtwork => self.remove_artwork_from_selection(),
            Message::RevertSelected => {
                let ids = self.target_file_ids();
                let count = self.app.revert_files(&ids);
                self.sync_editor_from_focused();
                self.refresh_visible_ids();
                self.status_message = format!("Reverted {count} file(s)");
            }
            Message::Undo => {
                if let Some(label) = self.app.undo() {
                    self.sync_editor_from_focused();
                    self.refresh_visible_ids();
                    self.refresh_sidebar_facets();
                    self.status_message = format!("Undid: {label}");
                }
            }
            Message::Redo => {
                if let Some(label) = self.app.redo() {
                    self.sync_editor_from_focused();
                    self.refresh_visible_ids();
                    self.refresh_sidebar_facets();
                    self.status_message = format!("Redid: {label}");
                }
            }
            Message::AutoNumberSelected => {
                let ids = self.target_file_ids();
                let start = self.app.config().auto_number_start.max(1);
                let set_total = self.app.config().auto_number_set_total;
                let reset_per_dir = self.app.config().auto_number_reset_per_folder;
                let count = self
                    .app
                    .auto_number_tracks(&ids, start, set_total, reset_per_dir);
                self.sync_editor_from_focused();
                self.refresh_visible_ids();
                self.status_message = format!("Auto-numbered {count} track(s)");
            }
            Message::ClearTagsSelected => {
                let ids = self.target_file_ids();
                let count = self.app.clear_tags(&ids);
                self.sync_editor_from_focused();
                self.refresh_visible_ids();
                self.status_message = format!("Cleared tags on {count} file(s)");
            }
            Message::ToggleTheme => {
                let next_mode = match self.app.config().theme {
                    ThemeMode::System => {
                        if self.dark_mode {
                            ThemeMode::Light
                        } else {
                            ThemeMode::Dark
                        }
                    }
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.app.config_mut().theme = next_mode;
                self.sync_effective_theme();
                self.persist_config_silently();
            }
            Message::SystemThemeDetected(mode) => {
                self.system_dark_mode = !matches!(mode, iced::theme::Mode::Light);
                self.sync_effective_theme();
            }
            other => self.handle_modal_and_settings(other),
        }
    }

    /// Returns the currently focused [`AudioFile`], if any.
    pub fn focused_file(&self) -> Option<&AudioFile> {
        self.focused_id.and_then(|id| self.app.library().get(id))
    }

    /// Total number of virtualized pages for the current visible list.
    pub fn total_pages(&self) -> usize {
        self.visible_ids.len().div_ceil(ROWS_PER_PAGE).max(1)
    }

    /// Slice of visible [`FileId`]s for the current virtualized page.
    pub fn current_page_ids(&self) -> &[FileId] {
        let start = self.current_page.saturating_mul(ROWS_PER_PAGE);
        if start >= self.visible_ids.len() {
            return &[];
        }
        let end = (start + ROWS_PER_PAGE).min(self.visible_ids.len());
        &self.visible_ids[start..end]
    }

    /// Returns currently selected file IDs (ordered by `visible_ids`), or the single focused file
    /// if `selected_ids` is empty. Never falls back to the entire library (safe for Save Selected & Delete).
    pub fn selected_or_focused_ids(&self) -> Vec<FileId> {
        if self.selected_ids.is_empty() {
            return self.focused_id.into_iter().collect();
        }
        let mut ordered: Vec<FileId> = self
            .visible_ids
            .iter()
            .copied()
            .filter(|id| self.selected_ids.contains(id))
            .collect();
        // Include any selected file currently filtered out of `visible_ids` (e.g. focused from Diff)
        for &id in &self.selected_ids {
            if !ordered.contains(&id) {
                ordered.push(id);
            }
        }
        ordered
    }

    /// Target file IDs for batch operations: active selection, or all visible files if none selected.
    pub fn target_file_ids(&self) -> Vec<FileId> {
        if self.selected_ids.is_empty() {
            self.visible_ids.clone()
        } else {
            self.visible_ids
                .iter()
                .copied()
                .filter(|id| self.selected_ids.contains(id))
                .collect()
        }
    }

    fn handle_open_folder_dialog(&self) -> Task<Message> {
        let start_dir = self.app.library().root().cloned();
        Task::perform(
            async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title("Open Music Folder");
                if let Some(dir) = start_dir {
                    dialog = dialog.set_directory(dir);
                }
                dialog.pick_folder().await.map(|h| h.path().to_path_buf())
            },
            Message::FolderPicked,
        )
    }

    fn handle_browse_default_dir_dialog(&self) -> Task<Message> {
        let start_dir = self.app.config().default_directory.clone();
        Task::perform(
            async move {
                let mut dialog =
                    rfd::AsyncFileDialog::new().set_title("Select Default Startup Music Folder");
                if let Some(dir) = start_dir {
                    dialog = dialog.set_directory(dir);
                }
                dialog.pick_folder().await.map(|h| h.path().to_path_buf())
            },
            Message::DefaultDirPicked,
        )
    }

    fn handle_pick_artwork_dialog() -> Task<Message> {
        Task::perform(
            async move {
                rfd::AsyncFileDialog::new()
                    .set_title("Select Album Artwork")
                    .add_filter("Images", &["jpg", "jpeg", "png", "webp", "gif", "bmp"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::ArtworkPicked,
        )
    }

    fn handle_extract_artwork_dialog(&self) -> Task<Message> {
        let default_name = self
            .focused_file()
            .and_then(|f| f.metadata.artworks.first())
            .map_or("cover.jpg", |art| match art.detected_format() {
                musictag_core::ImageFormat::Png => "cover.png",
                musictag_core::ImageFormat::Webp => "cover.webp",
                _ => "cover.jpg",
            })
            .to_owned();

        Task::perform(
            async move {
                rfd::AsyncFileDialog::new()
                    .set_title("Extract Album Artwork")
                    .set_file_name(default_name)
                    .save_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            Message::ArtworkExtractPicked,
        )
    }

    fn handle_refresh_library(&mut self) -> Task<Message> {
        if let Some(dir) = self.disconnected_root.clone() {
            return self.start_async_scan(dir);
        }
        if let Some(root) = self.app.library().root().cloned() {
            return self.start_async_scan(root);
        }
        if let Some(default_dir) = self.app.config().default_directory.clone() {
            return self.start_async_scan(default_dir);
        }
        "Open a music folder to refresh".clone_into(&mut self.status_message);
        Task::none()
    }

    #[allow(clippy::too_many_lines)]
    fn start_async_scan(&mut self, root: PathBuf) -> Task<Message> {
        self.player.stop();
        self.playback = self.player.snapshot();
        self.cancel_flag.cancel();
        self.save_cancel_flag.cancel();
        self.is_saving = false;
        self.is_cleaning = false;
        self.cached_dirty_count = 0;
        self.cached_missing_count = 0;

        if !root.is_dir() {
            self.is_scanning = false;
            self.pending_scan_root = None;
            self.status_message = friendly_disconnected_message(&root);
            self.disconnected_root = Some(root);
            return Task::none();
        }

        self.disconnected_root = None;
        let cancel = CancellationFlag::new();
        self.cancel_flag = cancel.clone();
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let scan_gen = self.scan_generation;

        self.is_scanning = true;
        self.scan_failed_count = 0;
        self.scan_dirs_visited = 0;
        self.scan_discovered = 0;
        self.scan_processed = 0;
        self.scan_cache_hits = 0;
        self.scan_discovery_done = false;
        self.scan_storage_badge = None;
        self.scan_pulse_phase = 0.0;
        self.pending_scan_root = Some(root.clone());
        self.filter = LibraryFilter::default();
        self.current_page = 0;
        self.selected_ids.clear();
        self.focused_id = None;
        self.editor = EditorDraft::default();
        self.artwork_handle = None;
        self.app.begin_streaming_directory(root.clone());
        self.visible_ids.clear();
        self.sidebar_subfolders.clear();
        self.sidebar_artists.clear();
        self.persist_config_silently();
        "Scanning music library...".clone_into(&mut self.status_message);

        let cfg = self.app.config();
        let scan_opts = ScanOptions {
            recursive: cfg.scan_recursive,
            include_hidden: cfg.show_hidden,
            follow_symlinks: cfg.follow_symlinks,
            max_concurrency: cfg.scan_perf.max_scan_concurrency,
            lazy_cover_art: cfg.scan_perf.lazy_cover_art,
            auto_tune_network_shares: cfg.scan_perf.auto_tune_network_shares,
            batch_size: 64,
            ..ScanOptions::default()
        };
        let cache = if cfg.scan_perf.enable_local_cache {
            self.cache.clone()
        } else {
            None
        };

        Task::stream(iced::stream::channel(64, async move |mut sender| {
            std::thread::spawn(move || {
                let reader = LoftyMetadataEngine::new();
                let cached_map: HashMap<PathBuf, CachedAudioEntry> = cache
                    .as_ref()
                    .and_then(|c| c.load_root_map(&root).ok())
                    .unwrap_or_default();

                let mut live_paths = HashSet::new();
                let scan_res = scan_directory_streaming(
                    &root,
                    &scan_opts,
                    &reader,
                    &cancel,
                    |path, snap, id| {
                        let s = snap?;
                        cached_map.get(path)?.into_audio_file_if_fresh(path, s, id)
                    },
                    |batch| {
                        // Track live paths and persist freshly parsed (cache-miss) records to local SQLite.
                        let mut to_upsert = Vec::new();
                        for f in &batch.files {
                            live_paths.insert(f.path.clone());
                            let is_fresh_hit = cached_map.get(&f.path).is_some_and(|e| {
                                e.file_size == f.snapshot.file_size
                                    && e.modified_unix_secs == f.snapshot.modified_unix_secs
                                    && e.modified_subsec_nanos == f.snapshot.modified_subsec_nanos
                            });
                            if !is_fresh_hit {
                                to_upsert.push(f.clone());
                            }
                        }
                        if let Some(c) = &cache
                            && !to_upsert.is_empty()
                        {
                            let _ = c.upsert_files(&root, &to_upsert);
                        }
                        send_blocking_retry(
                            &mut sender,
                            Message::ScanBatchReceived(scan_gen, batch),
                        );
                    },
                );

                match scan_res {
                    Ok(res) => {
                        if !res.cancelled
                            && let Some(c) = &cache
                        {
                            let _ = c.prune_missing(&root, &live_paths);
                        }
                    }
                    Err(err) => {
                        send_blocking_retry(
                            &mut sender,
                            Message::ScanFailed(scan_gen, err.to_string()),
                        );
                    }
                }
            });
        }))
    }

    fn handle_scan_batch(&mut self, scan_gen: u64, batch: ScanBatch) -> Task<Message> {
        if scan_gen != self.scan_generation {
            return Task::none();
        }

        self.scan_failed_count += batch.errors.len();
        self.scan_dirs_visited = batch.dirs_visited;
        self.scan_discovered = batch.discovered;
        self.scan_processed = batch.processed;
        self.scan_cache_hits = batch.cache_hits;
        self.scan_discovery_done = batch.discovery_done;
        self.scan_storage_badge = batch
            .storage_profile
            .is_network()
            .then(|| batch.storage_profile.display_label());
        let had_focus = self.focused_id.is_some();

        if !batch.files.is_empty() {
            self.app.append_scanned_batch(batch.files);
            self.refresh_visible_ids();
            self.refresh_sidebar_facets();
        }

        let mut hydrate_task = Task::none();
        if !had_focus && let Some(first_id) = self.visible_ids.first().copied() {
            self.selected_ids.insert(first_id);
            self.focused_id = Some(first_id);
            self.sync_editor_from_focused();
            hydrate_task = self.maybe_hydrate_focused_artwork();
        }

        let profile_badge = if batch.storage_profile.is_network() {
            format!(" ({})", batch.storage_profile.display_label())
        } else {
            String::new()
        };

        if batch.is_final {
            self.is_scanning = false;
            self.pending_scan_root = None;
            if let Some(cache) = &self.cache {
                self.cache_entry_count = cache.entry_count().unwrap_or(self.cache_entry_count);
            }
            if batch.cancelled {
                self.status_message = format!(
                    "Scan cancelled - loaded {} audio file(s){profile_badge}",
                    self.app.library().len()
                );
            } else {
                let loaded = self.app.library().len();
                let cache_note = if batch.cache_hits > 0 {
                    format!(" ({} cached)", batch.cache_hits)
                } else {
                    String::new()
                };
                self.status_message = if self.scan_failed_count > 0 {
                    format!(
                        "Loaded {loaded} audio file(s){cache_note}, {} unreadable skipped{profile_badge}",
                        self.scan_failed_count
                    )
                } else {
                    format!("Ready - loaded {loaded} audio file(s){cache_note}{profile_badge}")
                };

                // If auto-discover is enabled in Settings, run the free-first lookup waterfall
                // (MusicBrainz + CAA -> Deezer -> iTunes), falling back to Shazam if configured.
                let prov = self.app.config().providers.clone();
                if prov.shazam_auto_discover {
                    let missing_ids = self.missing_tags_file_ids();
                    if !missing_ids.is_empty() {
                        let lookup_task = self.start_free_lookup_for_ids(
                            missing_ids,
                            prov.shazam_overwrite_existing,
                            true,
                        );
                        return Task::batch([hydrate_task, lookup_task]);
                    }
                }
            }
        } else {
            self.status_message = self.format_live_scan_summary();
        }

        hydrate_task
    }

    /// Formats a compact, path-free live scan summary for the status bar and empty-state view.
    pub fn format_live_scan_summary(&self) -> String {
        let net_tag = self
            .scan_storage_badge
            .as_deref()
            .map(|b| format!(" ({b})"))
            .unwrap_or_default();
        let cache_note = if self.scan_cache_hits > 0 {
            format!(" · {} cached", self.scan_cache_hits)
        } else {
            String::new()
        };

        if self.scan_discovery_done && self.scan_discovered > 0 {
            let pct = (self.scan_processed.saturating_mul(100)) / self.scan_discovered.max(1);
            format!(
                "Scanning{net_tag} · {} / {} files ({pct}%){cache_note}",
                self.scan_processed, self.scan_discovered
            )
        } else if self.scan_processed > 0 {
            format!(
                "Scanning{net_tag} · {} folders · {} files{cache_note}",
                self.scan_dirs_visited, self.scan_processed
            )
        } else if self.scan_dirs_visited > 0 {
            format!("Scanning{net_tag} · {} folders", self.scan_dirs_visited)
        } else {
            format!("Scanning{net_tag}...")
        }
    }

    /// Counts loaded tracks missing Title, Artist, or Album without allocating or sorting.
    pub fn missing_tags_count(&self) -> usize {
        self.app
            .library()
            .all_files()
            .iter()
            .filter(|f| {
                f.metadata
                    .title
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
                    || f.metadata.artists.is_empty()
                    || f.metadata
                        .album
                        .as_deref()
                        .is_none_or(|s| s.trim().is_empty())
            })
            .count()
    }

    /// Returns all file IDs in the currently loaded library that are missing Title, Artist, or Album.
    pub fn missing_tags_file_ids(&self) -> Vec<FileId> {
        let missing_filter = LibraryFilter {
            quick_filter: musictag_app::QuickFilter::MissingTags,
            ..LibraryFilter::default()
        };
        self.app.query_files(
            &missing_filter,
            SortField::Filename,
            SortDirection::Ascending,
        )
    }

    /// Formats a compact live status string while free database lookup or Shazam is running.
    pub fn format_live_shazam_summary(&self) -> String {
        if self.lookup_is_free {
            if self.shazam_total <= 1 {
                "Searching free databases (MusicBrainz / Deezer / iTunes)...".to_owned()
            } else {
                format!(
                    "Free lookup · {} / {} tracks ({} matched)",
                    self.shazam_completed, self.shazam_total, self.shazam_matched
                )
            }
        } else if self.shazam_total <= 1 {
            "Identifying track with Shazam...".to_owned()
        } else {
            format!(
                "Shazam · {} / {} tracks ({} matched)",
                self.shazam_completed, self.shazam_total, self.shazam_matched
            )
        }
    }

    fn start_free_lookup(&mut self) -> Task<Message> {
        self.commit_editor_draft_silently();
        let target_ids = self.target_file_ids();
        if target_ids.is_empty() {
            "Select one or more audio files to look up online".clone_into(&mut self.status_message);
            return Task::none();
        }
        let manual_single = target_ids.len() == 1;
        let overwrite = manual_single || self.app.config().providers.shazam_overwrite_existing;
        // Manual "Find Info" clicks strictly query free databases and never silently trigger Shazam.
        self.start_free_lookup_for_ids(target_ids, overwrite, false)
    }

    fn start_auto_discover_missing(&mut self) -> Task<Message> {
        self.commit_editor_draft_silently();
        let missing_ids = self.missing_tags_file_ids();
        if missing_ids.is_empty() {
            "All loaded tracks already have Title, Artist, and Album tags"
                .clone_into(&mut self.status_message);
            return Task::none();
        }
        let overwrite = self.app.config().providers.shazam_overwrite_existing;
        self.start_free_lookup_for_ids(missing_ids, overwrite, true)
    }

    fn start_free_lookup_for_ids(
        &mut self,
        target_ids: Vec<FileId>,
        overwrite: bool,
        allow_shazam_fallback: bool,
    ) -> Task<Message> {
        if self.is_shazaming {
            return Task::none();
        }

        let mut query_targets: Vec<(FileId, TrackLookupQuery)> = Vec::new();
        let mut no_hint_ids: Vec<FileId> = Vec::new();
        for id in target_ids {
            if let Some(file) = self.app.library().get(id) {
                let query = TrackLookupQuery::from_audio_file(file);
                if query.has_usable_hint() {
                    query_targets.push((id, query));
                } else {
                    no_hint_ids.push(id);
                }
            }
        }

        // If tracks have no usable filename/tag hint at all (e.g. Track_07.mp3), only fall back
        // to Shazam during batch Auto-Discover; manual Find Info clicks stay strictly free-only.
        if query_targets.is_empty() {
            if allow_shazam_fallback
                && !self.app.config().providers.shazam_api_key.trim().is_empty()
                && !no_hint_ids.is_empty()
            {
                return self.start_shazam_lookup_for_ids(no_hint_ids, false, overwrite);
            }
            if let Some(first_id) = no_hint_ids.first().copied() {
                self.shazam_card = Some(ShazamCardStatus::NoMatch {
                    file_id: first_id,
                    is_free: true,
                    from_cache: false,
                });
            }
            "No usable filename or tag hints for Find Info - click Shazam for audio recognition"
                .clone_into(&mut self.status_message);
            return Task::none();
        }

        self.shazam_cancel_flag.cancel();
        let cancel = CancellationFlag::new();
        self.shazam_cancel_flag = cancel.clone();
        self.shazam_generation = self.shazam_generation.wrapping_add(1);
        let job_gen = self.shazam_generation;

        self.is_shazaming = true;
        self.lookup_is_free = true;
        self.shazam_overwrite_active = overwrite;
        self.free_lookup_allow_shazam_fallback = allow_shazam_fallback;
        self.free_lookup_unmatched_ids = no_hint_ids;
        self.shazam_total = query_targets.len();
        self.shazam_completed = 0;
        self.shazam_matched = 0;
        self.shazam_failed = 0;
        self.shazam_last_error = None;
        self.shazam_card = Some(ShazamCardStatus::Identifying {
            is_free: true,
            total: query_targets.len(),
            completed: 0,
        });
        self.scan_pulse_phase = 0.0;
        self.status_message = self.format_live_shazam_summary();

        let prov = self.app.config().providers.clone();
        let contact = if prov.musicbrainz_contact.trim().is_empty() {
            "https://musictag.dev".to_owned()
        } else {
            prov.musicbrainz_contact.clone()
        };

        spawn_free_lookup_worker(
            query_targets,
            contact,
            prov.shazam_fetch_artwork,
            cancel,
            job_gen,
        )
    }

    fn handle_free_lookup_track_completed(
        &mut self,
        job_gen: u64,
        file_id: FileId,
        result: Result<Option<Box<FreeLookupResult>>, String>,
    ) {
        if job_gen != self.shazam_generation {
            return;
        }
        self.shazam_completed = self.shazam_completed.saturating_add(1);
        let overwrite =
            self.shazam_overwrite_active || self.app.config().providers.shazam_overwrite_existing;

        match result {
            Ok(Some(found)) => {
                self.shazam_matched = self.shazam_matched.saturating_add(1);
                let src_name = found.best_match.source.display_name();
                let details = format_free_lookup_details(&found.best_match);
                if let Some(base) = self.app.library().get(file_id).map(|f| f.metadata.clone()) {
                    let (updated, changed) = apply_lookup_to_metadata(
                        &base,
                        &found.best_match,
                        found.artwork.as_ref(),
                        overwrite,
                    );
                    if changed > 0 {
                        self.app.update_file_metadata(
                            file_id,
                            updated,
                            format!("Find Info via {src_name}"),
                        );
                        self.refresh_visible_ids();
                        self.refresh_sidebar_facets();
                        if self.focused_id == Some(file_id) {
                            self.sync_editor_from_focused();
                        }
                    }
                    if self.focused_id == Some(file_id) || self.shazam_total == 1 {
                        let footnote = if changed > 0 {
                            format!(
                                "Form filled automatically · {changed} field(s) updated - Click Save (Ctrl+S) or Ctrl+Z to undo"
                            )
                        } else {
                            "Existing tags already match free database metadata".to_owned()
                        };
                        self.shazam_card = Some(ShazamCardStatus::Matched {
                            file_id,
                            is_free: true,
                            headline: format!("Matched via {src_name}"),
                            details,
                            footnote,
                        });
                    }
                    if self.shazam_total == 1 {
                        self.status_message = format!(
                            "Matched via {src_name} ({changed} field(s) updated - Ctrl+S to save)"
                        );
                    } else {
                        self.status_message = self.format_live_shazam_summary();
                    }
                }
            }
            Ok(None) => {
                self.free_lookup_unmatched_ids.push(file_id);
                if self.shazam_total == 1 || self.focused_id == Some(file_id) {
                    self.shazam_card = Some(ShazamCardStatus::NoMatch {
                        file_id,
                        is_free: true,
                        from_cache: false,
                    });
                }
                if self.shazam_total == 1 {
                    "No match found in free databases (MusicBrainz, Deezer, iTunes)"
                        .clone_into(&mut self.status_message);
                } else {
                    self.status_message = self.format_live_shazam_summary();
                }
            }
            Err(err) => {
                self.free_lookup_unmatched_ids.push(file_id);
                self.shazam_failed = self.shazam_failed.saturating_add(1);
                self.shazam_last_error = Some(err.clone());
                self.shazam_card = Some(ShazamCardStatus::Error {
                    message: err.clone(),
                });
                if self.shazam_total == 1 {
                    self.last_error = Some(err.clone());
                    self.status_message = err;
                } else {
                    self.status_message = self.format_live_shazam_summary();
                }
            }
        }
        if self.is_shazaming && self.shazam_completed < self.shazam_total {
            self.shazam_card = Some(ShazamCardStatus::Identifying {
                is_free: true,
                total: self.shazam_total,
                completed: self.shazam_completed,
            });
        }
    }

    fn handle_free_lookup_job_finished(&mut self, job_gen: u64, cancelled: bool) -> Task<Message> {
        if job_gen != self.shazam_generation {
            return Task::none();
        }
        self.is_shazaming = false;
        self.lookup_is_free = false;
        let unmatched = std::mem::take(&mut self.free_lookup_unmatched_ids);
        let overwrite = self.shazam_overwrite_active;
        let allow_shazam_fallback = self.free_lookup_allow_shazam_fallback;
        self.free_lookup_allow_shazam_fallback = false;

        if cancelled {
            if matches!(self.shazam_card, Some(ShazamCardStatus::Identifying { .. })) {
                self.shazam_card = None;
            }
            self.status_message = format!(
                "Free lookup cancelled - matched {} of {} track(s)",
                self.shazam_matched, self.shazam_completed
            );
            return Task::none();
        }

        // Only auto-fallback to Shazam for batch Auto-Discover when a Shazam API key is configured.
        let has_shazam_key = !self.app.config().providers.shazam_api_key.trim().is_empty();
        if allow_shazam_fallback && !unmatched.is_empty() && has_shazam_key {
            return self.start_shazam_lookup_for_ids(unmatched, false, overwrite);
        }

        if matches!(self.shazam_card, Some(ShazamCardStatus::Identifying { .. })) {
            self.shazam_card = None;
        }
        if self.shazam_total > 1 {
            self.status_message = format!(
                "Free lookup complete - matched {} of {} track(s)",
                self.shazam_matched, self.shazam_total
            );
        }
        Task::none()
    }

    fn start_shazam_lookup(&mut self) -> Task<Message> {
        self.commit_editor_draft_silently();
        let target_ids = self.target_file_ids();
        if target_ids.is_empty() {
            "Select one or more audio files to identify with Shazam"
                .clone_into(&mut self.status_message);
            return Task::none();
        }
        let manual_single = target_ids.len() == 1;
        let overwrite = manual_single || self.app.config().providers.shazam_overwrite_existing;
        self.start_shazam_lookup_for_ids(target_ids, true, overwrite)
    }

    fn start_shazam_lookup_for_ids(
        &mut self,
        target_ids: Vec<FileId>,
        open_settings_if_missing_key: bool,
        overwrite: bool,
    ) -> Task<Message> {
        // Prevent accidental double-clicks from firing duplicate API requests while a job is running.
        if self.is_shazaming {
            return Task::none();
        }

        self.lookup_is_free = false;
        self.shazam_overwrite_active = overwrite;
        let targets = self.filter_and_apply_cached_shazam(target_ids, overwrite);
        if targets.is_empty() {
            return Task::none();
        }

        let prov = self.app.config().providers.clone();
        if prov.shazam_api_key.trim().is_empty() {
            let alert = "An API key is needed for Shazam to work".to_owned();
            if open_settings_if_missing_key {
                self.active_modal = ActiveModal::ShazamKeyRequired;
            }
            self.shazam_card = Some(ShazamCardStatus::Error {
                message: alert.clone(),
            });
            self.last_error = Some(alert.clone());
            self.status_message = alert;
            return Task::none();
        }

        self.shazam_cancel_flag.cancel();
        let cancel = CancellationFlag::new();
        self.shazam_cancel_flag = cancel.clone();
        self.shazam_generation = self.shazam_generation.wrapping_add(1);
        let job_gen = self.shazam_generation;

        self.is_shazaming = true;
        self.shazam_total = targets.len();
        self.shazam_completed = 0;
        self.shazam_matched = 0;
        self.shazam_failed = 0;
        self.shazam_last_error = None;
        self.shazam_card = Some(ShazamCardStatus::Identifying {
            is_free: false,
            total: targets.len(),
            completed: 0,
        });
        self.scan_pulse_phase = 0.0;
        self.status_message = self.format_live_shazam_summary();

        let contact = if prov.musicbrainz_contact.trim().is_empty() {
            "https://musictag.dev".to_owned()
        } else {
            prov.musicbrainz_contact.clone()
        };

        spawn_shazam_worker(targets, prov, contact, self.cache.clone(), cancel, job_gen)
    }

    /// Deduplicates `target_ids` by path, serves any already-cached Shazam results immediately
    /// (spending 0 API credits), and returns only the uncached `(FileId, PathBuf)` targets.
    fn filter_and_apply_cached_shazam(
        &mut self,
        target_ids: Vec<FileId>,
        overwrite: bool,
    ) -> Vec<(FileId, PathBuf)> {
        let mut seen_paths = HashSet::new();
        let mut uncached_targets: Vec<(FileId, PathBuf)> = Vec::new();
        let mut cached_hits = 0usize;
        let mut cached_matched = 0usize;
        let mut last_cached_summary: Option<String> = None;

        for id in target_ids {
            let Some(path) = self.app.library().get(id).map(|f| f.path.clone()) else {
                continue;
            };
            if !seen_paths.insert(path.clone()) {
                continue;
            }

            if let Some(cached_opt) = self.shazam_session_cache.get(&path).cloned() {
                cached_hits += 1;
                if let Some(rec) = cached_opt {
                    cached_matched += 1;
                    last_cached_summary =
                        Some(self.apply_cached_shazam_result(id, &rec, overwrite));
                } else {
                    if self.focused_id == Some(id) || cached_hits == 1 {
                        self.shazam_card = Some(ShazamCardStatus::NoMatch {
                            file_id: id,
                            is_free: false,
                            from_cache: true,
                        });
                    }
                    last_cached_summary = Some(
                        "Already checked with Shazam (no match - 0 API credits used)".to_owned(),
                    );
                }
                continue;
            }

            if let Some(cache) = &self.cache
                && let Ok(Some(maybe_json)) = cache.get_shazam_json(&path)
            {
                cached_hits += 1;
                if let Some(json) = maybe_json
                    && let Ok(best_match) = serde_json::from_str::<ShazamMatch>(&json)
                {
                    let rec = ShazamRecognition {
                        all_matches: vec![best_match.clone()],
                        best_match,
                        artwork: None,
                    };
                    self.shazam_session_cache
                        .insert(path.clone(), Some(rec.clone()));
                    cached_matched += 1;
                    last_cached_summary =
                        Some(self.apply_cached_shazam_result(id, &rec, overwrite));
                } else {
                    self.shazam_session_cache.insert(path.clone(), None);
                    if self.focused_id == Some(id) || cached_hits == 1 {
                        self.shazam_card = Some(ShazamCardStatus::NoMatch {
                            file_id: id,
                            is_free: false,
                            from_cache: true,
                        });
                    }
                    last_cached_summary = Some(
                        "Already checked with Shazam (no match - 0 API credits used)".to_owned(),
                    );
                }
                continue;
            }

            uncached_targets.push((id, path));
        }

        if uncached_targets.is_empty() {
            if cached_hits == 1 {
                if let Some(summary) = last_cached_summary {
                    self.status_message = summary;
                }
            } else if cached_hits > 1 {
                self.status_message = format!(
                    "Shazam (cached - 0 API credits): {cached_matched} of {cached_hits} track(s) already recognized"
                );
            }
        }

        uncached_targets
    }

    fn apply_cached_shazam_result(
        &mut self,
        file_id: FileId,
        recognition: &ShazamRecognition,
        overwrite: bool,
    ) -> String {
        let title_str = recognition
            .best_match
            .title
            .as_deref()
            .unwrap_or("Unknown Title");
        let artist_str = recognition
            .best_match
            .artist
            .as_deref()
            .unwrap_or("Unknown Artist");

        let details = format_shazam_match_details(&recognition.best_match);
        if let Some(base) = self.app.library().get(file_id).map(|f| f.metadata.clone()) {
            let (updated, changed) = apply_shazam_to_metadata(&base, recognition, overwrite);
            if changed > 0 {
                self.app.update_file_metadata(
                    file_id,
                    updated,
                    "Identify track with Shazam (cached)",
                );
                self.refresh_visible_ids();
                self.refresh_sidebar_facets();
                if self.focused_id == Some(file_id) {
                    self.sync_editor_from_focused();
                }
                self.shazam_card = Some(ShazamCardStatus::Matched {
                    file_id,
                    is_free: false,
                    headline: "Shazam Match (Cached)".to_owned(),
                    details,
                    footnote: format!(
                        "Served from local SQLite cache (0 API credits) · {changed} field(s) updated - Ctrl+Z to undo"
                    ),
                });
                return format!(
                    "Shazam (cached - 0 API credits): \"{title_str}\" by {artist_str} ({changed} field(s) updated - Ctrl+S to save)"
                );
            }
        }
        self.shazam_card = Some(ShazamCardStatus::Matched {
            file_id,
            is_free: false,
            headline: "Shazam Match (Cached)".to_owned(),
            details,
            footnote: "Served from local SQLite cache (0 API credits) · Tags already up to date"
                .to_owned(),
        });
        format!("Shazam (cached - 0 API credits): already matched \"{title_str}\" by {artist_str}")
    }

    fn handle_shazam_track_completed(
        &mut self,
        job_gen: u64,
        file_id: FileId,
        result: Result<Option<Box<ShazamRecognition>>, String>,
    ) {
        if job_gen != self.shazam_generation {
            return;
        }
        self.shazam_completed = self.shazam_completed.saturating_add(1);
        let overwrite =
            self.shazam_overwrite_active || self.app.config().providers.shazam_overwrite_existing;

        match result {
            Ok(Some(recognition)) => self.apply_live_shazam_match(file_id, &recognition, overwrite),
            Ok(None) => {
                if let Some(path) = self.app.library().get(file_id).map(|f| f.path.clone()) {
                    self.shazam_session_cache.insert(path, None);
                }
                if self.shazam_total == 1 || self.focused_id == Some(file_id) {
                    self.shazam_card = Some(ShazamCardStatus::NoMatch {
                        file_id,
                        is_free: false,
                        from_cache: false,
                    });
                }
                if self.shazam_total == 1 {
                    "Shazam could not recognize this track".clone_into(&mut self.status_message);
                } else {
                    self.status_message = self.format_live_shazam_summary();
                }
            }
            Err(err) => {
                self.shazam_failed = self.shazam_failed.saturating_add(1);
                self.shazam_last_error = Some(err.clone());
                self.shazam_card = Some(ShazamCardStatus::Error {
                    message: err.clone(),
                });
                if self.shazam_total == 1 {
                    self.last_error = Some(err.clone());
                    self.status_message = err;
                } else {
                    self.status_message = self.format_live_shazam_summary();
                }
            }
        }
        if self.is_shazaming && self.shazam_completed < self.shazam_total {
            self.shazam_card = Some(ShazamCardStatus::Identifying {
                is_free: false,
                total: self.shazam_total,
                completed: self.shazam_completed,
            });
        }
    }

    fn apply_live_shazam_match(
        &mut self,
        file_id: FileId,
        recognition: &ShazamRecognition,
        overwrite: bool,
    ) {
        if let Some(path) = self.app.library().get(file_id).map(|f| f.path.clone()) {
            self.shazam_session_cache
                .insert(path, Some(recognition.clone()));
        }
        let title_str = recognition
            .best_match
            .title
            .as_deref()
            .unwrap_or("Unknown Title")
            .to_owned();
        let artist_str = recognition
            .best_match
            .artist
            .as_deref()
            .unwrap_or("Unknown Artist")
            .to_owned();

        let Some(base) = self.app.library().get(file_id).map(|f| f.metadata.clone()) else {
            return;
        };
        let (updated, changed) = apply_shazam_to_metadata(&base, recognition, overwrite);
        let details = format_shazam_match_details(&recognition.best_match);
        self.shazam_matched = self.shazam_matched.saturating_add(1);
        if changed > 0 {
            self.app
                .update_file_metadata(file_id, updated, "Identify track with Shazam");
            self.refresh_visible_ids();
            if self.focused_id == Some(file_id) {
                self.sync_editor_from_focused();
            }
            if self.focused_id == Some(file_id) || self.shazam_total == 1 {
                self.shazam_card = Some(ShazamCardStatus::Matched {
                    file_id,
                    is_free: false,
                    headline: "Shazam Match Found".to_owned(),
                    details,
                    footnote: format!(
                        "Cached locally in SQLite · {changed} field(s) updated - Undoable with Ctrl+Z"
                    ),
                });
            }
            if self.shazam_total == 1 {
                self.status_message = format!(
                    "Shazam matched \"{title_str}\" by {artist_str} ({changed} field(s) updated - Ctrl+S to save)"
                );
            } else {
                self.status_message = self.format_live_shazam_summary();
            }
        } else if self.shazam_total == 1 {
            self.shazam_card = Some(ShazamCardStatus::Matched {
                file_id,
                is_free: false,
                headline: "Shazam Match Found".to_owned(),
                details,
                footnote: "Cached locally in SQLite · Existing tags already populated".to_owned(),
            });
            self.status_message = format!(
                "Shazam matched \"{title_str}\" by {artist_str} (existing tags already populated)"
            );
        }
    }

    fn handle_shazam_job_finished(&mut self, job_gen: u64, cancelled: bool) {
        if job_gen != self.shazam_generation {
            return;
        }
        self.is_shazaming = false;
        if matches!(self.shazam_card, Some(ShazamCardStatus::Identifying { .. })) {
            self.shazam_card = None;
        }
        if cancelled {
            self.status_message = format!(
                "Shazam cancelled - matched {} of {} track(s)",
                self.shazam_matched, self.shazam_completed
            );
        } else if self.shazam_total == 1 {
            if let Some(err) = self.shazam_last_error.clone() {
                self.last_error = Some(err.clone());
                self.status_message = err;
            }
        } else if self.shazam_failed > 0 {
            if let Some(err) = self.shazam_last_error.clone() {
                if self.shazam_matched == 0 {
                    self.last_error = Some(err.clone());
                    self.status_message = err;
                } else {
                    let summary = format!(
                        "Shazam matched {} of {} track(s) ({} failed: {err})",
                        self.shazam_matched, self.shazam_total, self.shazam_failed
                    );
                    self.last_error = Some(summary.clone());
                    self.status_message = summary;
                }
            }
        } else {
            self.status_message = format!(
                "Shazam finished - matched {} of {} track(s) - Ctrl+S to save",
                self.shazam_matched, self.shazam_total
            );
        }
    }

    fn handle_playback_toggle(&mut self) {
        let Some(file) = self.focused_file().cloned() else {
            return;
        };
        if self.playback.is_loaded() && self.playback.file_id == Some(file.id) {
            self.player.toggle_pause();
        } else {
            self.player
                .play(file.id, file.path, file.properties.duration_ms);
        }
        self.playback = self.player.snapshot();
    }

    fn maybe_hydrate_focused_artwork(&self) -> Task<Message> {
        let Some(file) = self.focused_file() else {
            return Task::none();
        };
        if file.artwork_loaded {
            return Task::none();
        }
        let id = file.id;
        let path = file.path.clone();
        Task::perform(
            async move {
                let handle = std::thread::spawn(move || {
                    LoftyMetadataEngine::new()
                        .read_artworks(&path)
                        .map_err(|e| e.to_string())
                });
                match handle.join() {
                    Ok(res) => res,
                    Err(_) => Err("artwork hydration worker panicked".to_owned()),
                }
            },
            move |res| Message::ArtworkHydrated(id, res),
        )
    }

    /// Populates the GUI state from pre-scanned audio files (used in headless unit tests).
    #[cfg(test)]
    pub fn load_scanned_files(&mut self, root: PathBuf, files: Vec<AudioFile>) {
        // Re-create app state with loaded files via open_directory replacement helper:
        let engine = LoftyMetadataEngine::new();
        let mut config = self.app.config().clone();
        config.record_recent_directory(root.clone());
        let mut next_app = MusicTagApp::new(engine, engine, LocalFileSystem::new(), config);
        next_app.replace_library_files(root, files);
        self.app = next_app;

        self.filter = LibraryFilter::default();
        self.current_page = 0;
        self.selected_ids.clear();
        self.refresh_visible_ids();
        self.refresh_sidebar_facets();
        if let Some(first_id) = self.visible_ids.first().copied() {
            self.selected_ids.insert(first_id);
            self.focused_id = Some(first_id);
        } else {
            self.focused_id = None;
        }
        self.sync_editor_from_focused();
    }

    fn handle_file_dropped(&mut self, path: PathBuf) -> Task<Message> {
        if path.is_dir() {
            return self.start_async_scan(path);
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if matches!(
            ext.as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp"
        ) {
            self.apply_artwork_from_path(&path);
            return Task::none();
        }
        if let Some(parent) = path.parent() {
            return self.start_async_scan(parent.to_path_buf());
        }
        Task::none()
    }

    fn refresh_visible_ids(&mut self) {
        self.visible_ids = self
            .app
            .query_files(&self.filter, self.sort_field, self.sort_direction);
        self.cached_dirty_count = self.app.library().dirty_count();
        self.cached_missing_count = self.missing_tags_count();
        let max_page = self.total_pages().saturating_sub(1);
        if self.current_page > max_page {
            self.current_page = max_page;
        }
    }

    fn refresh_sidebar_facets(&mut self) {
        self.sidebar_subfolders = self.app.library().top_level_subfolders();
        self.sidebar_artists = self.app.library().distinct_artists();
    }

    fn select_row(&mut self, id: FileId, toggle_multi: bool) {
        if toggle_multi {
            if !self.selected_ids.remove(&id) {
                self.selected_ids.insert(id);
                self.focused_id = Some(id);
                self.selection_anchor = Some(id);
            } else if self.focused_id == Some(id) {
                self.focused_id = self.selected_ids.iter().next().copied();
                self.selection_anchor = self.focused_id;
            }
        } else {
            self.selected_ids.clear();
            self.selected_ids.insert(id);
            self.focused_id = Some(id);
            self.selection_anchor = Some(id);
        }
        self.sync_editor_from_focused();
    }

    fn select_range_to(&mut self, target_id: FileId) {
        let Some(target_pos) = self.visible_ids.iter().position(|&id| id == target_id) else {
            self.select_row(target_id, false);
            return;
        };
        let anchor_pos = self
            .selection_anchor
            .or(self.focused_id)
            .and_then(|aid| self.visible_ids.iter().position(|&id| id == aid))
            .unwrap_or(target_pos);
        let (lo, hi) = if anchor_pos <= target_pos {
            (anchor_pos, target_pos)
        } else {
            (target_pos, anchor_pos)
        };
        self.selected_ids.clear();
        for &id in &self.visible_ids[lo..=hi] {
            self.selected_ids.insert(id);
        }
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.visible_ids[anchor_pos]);
        }
        self.focused_id = Some(target_id);
        self.current_page = target_pos / ROWS_PER_PAGE;
        self.sync_editor_from_focused();
    }

    fn move_focus(&mut self, delta: isize) {
        if self.visible_ids.is_empty() {
            return;
        }
        let current_pos = self
            .focused_id
            .and_then(|fid| self.visible_ids.iter().position(|&id| id == fid))
            .unwrap_or(0);
        let next_pos = current_pos
            .saturating_add_signed(delta)
            .min(self.visible_ids.len().saturating_sub(1));
        let next_id = self.visible_ids[next_pos];
        self.current_page = next_pos / ROWS_PER_PAGE;
        self.select_row(next_id, false);
    }

    fn extend_selection(&mut self, delta: isize) {
        if self.visible_ids.is_empty() {
            return;
        }
        let current_pos = self
            .focused_id
            .and_then(|fid| self.visible_ids.iter().position(|&id| id == fid))
            .unwrap_or(0);
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.visible_ids[current_pos]);
        }
        let next_pos = current_pos
            .saturating_add_signed(delta)
            .min(self.visible_ids.len().saturating_sub(1));
        let next_id = self.visible_ids[next_pos];
        self.select_range_to(next_id);
    }

    fn handle_copy_selected_tracks(&mut self) -> Task<Message> {
        let ids = self.selected_or_focused_ids();
        if ids.is_empty() {
            "Select one or more tracks to copy".clone_into(&mut self.status_message);
            return Task::none();
        }
        if let Some(focused) = self.focused_file().cloned() {
            self.copied_tags = Some(focused.metadata);
        } else if let Some(first_id) = ids.first().copied()
            && let Some(first) = self.app.library().get(first_id).cloned()
        {
            self.copied_tags = Some(first.metadata);
        }

        let lines: Vec<String> = ids
            .iter()
            .filter_map(|&id| self.app.library().get(id))
            .map(|f| {
                let artist = f.metadata.artist_display();
                let title = f.metadata.title.as_deref().unwrap_or_else(|| {
                    f.effective_path()
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Untitled")
                });
                if artist.is_empty() {
                    title.to_owned()
                } else {
                    format!("{artist} - {title}")
                }
            })
            .collect();
        let count = lines.len();
        self.status_message =
            format!("Copied {count} track(s) (ready to Paste Tags or paste text)");
        clipboard::write(lines.join("\n"))
    }

    fn handle_paste_tags_to_selection(&mut self) {
        let Some(src) = self.copied_tags.clone() else {
            "Copy a track first before pasting tags".clone_into(&mut self.status_message);
            return;
        };
        let ids = self.selected_or_focused_ids();
        if ids.is_empty() {
            return;
        }
        let patch = BatchFieldPatch {
            title: src.title.map_or(FieldUpdate::Unchanged, FieldUpdate::Set),
            artists: if src.artists.is_empty() {
                FieldUpdate::Unchanged
            } else {
                FieldUpdate::Set(src.artists)
            },
            album: src.album.map_or(FieldUpdate::Unchanged, FieldUpdate::Set),
            album_artists: if src.album_artists.is_empty() {
                FieldUpdate::Unchanged
            } else {
                FieldUpdate::Set(src.album_artists)
            },
            genres: if src.genres.is_empty() {
                FieldUpdate::Unchanged
            } else {
                FieldUpdate::Set(src.genres)
            },
            release_date: src
                .release_date
                .map_or(FieldUpdate::Unchanged, FieldUpdate::Set),
            composers: if src.composers.is_empty() {
                FieldUpdate::Unchanged
            } else {
                FieldUpdate::Set(src.composers)
            },
            comment: src.comment.map_or(FieldUpdate::Unchanged, FieldUpdate::Set),
            publisher: src
                .publisher
                .map_or(FieldUpdate::Unchanged, FieldUpdate::Set),
            copyright: src
                .copyright
                .map_or(FieldUpdate::Unchanged, FieldUpdate::Set),
            artworks: if src.artworks.is_empty() {
                FieldUpdate::Unchanged
            } else {
                FieldUpdate::Set(src.artworks)
            },
        };
        let count = self.app.apply_batch_patch(&ids, &patch, "Paste tags");
        self.sync_editor_from_focused();
        self.refresh_visible_ids();
        self.refresh_sidebar_facets();
        self.status_message = format!("Pasted tags onto {count} track(s) - Save or Ctrl+Z to undo");
    }

    fn handle_copy_selected_paths(&mut self) -> Task<Message> {
        let ids = self.selected_or_focused_ids();
        let paths: Vec<String> = ids
            .iter()
            .filter_map(|&id| self.app.library().get(id))
            .map(|f| friendly_display_path(f.effective_path()))
            .collect();
        if paths.is_empty() {
            return Task::none();
        }
        let count = paths.len();
        self.status_message = format!("Copied {count} file path(s) to clipboard");
        clipboard::write(paths.join("\n"))
    }

    fn handle_delete_selected_files(&mut self) {
        self.active_modal = ActiveModal::None;
        let ids = self.selected_or_focused_ids();
        if ids.is_empty() {
            return;
        }
        if let Some(playing_id) = self.playback.file_id
            && ids.contains(&playing_id)
        {
            self.player.stop();
            self.playback = self.player.snapshot();
        }

        let mut deleted_ids: Vec<FileId> = Vec::new();
        let mut deleted_paths: Vec<PathBuf> = Vec::new();
        let mut failed_count = 0usize;
        let mut first_err: Option<String> = None;

        for &id in &ids {
            let Some(path) = self.app.library().get(id).map(|f| f.path.clone()) else {
                continue;
            };
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    deleted_ids.push(id);
                    deleted_paths.push(path);
                }
                Err(err) => {
                    failed_count += 1;
                    if first_err.is_none() {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map_or_else(|| path.display().to_string(), str::to_owned);
                        first_err = Some(format!("{name}: {err}"));
                    }
                }
            }
        }

        if !deleted_ids.is_empty() {
            self.app.remove_files_from_library(&deleted_ids);
            if let Some(cache) = &self.cache {
                let _ = cache.remove_paths(&deleted_paths);
                self.cache_entry_count = cache.entry_count().unwrap_or(self.cache_entry_count);
            }
            for id in &deleted_ids {
                self.selected_ids.remove(id);
            }
            self.refresh_visible_ids();
            self.refresh_sidebar_facets();
            if self
                .focused_id
                .is_some_and(|fid| deleted_ids.contains(&fid))
            {
                self.focused_id = self.visible_ids.first().copied();
                self.selection_anchor = self.focused_id;
                if let Some(fid) = self.focused_id {
                    self.selected_ids.insert(fid);
                }
            }
            self.sync_editor_from_focused();
        }

        if failed_count > 0 {
            let detail = first_err.unwrap_or_else(|| "permission denied".to_owned());
            self.last_error = Some(format!(
                "Deleted {} file(s), {} failed ({detail})",
                deleted_ids.len(),
                failed_count
            ));
        }
        self.status_message = format!(
            "Deleted {} file(s), {} failure(s)",
            deleted_ids.len(),
            failed_count
        );
    }

    fn sync_editor_from_focused(&mut self) {
        if let Some(file) = self.focused_file().cloned() {
            self.editor = EditorDraft::from_metadata(&file.metadata);
            self.artwork_handle = file
                .metadata
                .artworks
                .first()
                .map(|art| ImageHandle::from_bytes(art.data.clone()));
        } else {
            self.editor = EditorDraft::default();
            self.artwork_handle = None;
        }
    }

    fn refresh_artwork_handle(&mut self) {
        self.artwork_handle = self
            .focused_file()
            .and_then(|f| f.metadata.artworks.first())
            .map(|art| ImageHandle::from_bytes(art.data.clone()));
    }

    fn set_editor_field(&mut self, field: EditorField, val: String) {
        match field {
            EditorField::Title => self.editor.title = val,
            EditorField::Artists => self.editor.artists = val,
            EditorField::Album => self.editor.album = val,
            EditorField::AlbumArtists => self.editor.album_artists = val,
            EditorField::Genres => self.editor.genres = val,
            EditorField::TrackNumber => self.editor.track_number = val,
            EditorField::TrackTotal => self.editor.track_total = val,
            EditorField::DiscNumber => self.editor.disc_number = val,
            EditorField::DiscTotal => self.editor.disc_total = val,
            EditorField::ReleaseDate => self.editor.release_date = val,
            EditorField::Composers => self.editor.composers = val,
            EditorField::Bpm => self.editor.bpm = val,
            EditorField::Publisher => self.editor.publisher = val,
            EditorField::Copyright => self.editor.copyright = val,
            EditorField::Comment => self.editor.comment = val,
            EditorField::Lyrics => self.editor.lyrics = val,
        }
        self.editor.form_modified = true;
    }

    fn commit_editor_draft_silently(&mut self) {
        if !self.editor.form_modified {
            return;
        }
        let Some(fid) = self.focused_id else {
            return;
        };
        let Some(base) = self.app.library().get(fid).map(|f| f.metadata.clone()) else {
            return;
        };
        if let Ok(updated) = self.editor.apply_onto(&base) {
            self.app
                .update_file_metadata(fid, updated, "Edit track tags");
            self.editor.form_modified = false;
            self.refresh_visible_ids();
        }
    }

    fn commit_editor_draft_for_save(&mut self) -> bool {
        if !self.editor.form_modified {
            return true;
        }
        let Some(fid) = self.focused_id else {
            return true;
        };
        let Some(base) = self.app.library().get(fid).map(|f| f.metadata.clone()) else {
            return true;
        };
        match self.editor.apply_onto(&base) {
            Ok(updated) => {
                self.app
                    .update_file_metadata(fid, updated, "Edit track tags");
                self.editor.form_modified = false;
                self.refresh_visible_ids();
                self.refresh_sidebar_facets();
                true
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                self.status_message = err;
                false
            }
        }
    }

    fn commit_editor_draft_with_feedback(&mut self) {
        let Some(fid) = self.focused_id else {
            return;
        };
        let Some(base) = self.app.library().get(fid).map(|f| f.metadata.clone()) else {
            return;
        };
        match self.editor.apply_onto(&base) {
            Ok(updated) => {
                if self
                    .app
                    .update_file_metadata(fid, updated, "Edit track tags")
                {
                    "Updated working tags (unsaved)".clone_into(&mut self.status_message);
                }
                self.editor.form_modified = false;
                self.refresh_visible_ids();
                self.refresh_sidebar_facets();
            }
            Err(err) => {
                self.last_error = Some(err);
            }
        }
    }

    fn apply_single_field_to_selection(&mut self, field: EditorField) {
        let ids = self.target_file_ids();
        if ids.is_empty() {
            return;
        }
        let mut patch = BatchFieldPatch::default();
        match field {
            EditorField::Title => patch.title = field_update_opt(&self.editor.title),
            EditorField::Artists => patch.artists = field_update_vec(&self.editor.artists),
            EditorField::Album => patch.album = field_update_opt(&self.editor.album),
            EditorField::AlbumArtists => {
                patch.album_artists = field_update_vec(&self.editor.album_artists);
            }
            EditorField::Genres => patch.genres = field_update_vec(&self.editor.genres),
            EditorField::Composers => patch.composers = field_update_vec(&self.editor.composers),
            EditorField::Publisher => patch.publisher = field_update_opt(&self.editor.publisher),
            EditorField::Copyright => patch.copyright = field_update_opt(&self.editor.copyright),
            EditorField::Comment => patch.comment = field_update_opt(&self.editor.comment),
            EditorField::ReleaseDate => match self.editor.release_date.trim() {
                "" => patch.release_date = FieldUpdate::Clear,
                raw => match ReleaseDate::parse(raw) {
                    Ok(date) => patch.release_date = FieldUpdate::Set(date),
                    Err(err) => {
                        self.last_error = Some(err.to_string());
                        return;
                    }
                },
            },
            _ => return,
        }

        let modified =
            self.app
                .apply_batch_patch(&ids, &patch, format!("Apply {field:?} to selection"));
        self.sync_editor_from_focused();
        self.refresh_visible_ids();
        self.status_message = format!("Applied field across {modified} file(s)");
    }

    fn apply_artwork_from_path(&mut self, path: &Path) {
        let ids = self.target_file_ids();
        if ids.is_empty() {
            self.last_error =
                Some("Select at least one audio file before attaching artwork".to_owned());
            return;
        }
        match load_artwork_from_path(path, None, String::new()) {
            Ok(art) => {
                let art_patch = BatchFieldPatch {
                    artworks: FieldUpdate::Set(vec![art]),
                    ..BatchFieldPatch::default()
                };
                let count = self
                    .app
                    .apply_batch_patch(&ids, &art_patch, "Replace album artwork");
                self.sync_editor_from_focused();
                self.refresh_visible_ids();
                self.status_message = format!("Updated album artwork on {count} file(s)");
            }
            Err(err) => {
                self.last_error = Some(err.to_string());
            }
        }
    }

    fn extract_focused_artwork(&mut self, dest: &Path) {
        let Some(art) = self
            .focused_file()
            .and_then(|f| f.metadata.artworks.first())
            .cloned()
        else {
            self.last_error = Some("Focused file has no embedded artwork to extract".to_owned());
            return;
        };
        match extract_artwork_to_path(&art, dest, true) {
            Ok(()) => {
                self.status_message = format!("Extracted artwork to {}", dest.display());
            }
            Err(err) => {
                self.last_error = Some(err.to_string());
            }
        }
    }

    fn remove_artwork_from_selection(&mut self) {
        let ids = self.target_file_ids();
        if ids.is_empty() {
            return;
        }
        let patch = BatchFieldPatch {
            artworks: FieldUpdate::Clear,
            ..BatchFieldPatch::default()
        };
        let count = self
            .app
            .apply_batch_patch(&ids, &patch, "Remove album artwork");
        self.sync_editor_from_focused();
        self.refresh_visible_ids();
        self.status_message = format!("Removed artwork on {count} file(s)");
    }

    /// Formats a compact live status string while saving modified files in the background.
    pub fn format_live_save_summary(&self) -> String {
        let pct = (self.save_processed.saturating_mul(100)) / self.save_total.max(1);
        if self.save_failed > 0 {
            format!(
                "Saving · {} / {} files ({pct}%) · {} error(s)",
                self.save_processed, self.save_total, self.save_failed
            )
        } else {
            format!(
                "Saving · {} / {} files ({pct}%)",
                self.save_processed, self.save_total
            )
        }
    }

    #[allow(clippy::too_many_lines)]
    fn start_async_save_ids(&mut self, filter_ids: Option<&[FileId]>) -> Task<Message> {
        if self.is_saving {
            return Task::none();
        }
        if self.active_modal == ActiveModal::DiffPreview {
            self.active_modal = ActiveModal::None;
        }

        let scope_set: Option<HashSet<FileId>> =
            filter_ids.map(|ids| ids.iter().copied().collect());
        let mut tag_jobs: Vec<SaveFileJob> = Vec::new();
        let mut rename_ids: Vec<FileId> = Vec::new();
        let mut dirty_id_set: HashSet<FileId> = HashSet::new();

        for file in self.app.library().all_files() {
            if let Some(ref allowed) = scope_set
                && !allowed.contains(&file.id)
            {
                continue;
            }
            if !file.has_unsaved_changes() {
                continue;
            }
            dirty_id_set.insert(file.id);
            if file.metadata != file.original_metadata {
                let needs_artwork_hydration = !file.artwork_loaded
                    && file.metadata.artworks == file.original_metadata.artworks;
                tag_jobs.push(SaveFileJob {
                    file_id: file.id,
                    path: file.path.clone(),
                    metadata: file.metadata.clone(),
                    snapshot: file.snapshot.clone(),
                    needs_artwork_hydration,
                });
            }
            if let Some(dest) = &file.pending_path
                && dest != &file.path
            {
                rename_ids.push(file.id);
            }
        }

        if tag_jobs.is_empty() && rename_ids.is_empty() {
            "No unsaved changes to write".clone_into(&mut self.status_message);
            return Task::none();
        }

        // Release any open playback handle if one of the files being saved is currently loaded.
        if let Some(playing_id) = self.playback.file_id
            && dirty_id_set.contains(&playing_id)
        {
            self.player.stop();
            self.playback = self.player.snapshot();
        }

        // If only filename renames are pending (no tag writes), execute directly.
        if tag_jobs.is_empty() {
            let (_preview, rename_report) = self.app.commit_pending_renames(&rename_ids);
            self.persist_saved_renames_to_cache(&rename_ids, &rename_report);
            self.sync_editor_from_focused();
            self.refresh_visible_ids();
            self.refresh_sidebar_facets();
            self.status_message = format!(
                "Saved 0 tag(s), renamed {} file(s), {} failure(s)",
                rename_report.succeeded, rename_report.failed
            );
            return Task::none();
        }

        self.save_cancel_flag.cancel();
        let cancel = CancellationFlag::new();
        self.save_cancel_flag = cancel.clone();
        self.save_generation = self.save_generation.wrapping_add(1);
        let job_gen = self.save_generation;

        self.is_saving = true;
        self.save_total = tag_jobs.len();
        self.save_processed = 0;
        self.save_succeeded = 0;
        self.save_failed = 0;
        self.save_first_error = None;
        self.save_rename_ids = rename_ids;
        self.scan_pulse_phase = 0.0;
        self.status_message = self.format_live_save_summary();

        let write_opts = self.app.config().write_options.clone();
        let is_network = self
            .app
            .library()
            .root()
            .is_some_and(|r| detect_storage_profile(r).is_network());
        let workers = if is_network { 2 } else { 4 };

        spawn_save_worker(tag_jobs, write_opts, workers, cancel, job_gen)
    }

    fn handle_save_batch_completed(&mut self, job_gen: u64, outcomes: Vec<SaveFileOutcome>) {
        if job_gen != self.save_generation {
            return;
        }

        let mut updated_for_cache: Vec<AudioFile> = Vec::new();
        let mut focused_touched = false;

        for outcome in outcomes {
            self.save_processed = self.save_processed.saturating_add(1);
            match outcome.result {
                Ok((saved_meta, new_snapshot)) => {
                    self.app
                        .mark_file_saved(outcome.file_id, &saved_meta, new_snapshot);
                    self.save_succeeded = self.save_succeeded.saturating_add(1);
                    self.cached_dirty_count = self.cached_dirty_count.saturating_sub(1);
                    if self.focused_id == Some(outcome.file_id) {
                        focused_touched = true;
                    }
                    if let Some(f) = self.app.library().get(outcome.file_id)
                        && !f.has_unsaved_changes()
                    {
                        updated_for_cache.push(f.clone());
                    }
                }
                Err(msg) => {
                    self.save_failed = self.save_failed.saturating_add(1);
                    if self.save_first_error.is_none() {
                        let name = outcome
                            .path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map_or_else(|| outcome.path.display().to_string(), str::to_owned);
                        let detail = msg.rsplit_once("': ").map_or(msg.as_str(), |(_, d)| d);
                        self.save_first_error = Some(format!("{name}: {detail}"));
                    }
                }
            }
        }

        if self.app.config().scan_perf.enable_local_cache
            && !updated_for_cache.is_empty()
            && let Some(cache) = &self.cache
            && let Some(root) = self.app.library().root().cloned()
        {
            let _ = cache.upsert_files(&root, &updated_for_cache);
            self.cache_entry_count = cache.entry_count().unwrap_or(self.cache_entry_count);
        }

        if focused_touched {
            self.sync_editor_from_focused();
        }
        self.status_message = self.format_live_save_summary();
    }

    fn handle_save_job_finished(&mut self, job_gen: u64, cancelled: bool) {
        if job_gen != self.save_generation {
            return;
        }
        self.is_saving = false;
        let rename_ids = std::mem::take(&mut self.save_rename_ids);

        let mut renamed_count = 0usize;
        let mut rename_failures = 0usize;
        if !cancelled && !rename_ids.is_empty() {
            let (_preview, rename_report) = self.app.commit_pending_renames(&rename_ids);
            renamed_count = rename_report.succeeded;
            rename_failures = rename_report.failed;
            self.persist_saved_renames_to_cache(&rename_ids, &rename_report);
        }

        self.sync_editor_from_focused();
        self.refresh_visible_ids();
        self.refresh_sidebar_facets();

        let total_failures = self.save_failed.saturating_add(rename_failures);
        if total_failures > 0 {
            let detail = self
                .save_first_error
                .clone()
                .unwrap_or_else(|| "one or more renames failed".to_owned());
            self.last_error = Some(format!("{total_failures} error(s) during save - {detail}"));
        }

        if cancelled {
            self.status_message = format!(
                "Save cancelled - saved {} of {} tag(s), {} failure(s)",
                self.save_succeeded, self.save_total, total_failures
            );
        } else {
            self.status_message = format!(
                "Saved {} tag(s), renamed {} file(s), {} failure(s)",
                self.save_succeeded, renamed_count, total_failures
            );
        }
    }

    fn persist_saved_renames_to_cache(
        &mut self,
        rename_ids: &[FileId],
        rename_report: &musictag_app::filesystem::BatchOperationReport,
    ) {
        if self.app.config().scan_perf.enable_local_cache
            && let Some(cache) = &self.cache
            && let Some(root) = self.app.library().root().cloned()
        {
            let old_paths: Vec<PathBuf> = rename_report
                .completed_renames
                .iter()
                .map(|r| r.from.clone())
                .collect();
            let _ = cache.remove_paths(&old_paths);

            let updated_files: Vec<AudioFile> = rename_ids
                .iter()
                .filter_map(|&id| self.app.library().get(id).cloned())
                .filter(|f| !f.has_unsaved_changes())
                .collect();
            let _ = cache.upsert_files(&root, &updated_files);
            self.cache_entry_count = cache.entry_count().unwrap_or(self.cache_entry_count);
        }
    }

    fn handle_modal_and_settings(&mut self, message: Message) {
        match message {
            Message::OpenModal(modal) => {
                self.commit_editor_draft_silently();
                self.active_modal = modal;
            }
            Message::OpenToolsTab(tab) => {
                self.commit_editor_draft_silently();
                self.tools_tab = tab;
                self.active_modal = ActiveModal::Tools;
            }
            Message::OpenSettingsTab(tab) => {
                self.commit_editor_draft_silently();
                self.settings_tab = tab;
                self.active_modal = ActiveModal::Settings;
            }
            Message::CloseModal => {
                self.active_modal = ActiveModal::None;
                self.open_menu = TopMenu::None;
            }
            Message::OpenExternalUrl(url) => {
                if url.starts_with("https://") {
                    open_url_in_browser(&url);
                    self.status_message = format!("Opened {url}");
                }
            }
            Message::ToolsTabSelected(tab) => self.tools_tab = tab,
            Message::SettingsTabSelected(tab) => self.settings_tab = tab,
            Message::TagPatternChanged(p) => self.tag_pattern = p,
            Message::ToggleFillOverwrite(v) => {
                self.fill_overwrite = v;
                self.app.config_mut().fill_tag.overwrite_existing = v;
            }
            Message::ExecuteFillFromFilename => self.run_fill_from_filename(),
            Message::RenamePatternChanged(p) => self.rename_pattern = p,
            Message::ExecuteStageRenames => self.run_stage_renames(),
            Message::ProcessCaseChanged(mode) => {
                self.process_case = mode;
                self.app.config_mut().process_fields.case_mode = mode;
            }
            Message::ProcessWhitespaceChanged(mode) => {
                self.process_whitespace = mode;
                self.app.config_mut().process_fields.whitespace_mode = mode;
            }
            Message::FindPatternChanged(p) => self.find_pattern = p,
            Message::ReplacePatternChanged(r) => self.replace_pattern = r,
            Message::ToggleFindRegex(v) => self.find_use_regex = v,
            Message::ExecuteTextProcessing => self.run_text_processing(),
            Message::CleanupScopeEntireLibrary(v) => self.cleanup_entire_library = v,
            Message::CleanupStripUrlsHandles(v) => {
                self.cleanup_options.strip_urls_and_handles = v;
            }
            Message::CleanupClearJunkCopyright(v) => {
                self.cleanup_options.clear_junk_copyright = v;
            }
            Message::CleanupStripArtistNumbers(v) => {
                self.cleanup_options.strip_artist_track_numbers = v;
            }
            Message::CleanupStripArtistTags(v) => {
                self.cleanup_options.strip_artist_prefix_tags = v;
            }
            Message::CleanupSplitArtistJam(v) => {
                self.cleanup_options.split_artist_song_jam = v;
            }
            Message::CleanupCompilationSplit(mode) => {
                self.cleanup_options.compilation_split = mode;
            }
            Message::CleanupClearComment(v) => self.cleanup_options.clear_comment = v,
            Message::CleanupClearCopyright(v) => self.cleanup_options.clear_copyright = v,
            Message::CleanupClearLyrics(v) => self.cleanup_options.clear_lyrics = v,
            other => self.handle_settings_message(other),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn handle_settings_message(&mut self, message: Message) {
        match message {
            Message::SettingThemeMode(mode) => {
                self.app.config_mut().theme = mode;
                self.sync_effective_theme();
                self.persist_config_silently();
            }
            Message::SettingDefaultDirChanged(raw) => {
                let trimmed = raw.trim();
                self.app.config_mut().default_directory = if trimmed.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(trimmed))
                };
                self.default_dir_input = raw;
            }
            Message::SettingRecursive(v) => self.app.config_mut().scan_recursive = v,
            Message::SettingShowHidden(v) => self.app.config_mut().show_hidden = v,
            Message::SettingFollowSymlinks(v) => self.app.config_mut().follow_symlinks = v,
            Message::SettingConfirmUnsaved(v) => self.app.config_mut().confirm_unsaved_on_exit = v,
            Message::SettingEnableLocalCache(v) => {
                self.app.config_mut().scan_perf.enable_local_cache = v;
            }
            Message::SettingAutoTuneNetwork(v) => {
                self.app.config_mut().scan_perf.auto_tune_network_shares = v;
            }
            Message::SettingLazyCoverArt(v) => {
                self.app.config_mut().scan_perf.lazy_cover_art = v;
            }
            Message::ClearMetadataCache => {
                self.shazam_session_cache.clear();
                if let Some(cache) = &self.cache {
                    match cache.clear_all() {
                        Ok(removed) => {
                            self.cache_entry_count = 0;
                            self.status_message = format!(
                                "Cleared {removed} cached metadata record(s) and Shazam lookup history"
                            );
                        }
                        Err(err) => self.last_error = Some(err.to_string()),
                    }
                }
            }
            Message::SettingId3v2Version(v) => {
                self.app.config_mut().write_options.id3v2_version = v;
            }
            Message::SettingWriteId3v1(v) => self.app.config_mut().write_options.write_id3v1 = v,
            Message::SettingPreserveUnknown(v) => {
                self.app.config_mut().write_options.preserve_unknown_fields = v;
            }
            Message::SettingPreserveMtime(v) => {
                self.app.config_mut().write_options.preserve_mtime = v;
            }
            Message::SettingAutoNumberStart(raw) => {
                if let Ok(n) = raw.trim().parse::<u32>()
                    && n >= 1
                {
                    self.app.config_mut().auto_number_start = n;
                }
                self.auto_number_start_input = raw;
            }
            Message::SettingAutoNumberSetTotal(v) => {
                self.app.config_mut().auto_number_set_total = v;
            }
            Message::SettingAutoNumberResetPerFolder(v) => {
                self.app.config_mut().auto_number_reset_per_folder = v;
            }
            Message::SettingFillOverwrite(v) => {
                self.fill_overwrite = v;
                self.app.config_mut().fill_tag.overwrite_existing = v;
            }
            Message::SettingFillWhitespace(mode) => {
                self.app.config_mut().fill_tag.whitespace_mode = mode;
            }
            Message::SettingFillTrim(v) => self.app.config_mut().fill_tag.trim_whitespace = v,
            Message::NewTagPatternDraftChanged(p) => self.new_tag_pattern_draft = p,
            Message::AddTagPatternPreset => {
                let pat = self.new_tag_pattern_draft.trim().to_owned();
                if !pat.is_empty() {
                    let list = &mut self.app.config_mut().tag_patterns;
                    if !list.contains(&pat) {
                        list.insert(0, pat.clone());
                    }
                    self.tag_pattern = pat;
                    self.new_tag_pattern_draft.clear();
                }
            }
            Message::RemoveTagPatternPreset(idx) => {
                let list = &mut self.app.config_mut().tag_patterns;
                if idx < list.len() {
                    list.remove(idx);
                }
            }
            Message::SelectTagPatternPreset(pat) => self.tag_pattern = pat,
            Message::SettingTrackPadWidth(w) => {
                self.app.config_mut().render_options.track_pad_width = w;
            }
            Message::SettingDiscPadWidth(w) => {
                self.app.config_mut().render_options.disc_pad_width = w;
            }
            Message::SettingExtensionCase(c) => {
                self.app.config_mut().render_options.extension_case = c;
            }
            Message::SettingIllegalCharReplacement(ch) => {
                self.app
                    .config_mut()
                    .render_options
                    .illegal_char_replacement = ch;
            }
            Message::SettingRenameWhitespace(mode) => {
                self.app.config_mut().render_options.whitespace_mode = mode;
            }
            Message::NewRenamePatternDraftChanged(p) => self.new_rename_pattern_draft = p,
            Message::AddRenamePatternPreset => {
                let pat = self.new_rename_pattern_draft.trim().to_owned();
                if !pat.is_empty() {
                    let list = &mut self.app.config_mut().rename_patterns;
                    if !list.contains(&pat) {
                        list.insert(0, pat.clone());
                    }
                    self.rename_pattern = pat;
                    self.new_rename_pattern_draft.clear();
                }
            }
            Message::RemoveRenamePatternPreset(idx) => {
                let list = &mut self.app.config_mut().rename_patterns;
                if idx < list.len() {
                    list.remove(idx);
                }
            }
            Message::SelectRenamePatternPreset(pat) => self.rename_pattern = pat,
            Message::SettingProcessCase(mode) => {
                self.process_case = mode;
                self.app.config_mut().process_fields.case_mode = mode;
            }
            Message::SettingProcessPreserveRoman(v) => {
                let upper = match self.app.config().process_fields.case_mode {
                    CaseMode::TitleCase {
                        uppercase_prepositions,
                        ..
                    } => uppercase_prepositions,
                    _ => false,
                };
                let mode = CaseMode::TitleCase {
                    uppercase_prepositions: upper,
                    preserve_roman_numerals: v,
                };
                self.process_case = mode;
                self.app.config_mut().process_fields.case_mode = mode;
            }
            Message::SettingProcessUppercasePreps(v) => {
                let roman = match self.app.config().process_fields.case_mode {
                    CaseMode::TitleCase {
                        preserve_roman_numerals,
                        ..
                    } => preserve_roman_numerals,
                    _ => true,
                };
                let mode = CaseMode::TitleCase {
                    uppercase_prepositions: v,
                    preserve_roman_numerals: roman,
                };
                self.process_case = mode;
                self.app.config_mut().process_fields.case_mode = mode;
            }
            Message::SettingProcessWhitespace(mode) => {
                self.process_whitespace = mode;
                self.app.config_mut().process_fields.whitespace_mode = mode;
            }
            Message::SettingProcessInsertSpaceBeforeCaps(v) => {
                self.app
                    .config_mut()
                    .process_fields
                    .insert_space_before_capitals = v;
            }
            Message::SettingProcessTrim(v) => self.app.config_mut().process_fields.trim = v,
            Message::SettingProcessFieldToggle(field, enabled) => {
                let pf = &mut self.app.config_mut().process_fields;
                match field {
                    TextTargetField::Title => pf.process_title = enabled,
                    TextTargetField::Artists => pf.process_artists = enabled,
                    TextTargetField::Album => pf.process_album = enabled,
                    TextTargetField::AlbumArtists => pf.process_album_artists = enabled,
                    TextTargetField::Genres => pf.process_genres = enabled,
                    TextTargetField::Composers => pf.process_composers = enabled,
                    TextTargetField::Comment => pf.process_comment = enabled,
                    TextTargetField::OriginalArtist
                    | TextTargetField::Copyright
                    | TextTargetField::Publisher => {}
                }
            }
            Message::SettingProcessFind(s) => {
                self.find_pattern.clone_from(&s);
                self.app.config_mut().process_fields.default_find = s;
            }
            Message::SettingProcessReplace(s) => {
                self.replace_pattern.clone_from(&s);
                self.app.config_mut().process_fields.default_replace = s;
            }
            Message::SettingProcessRegex(v) => {
                self.find_use_regex = v;
                self.app.config_mut().process_fields.use_regex = v;
            }
            Message::SettingProcessCaseSensitive(v) => {
                self.app.config_mut().process_fields.case_sensitive = v;
            }
            Message::SettingArtworkAutoType(v) => {
                self.app.config_mut().artwork.auto_detect_type_from_filename = v;
            }
            Message::SettingArtworkMaxDim(dim) => {
                self.app.config_mut().artwork.max_dimension_px = dim;
            }
            Message::SettingMusicBrainzContact(s) => {
                self.app.config_mut().providers.musicbrainz_contact = s;
            }
            Message::SettingAcoustIdKey(s) => {
                self.app.config_mut().providers.acoustid_api_key = s;
            }
            Message::SettingShazamApiKey(s) => {
                self.app.config_mut().providers.shazam_api_key = s;
            }
            Message::SettingShazamEndpoint(s) => {
                self.app.config_mut().providers.shazam_endpoint = s;
            }
            Message::SettingShazamFetchArtwork(v) => {
                self.app.config_mut().providers.shazam_fetch_artwork = v;
            }
            Message::SettingShazamOverwrite(v) => {
                self.app.config_mut().providers.shazam_overwrite_existing = v;
            }
            Message::SettingShazamAutoDiscover(v) => {
                self.app.config_mut().providers.shazam_auto_discover = v;
            }
            Message::ToggleShazamKeyVisibility => {
                self.shazam_key_visible = !self.shazam_key_visible;
            }
            Message::ResetSettingsDefaults => {
                let defaults = AppConfig::default();
                self.fill_overwrite = defaults.fill_tag.overwrite_existing;
                self.process_case = defaults.process_fields.case_mode;
                self.process_whitespace = defaults.process_fields.whitespace_mode;
                self.find_pattern.clear();
                self.replace_pattern.clear();
                self.find_use_regex = false;
                self.default_dir_input.clear();
                self.auto_number_start_input = defaults.auto_number_start.to_string();
                *self.app.config_mut() = defaults;
                self.sync_effective_theme();
                "Restored default settings (click Save Settings to persist)"
                    .clone_into(&mut self.status_message);
            }
            Message::SaveSettings => {
                self.persist_config_silently();
                self.active_modal = ActiveModal::None;
                "Settings saved".clone_into(&mut self.status_message);
            }
            _ => {}
        }
    }

    fn run_fill_from_filename(&mut self) {
        let ids = self.target_file_ids();
        let pat = match PatternTemplate::parse(&self.tag_pattern) {
            Ok(p) => p,
            Err(err) => {
                self.last_error = Some(err.to_string());
                return;
            }
        };
        let ws_mode = self.app.config().fill_tag.whitespace_mode;
        match self
            .app
            .apply_tags_from_filenames(&ids, &pat, self.fill_overwrite, ws_mode)
        {
            Ok(count) => {
                self.sync_editor_from_focused();
                self.refresh_visible_ids();
                self.active_modal = ActiveModal::None;
                self.status_message = format!("Filled tags from filenames for {count} file(s)");
            }
            Err(err) => self.last_error = Some(err.to_string()),
        }
    }

    fn run_stage_renames(&mut self) {
        let ids = self.target_file_ids();
        let pat = match PatternTemplate::parse(&self.rename_pattern) {
            Ok(p) => p,
            Err(err) => {
                self.last_error = Some(err.to_string());
                return;
            }
        };
        let opts = self.app.config().render_options.clone();
        match self.app.stage_rename_from_tags(&ids, &pat, &opts) {
            Ok(preview) => {
                let staged = preview.operations.len();
                let conflicts = preview.conflicts.len();
                self.refresh_visible_ids();
                if conflicts > 0 {
                    self.last_error = Some(format!(
                        "{conflicts} filename conflict(s) skipped - review Diff Preview before saving"
                    ));
                }
                self.active_modal = ActiveModal::None;
                self.status_message =
                    format!("Staged {staged} rename(s) ({conflicts} conflict(s)) - Save to commit");
            }
            Err(err) => self.last_error = Some(err.to_string()),
        }
    }

    fn run_text_processing(&mut self) {
        let ids = self.target_file_ids();
        let pf = self.app.config().process_fields.clone();
        let find_replace = if self.find_pattern.is_empty() {
            None
        } else {
            Some(musictag_core::FindReplaceRule {
                pattern: self.find_pattern.clone(),
                replacement: self.replace_pattern.clone(),
                use_regex: self.find_use_regex,
                case_sensitive: pf.case_sensitive,
            })
        };
        let opts = TextTransformOptions {
            find_replace,
            whitespace_mode: self.process_whitespace,
            insert_space_before_capitals: pf.insert_space_before_capitals,
            case_mode: self.process_case,
            trim: pf.trim,
        };
        let fields = pf.target_fields();
        if fields.is_empty() {
            self.last_error =
                Some("No target fields enabled in Settings -> Process Fields".to_owned());
            return;
        }
        match self.app.apply_text_transform_batch(&ids, &fields, &opts) {
            Ok(count) => {
                self.sync_editor_from_focused();
                self.refresh_visible_ids();
                self.active_modal = ActiveModal::None;
                self.status_message = format!("Processed text fields on {count} file(s)");
            }
            Err(err) => self.last_error = Some(err.to_string()),
        }
    }

    fn start_tag_cleanup(&mut self) -> Task<Message> {
        if self.is_cleaning || self.is_saving {
            return Task::none();
        }
        self.commit_editor_draft_silently();
        let ids: Vec<FileId> = if self.cleanup_entire_library {
            self.app
                .library()
                .all_files()
                .iter()
                .map(|f| f.id)
                .collect()
        } else {
            self.target_file_ids()
        };
        if ids.is_empty() {
            "No audio files loaded to clean up".clone_into(&mut self.status_message);
            return Task::none();
        }

        self.active_modal = ActiveModal::None;

        // Fast synchronous path for small batches (<= 250 files, finishes in < 5 ms).
        if ids.len() <= 250 {
            let count = self
                .app
                .apply_tag_cleanup_batch(&ids, &self.cleanup_options);
            self.sync_editor_from_focused();
            self.refresh_visible_ids();
            self.refresh_sidebar_facets();
            if count == 0 {
                "No junk tags or messy artist names matched the selected rules"
                    .clone_into(&mut self.status_message);
            } else {
                self.status_message = format!(
                    "Cleaned up tags on {count} file(s) - Preview Diff or press Ctrl+S to save"
                );
            }
            return Task::none();
        }

        // Large library (e.g. 50k-100k tracks): run in parallel across all CPU cores off the UI thread.
        self.cleanup_generation = self.cleanup_generation.wrapping_add(1);
        let job_gen = self.cleanup_generation;
        let total = ids.len();
        self.is_cleaning = true;
        self.cleanup_total = total;
        self.scan_pulse_phase = 0.0;
        self.status_message = format!("Cleaning tags across {total} files...");

        let snapshots: Vec<(FileId, TrackMetadata)> = ids
            .iter()
            .filter_map(|&id| self.app.library().get(id).map(|f| (id, f.metadata.clone())))
            .collect();
        let options = self.cleanup_options.clone();

        Task::perform(
            async move {
                let handle = std::thread::spawn(move || {
                    snapshots
                        .into_par_iter()
                        .filter_map(|(id, meta)| {
                            let (next, modified) = clean_track_metadata(&meta, &options);
                            modified.then_some((id, next))
                        })
                        .collect::<Vec<_>>()
                });
                handle.join().unwrap_or_default()
            },
            move |updates| Message::TagCleanupCompleted(job_gen, total, updates),
        )
    }

    fn handle_tag_cleanup_completed(
        &mut self,
        job_gen: u64,
        _total_checked: usize,
        updates: Vec<(FileId, TrackMetadata)>,
    ) {
        if job_gen != self.cleanup_generation {
            return;
        }
        self.is_cleaning = false;
        let count = self.app.apply_precomputed_metadata_changes(
            format!("Clean up tags on {} file(s)", updates.len()),
            updates,
        );
        self.sync_editor_from_focused();
        self.refresh_visible_ids();
        self.refresh_sidebar_facets();
        if count == 0 {
            "No junk tags or messy artist names matched the selected rules"
                .clone_into(&mut self.status_message);
        } else {
            self.status_message = format!(
                "Cleaned up tags on {count} file(s) - Preview Diff or press Ctrl+S to save"
            );
        }
    }

    fn sync_effective_theme(&mut self) {
        self.dark_mode = match self.app.config().theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => self.system_dark_mode,
        };
    }

    fn persist_config_silently(&self) {
        if let Some(store) = &self.config_store
            && let Err(err) = store.save(self.app.config())
        {
            tracing::warn!(error = %err, "failed to save MusicTag configuration");
        }
    }
}

fn send_blocking_retry(
    sender: &mut iced::futures::channel::mpsc::Sender<Message>,
    mut msg: Message,
) {
    loop {
        match sender.try_send(msg) {
            Err(err) if err.is_full() => {
                msg = err.into_inner();
                std::thread::sleep(Duration::from_millis(4));
            }
            Ok(()) | Err(_) => return,
        }
    }
}

fn map_keyboard_shortcut(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
    status: event::Status,
) -> Option<Message> {
    if modifiers.command() {
        if let keyboard::Key::Character(ch) = key {
            return match ch.as_str().to_ascii_lowercase().as_str() {
                "o" => Some(Message::OpenFolderRequested),
                "r" => Some(Message::RefreshLibrary),
                "s" => Some(Message::SaveRequested),
                "z" if modifiers.shift() => Some(Message::Redo),
                "z" => Some(Message::Undo),
                "y" => Some(Message::Redo),
                "a" if status == event::Status::Ignored => Some(Message::SelectAllVisible),
                _ => None,
            };
        }
    }

    if status == event::Status::Captured {
        return None;
    }

    match key {
        keyboard::Key::Named(keyboard::key::Named::F5) => Some(Message::RefreshLibrary),
        keyboard::Key::Named(keyboard::key::Named::Escape) => Some(Message::CloseModal),
        keyboard::Key::Named(keyboard::key::Named::ArrowUp) if modifiers.shift() => {
            Some(Message::ExtendSelection(-1))
        }
        keyboard::Key::Named(keyboard::key::Named::ArrowDown) if modifiers.shift() => {
            Some(Message::ExtendSelection(1))
        }
        keyboard::Key::Named(keyboard::key::Named::ArrowUp) => Some(Message::MoveFocus(-1)),
        keyboard::Key::Named(keyboard::key::Named::ArrowDown) => Some(Message::MoveFocus(1)),
        _ => None,
    }
}

fn opt_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn split_multi(raw: &str) -> Vec<String> {
    raw.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_opt_u32(label: &str, raw: &str) -> Result<Option<u32>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed
        .parse::<u32>()
        .map(Some)
        .map_err(|_| format!("Invalid {label} '{trimmed}': expected a positive integer"))
}

fn field_update_opt(raw: &str) -> FieldUpdate<String> {
    opt_string(raw).map_or(FieldUpdate::Clear, FieldUpdate::Set)
}

fn field_update_vec(raw: &str) -> FieldUpdate<Vec<String>> {
    let list = split_multi(raw);
    if list.is_empty() {
        FieldUpdate::Clear
    } else {
        FieldUpdate::Set(list)
    }
}

#[derive(Debug, Clone)]
struct SaveFileJob {
    file_id: FileId,
    path: PathBuf,
    metadata: TrackMetadata,
    snapshot: DiskSnapshot,
    needs_artwork_hydration: bool,
}

fn spawn_save_worker(
    jobs: Vec<SaveFileJob>,
    write_opts: WriteOptions,
    worker_count: usize,
    cancel: CancellationFlag,
    job_gen: u64,
) -> Task<Message> {
    Task::stream(iced::stream::channel(64, async move |mut sender| {
        std::thread::spawn(move || {
            let total = jobs.len();
            let workers = worker_count.clamp(1, 8).min(total.max(1));
            let next_idx = AtomicUsize::new(0);
            let (tx, rx) = std::sync::mpsc::channel::<SaveFileOutcome>();

            std::thread::scope(|scope| {
                for _ in 0..workers {
                    let jobs_ref = &jobs;
                    let opts_ref = &write_opts;
                    let next_ref = &next_idx;
                    let cancel_ref = &cancel;
                    let tx_worker = tx.clone();

                    scope.spawn(move || {
                        let engine = LoftyMetadataEngine::new();
                        loop {
                            if cancel_ref.is_cancelled() {
                                break;
                            }
                            let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                            let Some(job) = jobs_ref.get(idx) else {
                                break;
                            };

                            let mut meta = job.metadata.clone();
                            let outcome_res = if job.needs_artwork_hydration {
                                match engine.read_artworks(&job.path) {
                                    Ok(artworks) => {
                                        meta.artworks = artworks;
                                        engine
                                            .write_file(&job.path, &meta, &job.snapshot, opts_ref)
                                            .map(|snap| (meta, snap))
                                            .map_err(|e| e.to_string())
                                    }
                                    Err(err) => Err(format!(
                                        "failed to hydrate deferred artwork before save: {err}"
                                    )),
                                }
                            } else {
                                engine
                                    .write_file(&job.path, &meta, &job.snapshot, opts_ref)
                                    .map(|snap| (meta, snap))
                                    .map_err(|e| e.to_string())
                            };

                            let _ = tx_worker.send(SaveFileOutcome {
                                file_id: job.file_id,
                                path: job.path.clone(),
                                result: outcome_res,
                            });
                        }
                    });
                }

                // Drop original sender so rx terminates automatically once all workers finish.
                drop(tx);

                let mut batch: Vec<SaveFileOutcome> = Vec::with_capacity(16);
                let mut last_flush = Instant::now();
                while let Ok(item) = rx.recv() {
                    batch.push(item);
                    if batch.len() >= 16 || last_flush.elapsed() >= Duration::from_millis(150) {
                        let to_send = std::mem::take(&mut batch);
                        send_blocking_retry(
                            &mut sender,
                            Message::SaveBatchCompleted(job_gen, to_send),
                        );
                        last_flush = Instant::now();
                    }
                }
                if !batch.is_empty() {
                    send_blocking_retry(&mut sender, Message::SaveBatchCompleted(job_gen, batch));
                }
            });

            let was_cancelled = cancel.is_cancelled();
            send_blocking_retry(
                &mut sender,
                Message::SaveJobFinished(job_gen, was_cancelled),
            );
        });
    }))
}

fn spawn_free_lookup_worker(
    targets: Vec<(FileId, TrackLookupQuery)>,
    contact: String,
    fetch_artwork: bool,
    cancel: CancellationFlag,
    job_gen: u64,
) -> Task<Message> {
    Task::stream(iced::stream::channel(32, async move |mut sender| {
        std::thread::spawn(move || {
            let client = match FreeLookupClient::new(&contact) {
                Ok(c) => c,
                Err(err) => {
                    if let Some((first_id, _)) = targets.first() {
                        send_blocking_retry(
                            &mut sender,
                            Message::FreeLookupTrackCompleted(
                                job_gen,
                                *first_id,
                                Err(err.to_string()),
                            ),
                        );
                    }
                    send_blocking_retry(
                        &mut sender,
                        Message::FreeLookupJobFinished(job_gen, false),
                    );
                    return;
                }
            };

            let mut was_cancelled = false;
            for (file_id, query) in targets {
                if cancel.is_cancelled() {
                    was_cancelled = true;
                    break;
                }
                let outcome = client
                    .lookup_cancellable(&query, fetch_artwork, &|| cancel.is_cancelled())
                    .map(|opt| opt.map(Box::new))
                    .map_err(|e| e.to_string());
                if cancel.is_cancelled() {
                    was_cancelled = true;
                    break;
                }
                send_blocking_retry(
                    &mut sender,
                    Message::FreeLookupTrackCompleted(job_gen, file_id, outcome),
                );
            }

            send_blocking_retry(
                &mut sender,
                Message::FreeLookupJobFinished(job_gen, was_cancelled),
            );
        });
    }))
}

fn format_free_lookup_details(m: &TrackLookupMatch) -> String {
    let artist = m.artist.as_deref().unwrap_or("Unknown Artist");
    let title = m.title.as_deref().unwrap_or("Unknown Title");
    let mut summary = format!("{artist} - {title}");
    if let Some(album) = m.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        summary.push_str(" · ");
        summary.push_str(album);
    }
    if let Some(year) = m
        .release_date
        .as_deref()
        .map(str::trim)
        .filter(|s| s.len() >= 4)
        .map(|s| &s[..4])
    {
        summary.push_str(" (");
        summary.push_str(year);
        summary.push(')');
    }
    summary
}

fn spawn_shazam_worker(
    targets: Vec<(FileId, PathBuf)>,
    prov: musictag_app::ProviderConfig,
    contact: String,
    cache_for_worker: Option<LibraryCache>,
    cancel: CancellationFlag,
    job_gen: u64,
) -> Task<Message> {
    Task::stream(iced::stream::channel(32, async move |mut sender| {
        std::thread::spawn(move || {
            let client = match ShazamClient::new(
                &prov.shazam_api_key,
                Some(&prov.shazam_endpoint),
                &contact,
            ) {
                Ok(c) => c,
                Err(err) => {
                    if let Some((first_id, _)) = targets.first() {
                        send_blocking_retry(
                            &mut sender,
                            Message::ShazamTrackCompleted(job_gen, *first_id, Err(err.to_string())),
                        );
                    }
                    send_blocking_retry(&mut sender, Message::ShazamJobFinished(job_gen, false));
                    return;
                }
            };

            let mut was_cancelled = false;
            for (file_id, path) in targets {
                if cancel.is_cancelled() {
                    was_cancelled = true;
                    break;
                }
                let outcome = client
                    .recognize_and_enrich_cancellable(&path, prov.shazam_fetch_artwork, &|| {
                        cancel.is_cancelled()
                    })
                    .map(|opt| opt.map(Box::new))
                    .map_err(|e| e.to_string());
                let stop_for_account_err = outcome
                    .as_ref()
                    .err()
                    .is_some_and(|msg| is_fatal_account_error(msg));
                if cancel.is_cancelled() {
                    was_cancelled = true;
                    break;
                }
                if let Some(ref c) = cache_for_worker {
                    persist_shazam_cache_outcome(c, &path, &outcome);
                }
                send_blocking_retry(
                    &mut sender,
                    Message::ShazamTrackCompleted(job_gen, file_id, outcome),
                );
                if stop_for_account_err {
                    break;
                }
            }

            send_blocking_retry(
                &mut sender,
                Message::ShazamJobFinished(job_gen, was_cancelled),
            );
        });
    }))
}

fn format_shazam_match_details(m: &ShazamMatch) -> String {
    let artist = m.artist.as_deref().unwrap_or("Unknown Artist");
    let title = m.title.as_deref().unwrap_or("Unknown Title");
    let mut summary = format!("{artist} - {title}");
    if let Some(album) = m.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        summary.push_str(" · ");
        summary.push_str(album);
    }
    if let Some(year) = m
        .release_date
        .as_deref()
        .map(str::trim)
        .filter(|s| s.len() >= 4)
        .map(|s| &s[..4])
    {
        summary.push_str(" (");
        summary.push_str(year);
        summary.push(')');
    }
    summary
}

fn persist_shazam_cache_outcome(
    cache: &LibraryCache,
    path: &Path,
    outcome: &Result<Option<Box<ShazamRecognition>>, String>,
) {
    match outcome {
        Ok(Some(rec)) => {
            if let Ok(json) = serde_json::to_string(&rec.best_match) {
                let _ = cache.put_shazam_json(path, Some(&json));
            }
        }
        Ok(None) => {
            let _ = cache.put_shazam_json(path, None);
        }
        Err(_) => {}
    }
}

fn detect_os_places() -> Vec<(String, PathBuf)> {
    let mut places = Vec::new();
    if let Some(dirs) = directories::UserDirs::new() {
        if let Some(audio) = dirs.audio_dir()
            && audio.is_dir()
        {
            places.push(("Music".to_owned(), audio.to_path_buf()));
        }
        if let Some(downloads) = dirs.download_dir()
            && downloads.is_dir()
        {
            places.push(("Downloads".to_owned(), downloads.to_path_buf()));
        }
    }
    places
}

fn friendly_disconnected_message(path: &Path) -> String {
    let label = friendly_folder_name(path);
    let raw = path.to_string_lossy();
    if raw.contains("/gvfs/") || raw.contains("/.gvfs/") || raw.starts_with("\\\\") {
        format!("Share not connected ({label}) - waiting for connection...")
    } else {
        format!("Folder unavailable ({label}) - waiting for drive...")
    }
}

fn format_friendly_scan_error(raw_err: &str) -> String {
    let detail = raw_err
        .rsplit_once("': ")
        .map_or(raw_err, |(_, tail)| tail.trim());
    if detail.eq_ignore_ascii_case("directory does not exist") {
        "Folder not found - check that the drive or share is connected".to_owned()
    } else {
        format!("Could not scan folder: {detail}")
    }
}

fn open_url_in_browser(url: &str) {
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}

/// Formats a full directory path into a clean, Nautilus-style display path for headers.
///
/// Examples:
/// - `/run/user/1000/gvfs/smb-share:server=nas.local,share=music` -> `smb://nas.local/music`
/// - `/run/user/1000/gvfs/smb-share:server=nas.local,share=music/Hip-Hop` -> `smb://nas.local/music/Hip-Hop`
/// - `/run/user/1000/gvfs/sftp:host=nas.local,user=alex/music` -> `sftp://nas.local/music`
/// - `/home/<user>/Music` -> `~/Music`
pub fn friendly_display_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(after_gvfs) = raw
        .split_once("/gvfs/")
        .or_else(|| raw.split_once("/.gvfs/"))
        .map(|(_, rest)| rest)
    {
        let (mount_seg, subpath) = match after_gvfs.split_once('/') {
            Some((m, sub)) => (m, sub),
            None => (after_gvfs, ""),
        };
        if let Some((raw_scheme, params)) = mount_seg.split_once(':')
            && params.contains('=')
        {
            let scheme = match raw_scheme {
                "smb-share" => "smb",
                "dav+sd" => "dav",
                other => other,
            };
            let mut server = None;
            let mut share = None;
            for part in params.split(',') {
                if let Some((k, v)) = part.split_once('=') {
                    match k {
                        "server" | "host" => server = Some(v),
                        "share" | "prefix" => share = Some(v.trim_matches('/')),
                        _ => {}
                    }
                }
            }
            if let Some(srv) = server {
                let mut uri = format!("{scheme}://{srv}");
                if let Some(sh) = share
                    && !sh.is_empty()
                {
                    uri.push('/');
                    uri.push_str(sh);
                }
                let trimmed_sub = subpath.trim_start_matches('/');
                if !trimmed_sub.is_empty() {
                    uri.push('/');
                    uri.push_str(trimmed_sub);
                }
                return uri;
            }
        }
    }

    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rel) = raw.strip_prefix(&home)
        && (rel.is_empty() || rel.starts_with('/'))
    {
        return format!("~{rel}");
    }

    raw.into_owned()
}

/// Formats a directory path into a clean, compact display label.
///
/// Prettifies GNOME GVFS mount names such as `smb-share:server=nas.local,share=music`
/// into `nas.local / music` so sidebars and window titles stay readable.
pub fn friendly_folder_name(path: &Path) -> String {
    let Some(raw_name) = path.file_name().and_then(|n| n.to_str()) else {
        return path.display().to_string();
    };

    if let Some((scheme, params)) = raw_name.split_once(':')
        && params.contains('=')
    {
        let mut server = None;
        let mut share = None;
        for part in params.split(',') {
            if let Some((k, v)) = part.split_once('=') {
                match k {
                    "server" | "host" => server = Some(v),
                    "share" | "prefix" => share = Some(v.trim_start_matches('/')),
                    _ => {}
                }
            }
        }
        match (server, share) {
            (Some(srv), Some(sh)) if !sh.is_empty() => return format!("{srv} / {sh}"),
            (Some(srv), _) => return format!("{srv} ({scheme})"),
            _ => {}
        }
    }

    raw_name.to_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use musictag_app::QuickFilter;
    use musictag_core::{AudioFormat, AudioProperties, DiskSnapshot, TagFormat, TrackNumber};

    use super::*;

    fn sample_audio_file(id: u64, title: &str, artist: &str, track: u32) -> AudioFile {
        AudioFile::new(
            FileId(id),
            PathBuf::from(format!("/music/{track:02} - {title}.flac")),
            AudioFormat::Flac,
            Some(TagFormat::VorbisComments),
            AudioProperties {
                duration_ms: 210_000,
                ..AudioProperties::default()
            },
            TrackMetadata {
                title: Some(title.to_owned()),
                artists: vec![artist.to_owned()],
                album: Some("Northern Lights".to_owned()),
                track: TrackNumber {
                    number: Some(track),
                    total: Some(2),
                },
                ..TrackMetadata::default()
            },
            DiskSnapshot::default(),
        )
    }

    #[test]
    fn headless_gui_state_transitions_selection_edit_undo_and_filters() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.load_scanned_files(
            PathBuf::from("/music"),
            vec![
                sample_audio_file(1, "Northern Lights", "The Signals", 1),
                sample_audio_file(2, "After Hours", "The Signals", 2),
            ],
        );

        assert_eq!(gui.visible_ids, vec![FileId(1), FileId(2)]);
        assert_eq!(gui.focused_id, Some(FileId(1)));
        assert_eq!(gui.editor.title, "Northern Lights");

        // Edit title via Elm messages
        let _ = gui.update(Message::EditorFieldChanged(
            EditorField::Title,
            "Midnight Signal".to_owned(),
        ));
        let _ = gui.update(Message::ApplyEditorChanges);
        assert_eq!(gui.app.library().dirty_count(), 1);
        assert_eq!(
            gui.app
                .library()
                .get(FileId(1))
                .expect("f1")
                .metadata
                .title
                .as_deref(),
            Some("Midnight Signal")
        );

        // Quick filter to ModifiedOnly shows only FileId(1)
        let _ = gui.update(Message::QuickFilterSelected(QuickFilter::ModifiedOnly));
        assert_eq!(gui.visible_ids, vec![FileId(1)]);

        // Undo restores clean state
        let _ = gui.update(Message::Undo);
        assert_eq!(gui.app.library().dirty_count(), 0);
        assert_eq!(gui.visible_ids, Vec::<FileId>::new());

        // Default ThemeMode::System follows live OS theme changes
        assert_eq!(gui.app.config().theme, ThemeMode::System);
        let _ = gui.update(Message::SystemThemeDetected(iced::theme::Mode::Light));
        assert!(!gui.dark_mode);
        let _ = gui.update(Message::SystemThemeDetected(iced::theme::Mode::Dark));
        assert!(gui.dark_mode);

        // Explicit ToggleTheme pins Light and ignores OS theme changes until System is re-enabled
        let _ = gui.update(Message::ToggleTheme);
        assert!(!gui.dark_mode);
        let _ = gui.update(Message::SystemThemeDetected(iced::theme::Mode::Dark));
        assert!(!gui.dark_mode);
        let _ = gui.update(Message::SettingThemeMode(ThemeMode::System));
        assert!(gui.dark_mode);
    }

    #[test]
    fn friendly_folder_name_prettifies_gvfs_mounts_and_preserves_local_names() {
        assert_eq!(
            friendly_folder_name(Path::new(
                "/run/user/1000/gvfs/smb-share:server=nas.local,share=music"
            )),
            "nas.local / music"
        );
        assert_eq!(
            friendly_folder_name(Path::new(
                "/run/user/1000/gvfs/sftp:host=nas.local,user=alex"
            )),
            "nas.local (sftp)"
        );
        assert_eq!(friendly_folder_name(Path::new("/home/alex/Music")), "Music");
        assert_eq!(
            friendly_display_path(Path::new(
                "/run/user/1000/gvfs/smb-share:server=nas.local,share=music"
            )),
            "smb://nas.local/music"
        );
        assert_eq!(
            friendly_display_path(Path::new(
                "/run/user/1000/gvfs/smb-share:server=nas.local,share=music/Hip-Hop/90s"
            )),
            "smb://nas.local/music/Hip-Hop/90s"
        );
        assert_eq!(
            friendly_display_path(Path::new(
                "/run/user/1000/gvfs/sftp:host=nas.local,user=alex/audio"
            )),
            "sftp://nas.local/audio"
        );
    }

    #[test]
    fn live_scan_summary_and_pulse_tick_do_not_expose_raw_paths_or_close_menus() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.is_scanning = true;
        gui.open_menu = TopMenu::File;
        gui.scan_storage_badge = Some("gvfs".to_owned());
        gui.scan_dirs_visited = 24;
        gui.scan_processed = 128;
        gui.scan_cache_hits = 64;

        let _ = gui.update(Message::ScanActivityTick);
        assert_eq!(gui.open_menu, TopMenu::File);
        assert!(gui.scan_pulse_phase > 0.0);

        let summary = gui.format_live_scan_summary();
        assert_eq!(
            summary,
            "Scanning (gvfs) · 24 folders · 128 files · 64 cached"
        );

        gui.scan_discovery_done = true;
        gui.scan_discovered = 256;
        assert_eq!(
            gui.format_live_scan_summary(),
            "Scanning (gvfs) · 128 / 256 files (50%) · 64 cached"
        );
    }

    #[test]
    fn shazam_prompts_settings_when_key_missing_and_applies_match_undoably() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        let mut blank_track = sample_audio_file(1, "", "", 1);
        blank_track.metadata.title = Some("   ".to_owned());
        blank_track.metadata.artists = vec!["          ".to_owned()];
        blank_track.metadata.album = None;
        blank_track.original_metadata = blank_track.metadata.clone();
        gui.load_scanned_files(PathBuf::from("/music"), vec![blank_track]);
        // Whitespace-only tags are stripped in EditorDraft so form cursors always start on the left
        assert_eq!(gui.editor.title, "");
        assert_eq!(gui.editor.artists, "");

        // Without API key -> shows Shazam API key alert dialog & status bar alert
        let _ = gui.update(Message::IdentifyWithShazam);
        assert_eq!(gui.active_modal, ActiveModal::ShazamKeyRequired);
        assert_eq!(
            gui.last_error.as_deref(),
            Some("An API key is needed for Shazam to work")
        );

        // Configure key & simulate Shazam recognition callback
        let _ = gui.update(Message::SettingShazamApiKey("test-key".to_owned()));
        gui.is_shazaming = true;
        gui.shazam_generation = 1;
        gui.shazam_total = 1;
        let rec = ShazamRecognition {
            best_match: musictag_providers::ShazamMatch {
                title: Some("CHANEL".to_owned()),
                artist: Some("Tyla".to_owned()),
                album: Some("TYLA".to_owned()),
                genre: Some("Pop".to_owned()),
                release_date: Some("2025".to_owned()),
                ..musictag_providers::ShazamMatch::default()
            },
            all_matches: Vec::new(),
            artwork: None,
        };
        let _ = gui.update(Message::ShazamTrackCompleted(
            1,
            FileId(1),
            Ok(Some(Box::new(rec))),
        ));
        let _ = gui.update(Message::ShazamJobFinished(1, false));

        assert!(!gui.is_shazaming);
        assert_eq!(gui.editor.title, "CHANEL");
        assert_eq!(gui.editor.artists, "Tyla");
        assert_eq!(gui.editor.album, "TYLA");
        assert_eq!(gui.app.library().dirty_count(), 1);
        assert!(matches!(
            gui.shazam_card,
            Some(ShazamCardStatus::Matched {
                file_id: FileId(1),
                ref details,
                ..
            }) if details == "Tyla - CHANEL · TYLA (2025)"
        ));

        // Dismissing the inline Shazam card clears it cleanly
        let _ = gui.update(Message::DismissShazamCard);
        assert!(gui.shazam_card.is_none());

        // Undo cleanly reverts Shazam edit
        let _ = gui.update(Message::Undo);
        assert_eq!(gui.editor.title, "");
        assert_eq!(gui.app.library().dirty_count(), 0);
        assert_eq!(gui.missing_tags_count(), 1);
        assert_eq!(gui.missing_tags_file_ids(), vec![FileId(1)]);

        // Toggle auto-discover setting cleanly updates config
        let _ = gui.update(Message::SettingShazamAutoDiscover(true));
        assert!(gui.app.config().providers.shazam_auto_discover);

        // Errors stay visible on the status bar even after ShazamJobFinished arrives
        gui.is_shazaming = true;
        gui.shazam_generation = 2;
        gui.shazam_total = 1;
        gui.shazam_completed = 0;
        gui.shazam_matched = 0;
        gui.shazam_failed = 0;
        gui.shazam_last_error = None;
        let _ = gui.update(Message::ShazamTrackCompleted(
            2,
            FileId(1),
            Err(
                "Missing or invalid Shazam API key - check Settings -> Artwork & Online".to_owned(),
            ),
        ));
        let _ = gui.update(Message::ShazamJobFinished(2, false));
        assert!(!gui.is_shazaming);
        assert_eq!(
            gui.last_error.as_deref(),
            Some("Missing or invalid Shazam API key - check Settings -> Artwork & Online")
        );

        // Clicking IdentifyWithShazam again on the already-matched track uses the session cache (0 API credits)
        let prev_gen = gui.shazam_generation;
        let _ = gui.update(Message::IdentifyWithShazam);
        assert!(!gui.is_shazaming);
        assert_eq!(gui.shazam_generation, prev_gen);
        assert!(gui.status_message.contains("0 API credits"));
    }

    #[test]
    fn bulk_tag_cleanup_cleans_spam_and_artists_and_is_undoable() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        let mut spam_file = sample_audio_file(1, "If I Go - Ella Eyre", "Various", 1);
        spam_file.metadata.album = Some("Now House [example.com]".to_owned());
        spam_file.metadata.copyright = Some("©EX-RG".to_owned());
        spam_file.metadata.comment = Some("example.com".to_owned());
        spam_file.metadata.lyrics = Some("example.com".to_owned());
        spam_file.original_metadata = spam_file.metadata.clone();

        let mut numbered_artist = sample_audio_file(2, "Hot", "01. Inna feat. Bob Taylor", 2);
        numbered_artist.original_metadata = numbered_artist.metadata.clone();

        gui.load_scanned_files(PathBuf::from("/music"), vec![spam_file, numbered_artist]);

        let _ = gui.update(Message::ExecuteTagCleanup);
        assert_eq!(gui.app.library().dirty_count(), 2);

        let f1 = gui.app.library().get(FileId(1)).expect("f1");
        assert_eq!(f1.metadata.title.as_deref(), Some("If I Go"));
        assert_eq!(f1.metadata.artists, vec!["Ella Eyre"]);
        assert_eq!(f1.metadata.album.as_deref(), Some("Now House"));
        assert_eq!(f1.metadata.copyright, None);
        assert_eq!(f1.metadata.comment, None);
        assert_eq!(f1.metadata.lyrics, None);

        let f2 = gui.app.library().get(FileId(2)).expect("f2");
        assert_eq!(f2.metadata.artists, vec!["Inna feat. Bob Taylor"]);

        let _ = gui.update(Message::Undo);
        assert_eq!(gui.app.library().dirty_count(), 0);
    }

    #[test]
    fn disconnected_share_shows_friendly_message_and_tracks_reconnect_target() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        let missing_gvfs =
            PathBuf::from("/run/user/1000/gvfs/smb-share:server=nas.local,share=music");
        let _ = gui.update(Message::OpenRecentFolder(missing_gvfs.clone()));

        assert!(!gui.is_scanning);
        assert_eq!(gui.disconnected_root.as_ref(), Some(&missing_gvfs));
        assert_eq!(
            gui.status_message,
            "Share not connected (nas.local / music) - waiting for connection..."
        );
        assert!(!gui.status_message.contains("/run/user/"));
    }

    #[test]
    fn free_lookup_fills_metadata_without_api_key_and_shows_source_card() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        let mut track = sample_audio_file(1, "", "", 1);
        track.metadata.title = None;
        track.metadata.artists.clear();
        track.metadata.album = None;
        track.original_metadata = track.metadata.clone();
        gui.load_scanned_files(PathBuf::from("/music"), vec![track]);

        // Simulate a Free Lookup match with NO Shazam API key configured
        gui.is_shazaming = true;
        gui.lookup_is_free = true;
        gui.shazam_generation = 1;
        gui.shazam_total = 1;
        let res = FreeLookupResult {
            best_match: TrackLookupMatch {
                source: musictag_providers::LookupSource::MusicBrainz,
                confidence: 96,
                title: Some("Midnight City".to_owned()),
                artist: Some("M83".to_owned()),
                album: Some("Hurry Up, We're Dreaming".to_owned()),
                album_artist: Some("M83".to_owned()),
                genre: Some("Electronic".to_owned()),
                release_date: Some("2011-10-18".to_owned()),
                track_number: Some(2),
                track_total: Some(22),
                disc_number: None,
                disc_total: None,
                bpm: None,
                isrc: None,
                publisher: None,
                cover_art_url: None,
                musicbrainz_recording_id: Some("rec-1".to_owned()),
                musicbrainz_release_id: Some("rel-1".to_owned()),
                duration_ms: Some(244_000),
            },
            artwork: None,
        };
        let _ = gui.update(Message::FreeLookupTrackCompleted(
            1,
            FileId(1),
            Ok(Some(Box::new(res))),
        ));
        let _ = gui.update(Message::FreeLookupJobFinished(1, false));

        assert!(!gui.is_shazaming);
        assert_eq!(gui.editor.title, "Midnight City");
        assert_eq!(gui.editor.artists, "M83");
        assert_eq!(gui.editor.album, "Hurry Up, We're Dreaming");
        assert!(matches!(
            gui.shazam_card,
            Some(ShazamCardStatus::Matched {
                file_id: FileId(1),
                is_free: true,
                ref headline,
                ..
            }) if headline == "Matched via MusicBrainz (Free)"
        ));
    }

    #[test]
    fn find_info_on_untitled_song_never_activates_shazam_even_with_api_key() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        let _ = gui.update(Message::SettingShazamApiKey("configured-key".to_owned()));

        // Completely untitled track with generic filename (no usable text hint)
        let mut untitled = sample_audio_file(1, "", "", 1);
        untitled.path = PathBuf::from("/music/Track_01.mp3");
        untitled.metadata.title = None;
        untitled.metadata.artists.clear();
        untitled.metadata.album = None;
        untitled.original_metadata = untitled.metadata.clone();
        gui.load_scanned_files(PathBuf::from("/music"), vec![untitled]);

        let _ = gui.update(Message::FindTrackInfoFree);

        // Must NOT start Shazam; must stay free-only and show NoMatch card with optional Try Shazam button
        assert!(!gui.is_shazaming);
        assert!(matches!(
            gui.shazam_card,
            Some(ShazamCardStatus::NoMatch {
                file_id: FileId(1),
                is_free: true,
                from_cache: false,
            })
        ));
    }

    #[test]
    fn save_button_commits_draft_or_surfaces_validation_error() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.load_scanned_files(
            PathBuf::from("/music"),
            vec![sample_audio_file(1, "Original", "Artist", 1)],
        );

        // Invalid BPM prevents saving and surfaces a clear error
        let _ = gui.update(Message::EditorFieldChanged(
            EditorField::Bpm,
            "not-a-number".to_owned(),
        ));
        let _ = gui.update(Message::SaveRequested);
        assert!(gui.last_error.is_some());
        assert!(gui.editor.form_modified);

        // Valid edit is committed from the editor draft when Save is clicked
        let _ = gui.update(Message::EditorFieldChanged(EditorField::Bpm, String::new()));
        let _ = gui.update(Message::EditorFieldChanged(
            EditorField::Title,
            "Updated Title".to_owned(),
        ));
        let _ = gui.update(Message::SaveRequested);
        assert!(!gui.editor.form_modified);
        assert_eq!(
            gui.app
                .library()
                .get(FileId(1))
                .expect("f1")
                .metadata
                .title
                .as_deref(),
            Some("Updated Title")
        );
    }

    #[test]
    fn async_save_streams_progress_updates_cached_counts_and_supports_cancel() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.load_scanned_files(
            PathBuf::from("/music"),
            vec![
                sample_audio_file(1, "Track One", "Artist", 1),
                sample_audio_file(2, "Track Two", "Artist", 2),
            ],
        );

        // Stage edits on both tracks
        let mut m1 = gui
            .app
            .library()
            .get(FileId(1))
            .expect("f1")
            .metadata
            .clone();
        m1.title = Some("Track One Clean".to_owned());
        gui.app
            .update_file_metadata(FileId(1), m1.clone(), "Clean 1");
        let mut m2 = gui
            .app
            .library()
            .get(FileId(2))
            .expect("f2")
            .metadata
            .clone();
        m2.title = Some("Track Two Clean".to_owned());
        gui.app.update_file_metadata(FileId(2), m2, "Clean 2");
        gui.refresh_visible_ids();
        assert_eq!(gui.cached_dirty_count, 2);

        // Limited diff preview returns total count without cloning more than limit
        let (total_dirty, first_one) = gui.app.pending_diffs_limited(1);
        assert_eq!(total_dirty, 2);
        assert_eq!(first_one.len(), 1);

        // Simulate async save starting and streaming batch 1, then cancelling before batch 2
        let _ = gui.update(Message::SaveRequested);
        assert!(gui.is_saving);
        assert_eq!(gui.save_total, 2);
        let job_gen = gui.save_generation;

        let _ = gui.update(Message::SaveBatchCompleted(
            job_gen,
            vec![SaveFileOutcome {
                file_id: FileId(1),
                path: PathBuf::from("/music/01 - Track One.flac"),
                result: Ok((m1, DiskSnapshot::default())),
            }],
        ));
        assert_eq!(gui.save_processed, 1);
        assert_eq!(gui.save_succeeded, 1);
        assert_eq!(gui.cached_dirty_count, 1);

        let _ = gui.update(Message::CancelSave);
        let _ = gui.update(Message::SaveJobFinished(job_gen, true));
        assert!(!gui.is_saving);
        assert_eq!(gui.cached_dirty_count, 1);
        assert!(gui.status_message.contains("Save cancelled"));
    }

    #[test]
    fn large_cleanup_completion_applies_atomically_and_is_undoable() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.load_scanned_files(
            PathBuf::from("/music"),
            vec![sample_audio_file(1, "Song [example.com]", "Artist", 1)],
        );
        gui.is_cleaning = true;
        gui.cleanup_generation = 7;

        let mut cleaned = gui
            .app
            .library()
            .get(FileId(1))
            .expect("f1")
            .metadata
            .clone();
        cleaned.title = Some("Song".to_owned());
        let _ = gui.update(Message::TagCleanupCompleted(
            7,
            1,
            vec![(FileId(1), cleaned)],
        ));

        assert!(!gui.is_cleaning);
        assert_eq!(gui.cached_dirty_count, 1);
        assert_eq!(
            gui.app
                .library()
                .get(FileId(1))
                .expect("f1")
                .metadata
                .title
                .as_deref(),
            Some("Song")
        );

        let _ = gui.update(Message::Undo);
        assert_eq!(gui.cached_dirty_count, 0);
    }

    #[test]
    fn clicking_diff_item_syncs_tag_editor_to_that_exact_song() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.load_scanned_files(
            PathBuf::from("/music"),
            vec![
                sample_audio_file(1, "My Love Is Like Wo", "Mya", 1),
                sample_audio_file(2, "All She Wants To Do Is Dance", "Don Henley", 2),
            ],
        );
        let _ = gui.update(Message::OpenModal(ActiveModal::DiffPreview));
        assert_eq!(gui.focused_id, Some(FileId(1)));
        assert_eq!(gui.editor.title, "My Love Is Like Wo");

        // Clicking row 2 in Diff Preview immediately updates the Tag Editor on the right
        let _ = gui.update(Message::SelectDiffFile(FileId(2), false));
        assert_eq!(gui.focused_id, Some(FileId(2)));
        assert_eq!(gui.editor.title, "All She Wants To Do Is Dance");
        assert_eq!(gui.editor.artists, "Don Henley");
        assert_eq!(gui.active_modal, ActiveModal::DiffPreview);

        // Clicking "Edit" focuses the song and closes the Diff Preview modal
        let _ = gui.update(Message::SelectDiffFile(FileId(2), true));
        assert_eq!(gui.active_modal, ActiveModal::None);
        assert_eq!(gui.focused_id, Some(FileId(2)));
    }

    #[test]
    fn save_selected_only_queues_focused_track_not_other_dirty_files() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.load_scanned_files(
            PathBuf::from("/music"),
            vec![
                sample_audio_file(1, "Track One", "Artist", 1),
                sample_audio_file(2, "Track Two", "Artist", 2),
                sample_audio_file(3, "Track Three", "Artist", 3),
            ],
        );

        // Make all 3 tracks dirty (simulating bulk cleanup with pending diff)
        for fid in [FileId(1), FileId(2), FileId(3)] {
            let mut m = gui.app.library().get(fid).expect("file").metadata.clone();
            m.comment = Some("updated".to_owned());
            gui.app.update_file_metadata(fid, m, "Dirty");
        }
        gui.refresh_visible_ids();
        assert_eq!(gui.cached_dirty_count, 3);

        // Click Edit on track 2, edit title, and click Tag Editor "Save" (Message::SaveSelected)
        let _ = gui.update(Message::SelectDiffFile(FileId(2), true));
        let _ = gui.update(Message::EditorFieldChanged(
            EditorField::Title,
            "Track Two Edited".to_owned(),
        ));
        let _ = gui.update(Message::SaveSelected);

        // Must ONLY queue 1 track (FileId(2)), NOT all 3 dirty tracks
        assert!(gui.is_saving);
        assert_eq!(gui.save_total, 1);
    }

    #[test]
    fn shift_arrow_shift_click_and_context_menu_copy_paste_work_cleanly() {
        let mut gui = MusicTagGui::with_config(AppConfig::default(), None);
        gui.load_scanned_files(
            PathBuf::from("/music"),
            vec![
                sample_audio_file(1, "Song 1", "Artist A", 1),
                sample_audio_file(2, "Song 2", "Artist B", 2),
                sample_audio_file(3, "Song 3", "Artist C", 3),
                sample_audio_file(4, "Song 4", "Artist D", 4),
            ],
        );

        // Start at Song 1, Shift+ArrowDown twice -> selects 1, 2, 3
        let _ = gui.update(Message::ExtendSelection(1));
        let _ = gui.update(Message::ExtendSelection(1));
        assert_eq!(gui.selected_ids.len(), 3);
        assert!(gui.selected_ids.contains(&FileId(1)));
        assert!(gui.selected_ids.contains(&FileId(2)));
        assert!(gui.selected_ids.contains(&FileId(3)));
        assert_eq!(gui.focused_id, Some(FileId(3)));

        // Shift+ArrowUp shrinks back to 1, 2
        let _ = gui.update(Message::ExtendSelection(-1));
        assert_eq!(gui.selected_ids.len(), 2);
        assert!(!gui.selected_ids.contains(&FileId(3)));

        // Right-clicking an already-selected track preserves the multi-selection
        let _ = gui.update(Message::OpenRowContextMenu(FileId(2)));
        assert_eq!(gui.selected_ids.len(), 2);
        assert!(gui.context_menu.is_some());

        // Copy tags from Song 1, select Song 4, Paste tags -> undoable
        let _ = gui.update(Message::RowClicked(FileId(1), false));
        let _ = gui.update(Message::CopySelectedTracks);
        assert!(gui.copied_tags.is_some());
        let _ = gui.update(Message::RowClicked(FileId(4), false));
        let _ = gui.update(Message::PasteTagsToSelection);
        assert_eq!(
            gui.app
                .library()
                .get(FileId(4))
                .expect("f4")
                .metadata
                .artists,
            vec!["Artist A"]
        );
        let _ = gui.update(Message::Undo);
        assert_eq!(
            gui.app
                .library()
                .get(FileId(4))
                .expect("f4")
                .metadata
                .artists,
            vec!["Artist D"]
        );
    }
}
