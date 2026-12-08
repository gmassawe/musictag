# Changelog

All notable changes to MusicTag are documented in this file.

This project follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Security
- Upgraded `serde_json` to `1.0.157` to patch `RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`, and the `Map<bool, ...>` UTF-8 error handling advisory.

### Fixed
- Updated `musictag-metadata` round-trip integration tests to fall back to FFmpeg's built-in `vorbis` and `opus` encoders (and skip `sample.spx` when `libspeex` is absent) so tests pass on macOS Homebrew FFmpeg builds.
- Fixed `.github/workflows/ci.yml` duplicate checkout configuration and added `ffmpeg` setup on Linux, macOS, and Windows runners.

## [0.1.0] - 2026-11-28

### Added
- **Desktop GUI (`musictag-gui`)**:
  - Three-pane layout built with Iced 0.14 (folder and filter sidebar, searchable track list, tag and artwork editor) in dark and light themes.
  - Built-in audio preview player (`rodio` / Symphonia) with play, pause, seek, mute, and volume controls, buffered in memory so files stay unlocked over SMB/NAS shares.
  - Multi-select (`Ctrl+A`, `Shift+Click`, `Shift+Up`/`Shift+Down`, `Ctrl+Click`) and right-click track context menu (Play/Pause, Find Info, Shazam, Copy/Paste tags, Copy File Path, Save/Revert/Clear, Delete File with confirmation).
  - Scoped Tag Editor **Save** (saves selected tracks only) alongside toolbar **Save** / `Ctrl+S` (saves all pending changes), before/after Diff Preview with jump-to-edit, and `Ctrl+Z` / `Ctrl+Y` undo and redo.
  - Drag-and-drop for folders and cover art images, plus automatic 2-second reconnection for SMB/GVFS network shares.
- **Audio Metadata Engine (`musictag-metadata`)**:
  - Reads and writes tags and cover art across 11 audio formats: MP3 (ID3v2.4, ID3v2.3, optional ID3v1), MP2, FLAC, Ogg Vorbis, Opus, Ogg Speex, MP4/M4A/ALAC, WAV, AIFF, WavPack (APEv2), and ADTS AAC.
  - Writes through temporary files (or local `/tmp` staging on GVFS/SMB mounts), keeps unknown metadata frames and symlinks intact, checks for external disk modifications before saving, and leaves audio streams unchanged.
- **Batch Tools & Cleanup**:
  - Bulk Tag Cleanup to remove website URLs, `@handles`, release-group junk, and stray leading track numbers across title, artist, album, genre, composer, original artist, publisher, copyright, encoded by, URL, comment, and lyrics.
  - Pattern engine supporting both `{track:02} - {artist} - {title}` and `%n - %a - %t` tokens for filling tags from filenames and batch renaming with conflict checks and rollback.
  - Background streaming saves (with live progress and cancel) and parallel cleanup so large libraries (48k-87k tracks) stay responsive.
- **Online Lookup (Opt-In)**:
  - Free **Find Info** lookup via MusicBrainz (with Cover Art Archive), Deezer, and Apple iTunes (no API key required).
  - Optional **Shazam** audio recognition using your own `shazam-api.com` API key with local SQLite result caching.
- **Command-Line Tool (`musictag`)**:
  - Subcommands: `formats`, `inspect`, `tag`, `fill`, `rename`, `clean`, `export`, `import`, `lookup`, and `shazam`.
  - CSV and JSON metadata export and import.
- **Packaging & Installers**:
  - Debian `.deb` package builder (`packaging/linux/build-deb.sh`) with `.desktop` entry and AppStream metadata (`dev.musictag.MusicTag`).
  - Per-user install and uninstall scripts for Linux (`.tar.gz`), macOS (`MusicTag.app` `.tar.gz`), and Windows (`.zip` PowerShell).
