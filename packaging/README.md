# MusicTag Packaging, Install & Uninstall Guide

MusicTag uses standard install paths on **Linux**, **macOS**, and **Windows** so installs are easy to remove and do not interfere with system packages.

## 1. Linux (`packaging/linux/`)

### Debian / Ubuntu (`.deb` - Recommended)

Build release binaries and package:

```bash
cargo build --workspace --release
bash packaging/linux/build-deb.sh
# Outputs: target/packages/musictag_<version>_<arch>.deb
```

Standard FHS paths installed by `.deb`:
- `/usr/bin/musictag-gui` and `/usr/bin/musictag`
- `/usr/share/applications/dev.musictag.MusicTag.desktop`
- `/usr/share/metainfo/dev.musictag.MusicTag.metainfo.xml`
- `/usr/share/icons/hicolor/scalable/apps/dev.musictag.MusicTag.svg`
- `/usr/share/icons/hicolor/256x256/apps/dev.musictag.MusicTag.png`
- `/usr/share/pixmaps/dev.musictag.MusicTag.png`
- `DEBIAN/postinst` & `DEBIAN/postrm` automatically refresh hicolor icon and desktop caches.

Install / Uninstall via `apt`:
```bash
sudo apt install ./musictag_<version>_amd64.deb
sudo apt remove musictag
```

### Universal Linux Archive (`.tar.gz`)

Bundled with [`install.sh`](linux/install.sh) and [`uninstall.sh`](linux/uninstall.sh):
- Default `--user` mode installs under XDG `~/.local` (no `sudo` required, never touches `/usr`).
- Optional `--system` mode installs under FHS `/usr/local` (requires `sudo`).
- `uninstall.sh` removes only MusicTag-owned files and preserves `~/.config/musictag` and `~/.cache/musictag` unless `--purge` is passed.

### Desktop & AppStream Validation

```bash
desktop-file-validate packaging/linux/dev.musictag.MusicTag.desktop
appstreamcli validate --no-net packaging/linux/dev.musictag.MusicTag.metainfo.xml
```

## 2. macOS (`packaging/macos/`)

GitHub Releases bundle `MusicTag.app` (with native `MusicTag.icns` and `Info.plist`), the `musictag` CLI, [`install.sh`](macos/install.sh), and [`uninstall.sh`](macos/uninstall.sh):
- Default `--user` mode installs `MusicTag.app` to `~/Applications` and `musictag` to `~/.local/bin` (no `sudo` required).
- Optional `--system` mode installs to `/Applications` and `/usr/local/bin`.
- `uninstall.sh` preserves `~/Library/Application Support/dev.MusicTag.MusicTag` and caches unless `--purge` is passed.

## 3. Windows (`packaging/windows/`)

GitHub Releases bundle `musictag-gui.exe`, `musictag.exe`, [`install.ps1`](windows/install.ps1), and [`uninstall.ps1`](windows/uninstall.ps1):
- Per-user install into `%LOCALAPPDATA%\Programs\MusicTag` (no Administrator/UAC required).
- Creates Start Menu shortcut (`MusicTag.lnk`), safely updates **User** `PATH` only, and registers a standard `HKCU` Uninstall entry so **Windows Settings -> Apps -> Installed Apps -> Uninstall** works natively.
- `uninstall.ps1` cleanly removes the shortcut, User `PATH` entry, registry key, and MusicTag binaries while preserving user settings/cache unless `-Purge` is passed.
