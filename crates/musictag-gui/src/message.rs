//! Elm message definitions driving all MusicTag GUI interactions and async callbacks.

use std::path::PathBuf;

use musictag_app::filesystem::{ExtensionCase, ScanBatch};
use musictag_app::{QuickFilter, SortField, TextTargetField, ThemeMode};
use musictag_core::{
    Artwork, CaseMode, CompilationTitleSplit, DiskSnapshot, FileId, Id3v2Version, TrackMetadata,
    WhitespaceMode,
};
use musictag_providers::{FreeLookupResult, ShazamRecognition};

/// Outcome of writing a single modified audio file on the background save worker pool.
#[derive(Debug, Clone)]
pub struct SaveFileOutcome {
    /// Library ID of the file written.
    pub file_id: FileId,
    /// Path of the file written (used for error formatting).
    pub path: PathBuf,
    /// Either the saved metadata + refreshed disk snapshot, or a friendly error string.
    pub result: Result<(TrackMetadata, DiskSnapshot), String>,
}

/// Editable tag form fields in the right-hand Tag Editor panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EditorField {
    /// Track title.
    Title,
    /// Semicolon-separated track artists.
    Artists,
    /// Album title.
    Album,
    /// Semicolon-separated album artists.
    AlbumArtists,
    /// Semicolon-separated genres.
    Genres,
    /// Track number.
    TrackNumber,
    /// Total tracks.
    TrackTotal,
    /// Disc number.
    DiscNumber,
    /// Total discs.
    DiscTotal,
    /// Release year or ISO date (`YYYY`, `YYYY-MM`, `YYYY-MM-DD`).
    ReleaseDate,
    /// Semicolon-separated composers.
    Composers,
    /// Tempo in BPM.
    Bpm,
    /// Publisher / record label.
    Publisher,
    /// Copyright notice.
    Copyright,
    /// Comment text.
    Comment,
    /// Unsynchronized lyrics.
    Lyrics,
}

/// Top-level dropdown menu currently open in the menu bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TopMenu {
    /// No menu dropdown open.
    #[default]
    None,
    /// File menu (Open, Save, Revert, Clear).
    File,
    /// Edit menu (Undo, Redo, Select All, Auto-Number).
    Edit,
    /// Scanner menu (Fill Tags, Rename Files, Process Fields, Preview Diff).
    Scanner,
    /// View menu (Theme, Quick Filters).
    View,
    /// Settings menu (Preferences, Tag Settings, Fill/Rename/Process/Artwork options).
    Settings,
    /// Help menu (About MusicTag, Website).
    Help,
}

/// Active modal dialog overlaid on the main workspace.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ActiveModal {
    /// No modal open.
    #[default]
    None,
    /// Pattern & Batch Tools modal (Fill tags, Rename files, Process text).
    Tools,
    /// Before-and-after metadata & rename diff preview modal.
    DiffPreview,
    /// Multi-category Preferences & Settings modal.
    Settings,
    /// About MusicTag attribution & website modal.
    About,
    /// Alert modal shown when Shazam is triggered without a configured API key.
    ShazamKeyRequired,
    /// Confirmation dialog before permanently deleting selected audio file(s) from disk.
    ConfirmDeleteFiles,
}

/// Tabs inside the Pattern & Batch Tools modal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ToolsTab {
    /// Fill tags from filename/path pattern.
    #[default]
    FillFromFilename,
    /// Stage file renames from tag template.
    RenameFromTags,
    /// Batch text capitalization, whitespace, and find/replace.
    ProcessText,
    /// Bulk tag cleanup (strip website/handle spam, fix messy artist names, clear junk fields).
    CleanUpTags,
}

/// Categories inside the Preferences & Settings modal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsTab {
    /// General application preferences & library browser behavior.
    #[default]
    Preferences,
    /// Tagging format defaults (ID3v2, ID3v1, mtime, unknown preservation, auto-numbering).
    TagSettings,
    /// Fill Tag from Filename defaults and saved tag pattern presets.
    FillTagOptions,
    /// Rename File & Directory defaults (padding, extension casing, sanitization, templates).
    RenameFileOptions,
    /// Process Fields defaults (capitalization, whitespace, target fields, find/replace).
    ProcessFields,
    /// Embedded artwork processing and optional online metadata provider settings.
    ArtworkAndProviders,
}

