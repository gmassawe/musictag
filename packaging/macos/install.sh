#!/usr/bin/env bash
set -euo pipefail

# Standard macOS installer for MusicTag release archives.
#
# Defaults to per-user ~/Applications (no sudo required) and ~/.local/bin/musictag,
# or pass --system to install into /Applications and /usr/local/bin/musictag.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODE="user"

usage() {
    cat <<'EOF'
Usage: ./install.sh [--user | --system]

Options:
  --user     Install MusicTag.app to ~/Applications and CLI to ~/.local/bin (default, no sudo)
  --system   Install MusicTag.app to /Applications and CLI to /usr/local/bin (may require sudo)
  -h, --help Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --user) MODE="user" ;;
        --system) MODE="system" ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

if [[ ! -d "${SCRIPT_DIR}/MusicTag.app" ]]; then
    echo "Error: MusicTag.app must be in the same directory as install.sh." >&2
    exit 1
fi

if [[ "${MODE}" == "system" ]]; then
    APPS_DIR="/Applications"
    BIN_DIR="/usr/local/bin"
else
    APPS_DIR="${HOME}/Applications"
    BIN_DIR="${HOME}/.local/bin"
fi

mkdir -p "${APPS_DIR}" "${BIN_DIR}"

# Replace any previous MusicTag.app cleanly without touching other apps.
rm -rf "${APPS_DIR}/MusicTag.app"
cp -R "${SCRIPT_DIR}/MusicTag.app" "${APPS_DIR}/MusicTag.app"

if [[ -f "${SCRIPT_DIR}/musictag" ]]; then
    install -m 0755 "${SCRIPT_DIR}/musictag" "${BIN_DIR}/musictag"
fi

echo "MusicTag installed cleanly (${MODE} mode):"
echo "  App: ${APPS_DIR}/MusicTag.app"
echo "  CLI: ${BIN_DIR}/musictag"

if [[ "${MODE}" == "user" && ":${PATH}:" != *":${BIN_DIR}:"* ]]; then
    echo ""
    echo "Note: To run the 'musictag' CLI from Terminal, add this line to ~/.zshrc:"
    echo "  export PATH=\"\$HOME/.local/bin:\$PATH\""
fi
