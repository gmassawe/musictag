#!/usr/bin/env bash
set -euo pipefail

# Standard Linux installer for MusicTag release archives (.tar.gz).
#
# Defaults to an XDG per-user install under ~/.local (no sudo required,
# never conflicts with system package managers like apt/dnf/pacman).
# Pass --system to install under /usr/local (requires root/sudo).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODE="user"

usage() {
    cat <<'EOF'
Usage: ./install.sh [--user | --system]

Options:
  --user     Install for the current user under ~/.local (default, no sudo)
  --system   Install system-wide under /usr/local (requires sudo/root)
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

if [[ ! -f "${SCRIPT_DIR}/musictag-gui" || ! -f "${SCRIPT_DIR}/musictag" ]]; then
    echo "Error: musictag-gui and musictag binaries must be in the same directory as install.sh." >&2
    exit 1
fi

if [[ "${MODE}" == "system" ]]; then
    if [[ "${EUID}" -ne 0 ]]; then
        echo "Error: --system installation requires root privileges (run with sudo)." >&2
        exit 1
    fi
    PREFIX="/usr/local"
    BIN_DIR="${PREFIX}/bin"
    DATA_DIR="${PREFIX}/share"
else
    BIN_DIR="${HOME}/.local/bin"
    DATA_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}"
fi

APP_DIR="${DATA_DIR}/applications"
ICON_SVG_DIR="${DATA_DIR}/icons/hicolor/scalable/apps"
ICON_PNG_DIR="${DATA_DIR}/icons/hicolor/256x256/apps"
DOC_DIR="${DATA_DIR}/doc/musictag"

install -d "${BIN_DIR}" "${APP_DIR}" "${ICON_SVG_DIR}" "${ICON_PNG_DIR}" "${DOC_DIR}"

install -m 0755 "${SCRIPT_DIR}/musictag-gui" "${BIN_DIR}/musictag-gui"
install -m 0755 "${SCRIPT_DIR}/musictag" "${BIN_DIR}/musictag"

if [[ -f "${SCRIPT_DIR}/dev.musictag.MusicTag.desktop" ]]; then
    # Point Exec to the installed binary path so desktop launchers work even if ~/.local/bin isn't in PATH.
    sed "s|^Exec=musictag-gui|Exec=${BIN_DIR}/musictag-gui|" \
        "${SCRIPT_DIR}/dev.musictag.MusicTag.desktop" > "${APP_DIR}/dev.musictag.MusicTag.desktop"
    chmod 0644 "${APP_DIR}/dev.musictag.MusicTag.desktop"
fi

if [[ -f "${SCRIPT_DIR}/musictag.svg" ]]; then
    install -m 0644 "${SCRIPT_DIR}/musictag.svg" "${ICON_SVG_DIR}/dev.musictag.MusicTag.svg"
fi
if [[ -f "${SCRIPT_DIR}/musictag-256.png" ]]; then
    install -m 0644 "${SCRIPT_DIR}/musictag-256.png" "${ICON_PNG_DIR}/dev.musictag.MusicTag.png"
fi

for doc in README.md LICENSE; do
    if [[ -f "${SCRIPT_DIR}/${doc}" ]]; then
        install -m 0644 "${SCRIPT_DIR}/${doc}" "${DOC_DIR}/${doc}"
    fi
done

# Refresh desktop & icon caches (best-effort, non-fatal).
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -f -t "${DATA_DIR}/icons/hicolor" || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q "${APP_DIR}" || true
fi

echo "MusicTag installed cleanly (${MODE} mode):"
echo "  GUI:     ${BIN_DIR}/musictag-gui"
echo "  CLI:     ${BIN_DIR}/musictag"
echo "  Desktop: ${APP_DIR}/dev.musictag.MusicTag.desktop"

if [[ "${MODE}" == "user" && ":${PATH}:" != *":${BIN_DIR}:"* ]]; then
    echo ""
    echo "Note: ${BIN_DIR} is not currently in your PATH."
    echo "You can launch MusicTag from your application menu, or add this line to ~/.bashrc or ~/.zshrc:"
    echo "  export PATH=\"\$HOME/.local/bin:\$PATH\""
fi
