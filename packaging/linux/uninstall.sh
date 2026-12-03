#!/usr/bin/env bash
set -euo pipefail

# Standard Linux uninstaller for MusicTag archives installed via install.sh.
#
# Removes ONLY MusicTag-owned files. Preserves user settings and cache unless
# --purge is explicitly specified.
# Note: If installed via Debian/Ubuntu .deb package, uninstall with:
#   sudo apt remove musictag

MODE="user"
PURGE=0

usage() {
    cat <<'EOF'
Usage: ./uninstall.sh [--user | --system] [--purge]

Options:
  --user     Uninstall from ~/.local (default)
  --system   Uninstall from /usr/local (requires sudo/root)
  --purge    Also remove user configuration (~/.config/musictag) and local cache (~/.cache/musictag)
  -h, --help Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --user) MODE="user" ;;
        --system) MODE="system" ;;
        --purge) PURGE=1 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

if [[ "${MODE}" == "system" ]]; then
    if [[ "${EUID}" -ne 0 ]]; then
        echo "Error: --system uninstall requires root privileges (run with sudo)." >&2
        exit 1
    fi
    BIN_DIR="/usr/local/bin"
    DATA_DIR="/usr/local/share"
else
    BIN_DIR="${HOME}/.local/bin"
    DATA_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}"
fi

APP_DIR="${DATA_DIR}/applications"
ICON_SVG="${DATA_DIR}/icons/hicolor/scalable/apps/dev.musictag.MusicTag.svg"
ICON_PNG="${DATA_DIR}/icons/hicolor/256x256/apps/dev.musictag.MusicTag.png"
DOC_DIR="${DATA_DIR}/doc/musictag"

rm -f \
    "${BIN_DIR}/musictag-gui" \
    "${BIN_DIR}/musictag" \
    "${APP_DIR}/dev.musictag.MusicTag.desktop" \
    "${ICON_SVG}" \
    "${ICON_PNG}" \
    "${DOC_DIR}/README.md" \
    "${DOC_DIR}/LICENSE"

rmdir "${DOC_DIR}" 2>/dev/null || true

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -f -t "${DATA_DIR}/icons/hicolor" || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "${APP_DIR}" || true
fi

if [[ "${PURGE}" -eq 1 ]]; then
    CFG_DIR="${XDG_CONFIG_HOME:-${HOME}/.config}/musictag"
    CACHE_DIR="${XDG_CACHE_HOME:-${HOME}/.cache}/musictag"
    rm -f "${CFG_DIR}/config.toml"
    rmdir "${CFG_DIR}" 2>/dev/null || true
    rm -f "${CACHE_DIR}/library_cache.db" "${CACHE_DIR}/library_cache.db-wal" "${CACHE_DIR}/library_cache.db-shm"
    rmdir "${CACHE_DIR}" 2>/dev/null || true
    echo "Removed MusicTag configuration and local scan cache."
else
    echo "Kept user settings and cache (pass --purge to remove them)."
fi

echo "MusicTag uninstalled cleanly (${MODE} mode)."