/// All messages handled by [`crate::state::MusicTagGui::update`].
#[derive(Debug, Clone)]
pub enum Message {
    // --- Top Menu Bar ---
    /// Open or toggle a top-level dropdown menu.
    ToggleTopMenu(TopMenu),
    /// Dismiss any open dropdown menu.
    CloseTopMenu,
    /// Open the Tools modal directly on a specific tab.
    OpenToolsTab(ToolsTab),
    /// Open the Settings modal directly on a specific category tab.
    OpenSettingsTab(SettingsTab),

    // --- Directory & Async Scanning ---
    /// Prompt native OS folder picker.
    OpenFolderRequested,
    /// Result of native folder picker.
    FolderPicked(Option<PathBuf>),
    /// Open a previously visited directory from sidebar/recent list.
    OpenRecentFolder(PathBuf),
    /// Refresh/rescan the active library or immediately retry a disconnected share (`F5` / `Ctrl+R`).
    RefreshLibrary,
    /// Periodic low-cost check to auto-detect when a disconnected network share/drive reconnects.
    CheckShareConnection,
    /// Progressive streaming batch arrived from the background directory scanner.
    ScanBatchReceived(u64, ScanBatch),
    /// Background directory scan failed with a fatal error.
    ScanFailed(u64, String),
    /// Cancel an in-progress directory scan.
    CancelScan,
    /// Periodic animation tick while a background scan is active (drives live activity bar).
    ScanActivityTick,
    /// On-demand artwork hydration completed for a focused track.
    ArtworkHydrated(FileId, Result<Vec<Artwork>, String>),
    /// One or more paths dropped onto the application window.
    FileDropped(PathBuf),

    // --- Navigation, Filtering, Sorting, Paging ---
    /// Toolbar live search query updated.
    SearchChanged(String),
    /// Sidebar quick filter clicked.
    QuickFilterSelected(QuickFilter),
    /// Sidebar subfolder filter clicked (`None` = entire open library root).
    FolderFilterSelected(Option<PathBuf>),
    /// Sidebar artist facet clicked (`None` = all artists).
    ArtistFilterSelected(Option<String>),
    /// Table column header clicked to sort/toggle direction.
    SortBy(SortField),
    /// Move virtualized/windowed file list page (`-1` or `+1`).
    PageDelta(isize),

    // --- Selection, Right-Click Context Menu & Keyboard Navigation ---
    /// Click on a file row (`toggle_multi` adds/removes from multi-selection; also respects Shift/Ctrl).
    RowClicked(FileId, bool),
    /// Select all currently visible rows (`Ctrl+A`).
    SelectAllVisible,
    /// Clear selection.
    ClearSelection,
    /// Move focused row up (`-1`) or down (`+1`) without extending selection.
    MoveFocus(isize),
    /// Extend contiguous selection range up (`-1`) or down (`+1`) (`Shift+ArrowUp` / `Shift+ArrowDown`).
    ExtendSelection(isize),
    /// Track active keyboard modifier state (`Shift`, `Ctrl`, `Alt`) for Shift+Click / Ctrl+Click.
    ModifiersChanged(iced::keyboard::Modifiers),
    /// Open right-click context menu for a track row.
    OpenRowContextMenu(FileId),
    /// Dismiss the track row right-click context menu.
    CloseContextMenu,
    /// Play or pause a specific track from the context menu.
    ContextPlayTrack(FileId),
    /// Copy focused track tags into internal clipboard and copy `"Artist - Title"` text to OS clipboard.
    CopySelectedTracks,
    /// Paste previously copied tags onto selected track(s) (undoable).
    PasteTagsToSelection,
    /// Copy file path(s) of selected track(s) to the system clipboard.
    CopySelectedPaths,
    /// Open confirmation dialog before deleting selected file(s) from disk.
    RequestDeleteSelectedFiles,
    /// Permanently delete selected file(s) from disk after confirmation.
    ConfirmDeleteSelectedFiles,

