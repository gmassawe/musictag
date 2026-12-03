<div align="center">

<a href="https://musictag.dev">
  <img src="assets/icons/musictag.svg" width="110" alt="MusicTag logo">
</a>

<h1>MusicTag</h1>

<p>
  <b>A desktop audio metadata editor and command-line tool written in Rust.</b>
</p>

<p>
  <a href="https://github.com/gmassawe/musictag/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/gmassawe/musictag/ci.yml?branch=main&label=CI" alt="CI Status">
  </a>
  <a href="https://github.com/gmassawe/musictag/releases">
    <img src="https://img.shields.io/github/v/release/gmassawe/musictag?include_prereleases&label=release" alt="Latest Release">
  </a>
  <a href="https://musictag.dev">
    <img src="https://img.shields.io/badge/website-musictag.dev-E95420" alt="Website">
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/license-MIT-blue" alt="License">
  </a>
</p>

<p>
  <a href="https://musictag.dev">Website</a>
  &middot;
  <a href="https://musictag.dev/download/">Download</a>
  &middot;
  <a href="https://musictag.dev/documentation/">Documentation</a>
  &middot;
  <a href="https://musictag.dev/supported-formats/">Formats</a>
  &middot;
  <a href="CHANGELOG.md">Changelog</a>
</p>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/musictag-dark-main.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/musictag-light-mode.png">
  <img src="assets/screenshots/musictag-dark-main.png" alt="MusicTag desktop application screenshot" width="880">
</picture>

</div>

---

## Features

* **Cross-platform** - desktop GUI (`musictag-gui`, built with [Iced]) and CLI (`musictag`) for Linux, macOS, and Windows
* **11 audio formats** - FLAC, MP3 (ID3v2.4/v2.3/v1), MP2, Ogg Vorbis, Opus, Speex, MP4/M4A/ALAC, WAV, AIFF, WavPack, and ADTS AAC
* **Safe file writes** - writes through temporary files (or local `/tmp` on GVFS/SMB shares), keeps unknown tags and symlinks intact, detects external edits, and leaves audio streams untouched
* **Built-in audio preview** - play, pause, and seek tracks in place with in-memory buffering so files stay unlocked over network shares
* **Batch tools** - multi-select (`Ctrl+A`, `Shift+Click`, `Shift+Arrows`), right-click track menu, Bulk Tag Cleanup, before/after diff preview, and `Ctrl+Z` / `Ctrl+Y` undo and redo
* **Filename patterns & batch rename** - supports `{track:02} - {artist} - {title}` and `%n - %a - %t` shorthand tokens with conflict checks and rollback
* **Offline by default** - optional **Find Info** lookup (MusicBrainz, Cover Art Archive, Deezer, iTunes - no API key) and optional **Shazam** audio recognition cached in SQLite
* **Handles large libraries** - parallel folder scanning with SQLite caching, background saves/cleanups, and automatic 2-second reconnect for SMB/NAS shares
* **Written in Rust** - Edition 2024, `#![forbid(unsafe_code)]`, no C tagging libraries, no OpenSSL

[Iced]: https://github.com/iced-rs/iced

---

## Installation

Download prebuilt packages from [GitHub Releases](https://github.com/gmassawe/musictag/releases) or [musictag.dev/download](https://musictag.dev/download/).

### Linux (Ubuntu / Debian `.deb`)

```bash
sudo apt install ./musictag_<version>_amd64.deb

# Uninstall (keeps ~/.config/musictag)
sudo apt remove musictag
```

### Linux (Universal `.tar.gz`, no `sudo`)

```bash
tar -xzf musictag_<version>_Linux_x86_64.tar.gz
cd musictag_<version>_Linux_x86_64
./install.sh        # installs to ~/.local; pass --system for /usr/local
./uninstall.sh      # add --purge to remove config and cache
```

### macOS (Apple Silicon & Intel)

```bash
tar -xzf musictag_<version>_Darwin_arm64.tar.gz
cd musictag_<version>_Darwin_arm64
./install.sh        # installs MusicTag.app to ~/Applications and CLI to ~/.local/bin
./uninstall.sh      # add --purge to remove ~/Library data
```

### Windows (`x86_64` & `arm64`, no admin required)

Extract `musictag_<version>_Windows_x86_64.zip` and run in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1

# Uninstall via Windows Settings -> Apps -> MusicTag, or:
powershell -ExecutionPolicy Bypass -File .\uninstall.ps1
```

---

## Building from Source

Requires Rust `1.85+` (Edition 2024). On Ubuntu/Debian, install `libasound2-dev` and `pkg-config` for audio playback.

```bash
git clone https://github.com/gmassawe/musictag.git
cd musictag

# Run the desktop app
cargo run --release --package musictag-gui

# Run the CLI
cargo run --release --package musictag-cli -- --help
```

Build a local Debian `.deb` package:

```bash
cargo build --workspace --release
bash packaging/linux/build-deb.sh
```

Run checks and tests:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## CLI Examples

The `musictag` binary uses the same engine as the desktop app:

```bash
musictag formats
musictag inspect ~/Music/Album --json
musictag clean ~/Music/Incoming --dry-run
musictag rename ~/Music/Album --pattern "{track:02} - {artist} - {title}" --dry-run
musictag export ~/Music/Album --format csv --output tags.csv
```

See the full [CLI Reference](https://musictag.dev/documentation/cli/) for all subcommands and flags.

---

## Documentation

* [Getting Started & Usage](https://musictag.dev/documentation/usage/)
* [Installation & Checksums](https://musictag.dev/documentation/installation/)
* [CLI Reference](https://musictag.dev/documentation/cli/)
* [Supported Audio Formats](https://musictag.dev/supported-formats/)
* [Packaging & Installers](packaging/README.md)
* [Changelog](CHANGELOG.md)

---

## Contributing & License

Contributions and bug reports are welcome - see [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).

MusicTag is licensed under the [MIT License](LICENSE).
