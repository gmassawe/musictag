#!/usr/bin/env bash
set -euo pipefail

# Standard macOS uninstaller for MusicTag.
# Removes ONLY MusicTag.app and the musictag CLI binary.
# User preferences & cache are preserved unless --purge is explicitly specified.

MODE="user"
PURGE=0

usage() {
    cat <<'EOF'
Usage: ./uninstall.sh [--user | --system] [--purge]

Options:
  --user     Uninstall from ~/Applications and ~/.local/bin (default)
  --system   Uninstall from /Applications and /usr/local/bin (may require sudo)
  --purge    Also remove MusicTag preferences and cache in ~/Library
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
    APPS_DIR="/Applications"
    BIN_DIR="/usr/local/bin"
else
    APPS_DIR="${HOME}/Applications"
    BIN_DIR="${HOME}/.local/bin"
fi

rm -rf "${APPS_DIR}/MusicTag.app"
rm -f "${BIN_DIR}/musictag"

if [[ "${PURGE}" -eq 1 ]]; then
    APP_SUPPORT="${HOME}/Library/Application Support/dev.MusicTag.MusicTag"
    CACHES="${HOME}/Library/Caches/dev.MusicTag.MusicTag"
    rm -f "${APP_SUPPORT}/config.toml"
    rmdir "${APP_SUPPORT}" 2>/dev/null || true
    rm -f "${CACHES}/library_cache.db" "${CACHES}/library_cache.db-wal" "${CACHES}/library_cache.db-shm"
    rmdir "${CACHES}" 2>/dev/null || true
    echo "Removed MusicTag preferences and local scan cache."
else
    echo "Kept user preferences and cache (pass --purge to remove them)."
fi

echo "MusicTag uninstalled cleanly (${MODE} mode)."