    // --- Tag Editor & Artwork ---
    /// User typed into a Tag Editor input field.
    EditorFieldChanged(EditorField, String),
    /// Commit editor draft changes into working in-memory metadata (undoable).
    ApplyEditorChanges,
    /// Apply one specific editor field across all selected files.
    ApplyFieldToSelection(EditorField),
    /// Prompt native file picker to replace album artwork.
    ReplaceArtworkRequested,
    /// Result of artwork file picker.
    ArtworkPicked(Option<PathBuf>),
    /// Prompt native save dialog to extract current artwork to disk.
    ExtractArtworkRequested,
    /// Result of artwork extraction save dialog.
    ArtworkExtractPicked(Option<PathBuf>),
    /// Remove embedded artwork from selected file(s).
    RemoveArtwork,
    /// Look up focused or selected audio file(s) using free databases first
    /// (MusicBrainz + Cover Art Archive -> Deezer -> iTunes), falling back to Shazam if configured.
    FindTrackInfoFree,
    /// Single track result completed in an active free-database lookup job.
    FreeLookupTrackCompleted(u64, FileId, Result<Option<Box<FreeLookupResult>>, String>),
    /// Active free-database lookup job finished (bool = cancelled).
    FreeLookupJobFinished(u64, bool),
    /// Identify focused or selected audio file(s) using Shazam (`shazam-api.com`, API key required).
    IdentifyWithShazam,
    /// Automatically identify tracks missing core tags (tries free databases first, then Shazam fallback if configured).
    AutoDiscoverMissingWithShazam,
    /// Shazam recognition completed for one audio file in an active lookup job.
    ShazamTrackCompleted(u64, FileId, Result<Option<Box<ShazamRecognition>>, String>),
    /// Active Shazam lookup job finished (bool = cancelled).
    ShazamJobFinished(u64, bool),
    /// Cancel an in-progress Shazam recognition job.
    CancelShazam,
    /// Dismiss the inline Shazam recognition status card in the Tag Editor.
    DismissShazamCard,

    // --- Audio Preview Playback ---
    /// Play the currently focused track, or toggle pause/resume if it is already loaded.
    PlaybackTogglePlay,
    /// Stop active audio preview playback.
    PlaybackStop,
    /// Seek active audio preview playback to position in seconds.
    PlaybackSeek(f32),
    /// Adjust audio preview output volume (`0.0..=1.0`).
    PlaybackVolumeChanged(f32),
    /// Toggle mute on audio preview output.
    PlaybackToggleMute,
    /// Periodic tick refreshing elapsed playback position while audio is playing/loading.
    PlaybackTick,

    // --- Core Commands ---
    /// Persist ALL dirty files in the library to disk via a non-blocking background worker pool (`Ctrl+S` / Toolbar Save).
    SaveRequested,
    /// Persist ONLY the currently focused/selected dirty file(s) in the Tag Editor to disk.
    SaveSelected,
    /// Streaming batch of completed file writes arrived from the background save worker pool.
    SaveBatchCompleted(u64, Vec<SaveFileOutcome>),
    /// Background save job finished (`bool` = cancelled by user).
    SaveJobFinished(u64, bool),
    /// Cancel an in-progress bulk save job cleanly (files already saved remain saved).
    CancelSave,
    /// Parallel background Bulk Tag Cleanup job finished (`(gen, total_checked, updates)`).
    TagCleanupCompleted(u64, usize, Vec<(FileId, TrackMetadata)>),
    /// Revert selected file(s) to on-disk baseline.
    RevertSelected,
    /// Undo last atomic transaction.
    Undo,
    /// Redo last undone transaction.
    Redo,
    /// Auto-number selected tracks sequentially.
    AutoNumberSelected,
    /// Clear all tag metadata on selected file(s).
    ClearTagsSelected,
    /// Toggle between dark and light themes.
    ToggleTheme,
    /// Host OS reported an initial or updated system color scheme.
    SystemThemeDetected(iced::theme::Mode),

    // --- Modals & Tools ---
    /// Open or switch active modal dialog.
    OpenModal(ActiveModal),
    /// Focus a specific file from the Diff Preview list in the Tag Editor (`bool` = also close modal).
    SelectDiffFile(FileId, bool),
    /// Close active modal (`Escape`).
    CloseModal,
    /// Open an external `https://` website URL in the default browser.
    OpenExternalUrl(String),
    /// Switch active tab inside Tools modal.
    ToolsTabSelected(ToolsTab),
    /// Update tag-from-filename pattern string.
    TagPatternChanged(String),
    /// Toggle overwrite-existing flag for fill-from-filename.
    ToggleFillOverwrite(bool),
    /// Execute fill-tags-from-filename on selected files.
    ExecuteFillFromFilename,
    /// Update filename-from-tag rename template.
    RenamePatternChanged(String),
    /// Stage renames from tags on selected files.
    ExecuteStageRenames,
    /// Select capitalization mode in Process Text tab.
    ProcessCaseChanged(CaseMode),
    /// Select whitespace normalization mode in Process Text tab.
    ProcessWhitespaceChanged(WhitespaceMode),
    /// Update find pattern in Process Text tab.
    FindPatternChanged(String),
    /// Update replacement text in Process Text tab.
    ReplacePatternChanged(String),
    /// Toggle regex mode in Process Text tab.
    ToggleFindRegex(bool),
    /// Execute batch text transformation on selected files.
    ExecuteTextProcessing,
    /// Toggle whether Clean Up Tags targets the entire loaded library (`true`) or selection (`false`).
    CleanupScopeEntireLibrary(bool),
    /// Toggle stripping URLs, website domains, and `@handles` across metadata fields.
    CleanupStripUrlsHandles(bool),
    /// Toggle clearing scene release-group copyright junk (e.g. `©EX-RG`).
    CleanupClearJunkCopyright(bool),
    /// Toggle stripping leading track numbers from Artist names (`01. Inna` -> `Inna`).
    CleanupStripArtistNumbers(bool),
    /// Toggle stripping leading bracketed audio tags from Artist names (`(Acapella) Mya` -> `Mya`).
    CleanupStripArtistTags(bool),
    /// Toggle splitting jammed `Artist-Song Title` entries inside Artist.
    CleanupSplitArtistJam(bool),
    /// Choose how to split `"Left - Right"` titles when Artist is `"Various"` or blank.
    CleanupCompilationSplit(CompilationTitleSplit),
    /// Toggle wiping all `Comment` fields across target files.
    CleanupClearComment(bool),
    /// Toggle wiping all `Copyright` fields across target files.
    CleanupClearCopyright(bool),
    /// Toggle wiping all `Lyrics` fields across target files.
    CleanupClearLyrics(bool),
    /// Execute bulk tag cleanup across selected files or entire loaded library.
    ExecuteTagCleanup,

    // --- Settings: Preferences ---
    /// Switch active tab inside Settings modal.
    SettingsTabSelected(SettingsTab),
    /// Change UI theme mode in settings.
    SettingThemeMode(ThemeMode),
    /// Edit default startup directory path text.
    SettingDefaultDirChanged(String),
    /// Browse for default startup directory using native picker.
    BrowseDefaultDirRequested,
    /// Result of default startup directory picker.
    DefaultDirPicked(Option<PathBuf>),
    /// Toggle recursive directory scanning in settings.
    SettingRecursive(bool),
    /// Toggle hidden file inclusion in settings.
    SettingShowHidden(bool),
    /// Toggle following symbolic links during scans.
    SettingFollowSymlinks(bool),
    /// Toggle confirmation prompt on unsaved edits.
    SettingConfirmUnsaved(bool),
    /// Toggle local SSD SQLite metadata cache for fast re-scans.
    SettingEnableLocalCache(bool),
    /// Toggle automatic SMB/NFS/FUSE network share scan tuning.
    SettingAutoTuneNetwork(bool),
    /// Toggle always deferring embedded cover art until track focus/save.
    SettingLazyCoverArt(bool),
    /// Clear all cached records from the local SQLite metadata cache.
    ClearMetadataCache,

    // --- Settings: Tag Settings ---
    /// Select ID3v2.3 vs ID3v2.4 write version in settings.
    SettingId3v2Version(Id3v2Version),
    /// Toggle writing ID3v1 tags alongside ID3v2 on MP3.
    SettingWriteId3v1(bool),
    /// Toggle preserving unknown / custom metadata frames.
    SettingPreserveUnknown(bool),
    /// Toggle preserving file modification timestamp on save.
    SettingPreserveMtime(bool),
    /// Update auto-number start index string.
    SettingAutoNumberStart(String),
    /// Toggle writing total track count during auto-numbering.
    SettingAutoNumberSetTotal(bool),
    /// Toggle resetting track numbering per directory.
    SettingAutoNumberResetPerFolder(bool),

    // --- Settings: Fill Tag Options ---
    /// Toggle overwrite existing tags in Fill Tag Options.
    SettingFillOverwrite(bool),
    /// Select whitespace mode in Fill Tag Options.
    SettingFillWhitespace(WhitespaceMode),
    /// Toggle trimming whitespace in Fill Tag Options.
    SettingFillTrim(bool),
    /// Edit new tag pattern preset draft.
    NewTagPatternDraftChanged(String),
    /// Add draft pattern to saved tag patterns.
    AddTagPatternPreset,
    /// Remove a saved tag pattern preset by index.
    RemoveTagPatternPreset(usize),
    /// Select a saved tag pattern as active.
    SelectTagPatternPreset(String),

    // --- Settings: Rename File Options ---
    /// Set track number zero-padding width (`1..=4`).
    SettingTrackPadWidth(usize),
    /// Set disc number zero-padding width (`1..=3`).
    SettingDiscPadWidth(usize),
    /// Set output filename extension casing rule.
    SettingExtensionCase(ExtensionCase),
    /// Set replacement character for illegal filename characters.
    SettingIllegalCharReplacement(char),
    /// Set whitespace normalization for rendered filenames.
    SettingRenameWhitespace(WhitespaceMode),
    /// Edit new rename template preset draft.
    NewRenamePatternDraftChanged(String),
    /// Add draft rename template to saved templates.
    AddRenamePatternPreset,
    /// Remove a saved rename template by index.
    RemoveRenamePatternPreset(usize),
    /// Select a saved rename template as active.
    SelectRenamePatternPreset(String),

    // --- Settings: Process Fields ---
    /// Set default capitalization mode in Process Fields settings.
    SettingProcessCase(CaseMode),
    /// Toggle preserving Roman numerals when Title Case is active.
    SettingProcessPreserveRoman(bool),
    /// Toggle uppercasing prepositions when Title Case is active.
    SettingProcessUppercasePreps(bool),
    /// Set default whitespace mode in Process Fields settings.
    SettingProcessWhitespace(WhitespaceMode),
    /// Toggle inserting spaces before uppercase letters.
    SettingProcessInsertSpaceBeforeCaps(bool),
    /// Toggle trimming leading/trailing spaces.
    SettingProcessTrim(bool),
    /// Toggle whether a given field is processed during batch text processing.
    SettingProcessFieldToggle(TextTargetField, bool),
    /// Set default find text in Process Fields settings.
    SettingProcessFind(String),
    /// Set default replacement text in Process Fields settings.
    SettingProcessReplace(String),
    /// Toggle regex mode in Process Fields settings.
    SettingProcessRegex(bool),
    /// Toggle case-sensitivity in Process Fields settings.
    SettingProcessCaseSensitive(bool),

    // --- Settings: Artwork & Providers ---
    /// Toggle auto-detecting artwork type from filename.
    SettingArtworkAutoType(bool),
    /// Set optional maximum pixel dimension for artwork resize.
    SettingArtworkMaxDim(Option<u32>),
    /// Update MusicBrainz contact note.
    SettingMusicBrainzContact(String),
    /// Update optional AcoustID API key.
    SettingAcoustIdKey(String),
    /// Update Shazam (`shazam-api.com`) API key.
    SettingShazamApiKey(String),
    /// Update Shazam recognition API endpoint URL.
    SettingShazamEndpoint(String),
    /// Toggle automatically downloading & embedding cover art from Shazam matches.
    SettingShazamFetchArtwork(bool),
    /// Toggle overwriting existing non-empty tags with Shazam recognition results.
    SettingShazamOverwrite(bool),
    /// Toggle automatically running Shazam on missing-tag tracks after opening/scanning a folder.
    SettingShazamAutoDiscover(bool),
    /// Toggle masking/revealing the Shazam API key field in Settings.
    ToggleShazamKeyVisibility,

    /// Restore all settings to factory defaults.
    ResetSettingsDefaults,
    /// Persist updated settings to TOML config store.
    SaveSettings,
}
