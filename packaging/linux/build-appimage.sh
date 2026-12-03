#!/usr/bin/env bash
set -euo pipefail

# Build a Linux AppImage from prebuilt release binaries using appimagetool.
# Requires: appimagetool on PATH.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
VERSION="${VERSION:-0.1.0}"
ARCH="${ARCH:-$(uname -m)}"
OUT_DIR="${OUT_DIR:-${REPO_ROOT}/target/packages}"
APPDIR="$(mktemp -d)/MusicTag.AppDir"

trap 'rm -rf "$(dirname "${APPDIR}")"' EXIT

if ! command -v appimagetool >/dev/null 2>&1; then
    echo "error: appimagetool not found on PATH" >&2
    exit 1
fi

GUI_BIN="${REPO_ROOT}/target/release/musictag-gui"
CLI_BIN="${REPO_ROOT}/target/release/musictag"

if [[ ! -x "${GUI_BIN}" || ! -x "${CLI_BIN}" ]]; then
    echo "Release binaries not found. Run: cargo build --workspace --release" >&2
    exit 1
fi

install -d \
    "${APPDIR}/usr/bin" \
    "${APPDIR}/usr/share/applications" \
    "${APPDIR}/usr/share/metainfo" \
    "${APPDIR}/usr/share/icons/hicolor/scalable/apps"

install -m 0755 "${GUI_BIN}" "${APPDIR}/usr/bin/musictag-gui"
install -m 0755 "${CLI_BIN}" "${APPDIR}/usr/bin/musictag"
install -m 0644 "${SCRIPT_DIR}/dev.musictag.MusicTag.desktop" \
    "${APPDIR}/dev.musictag.MusicTag.desktop"
install -m 0644 "${SCRIPT_DIR}/dev.musictag.MusicTag.desktop" \
    "${APPDIR}/usr/share/applications/dev.musictag.MusicTag.desktop"
install -m 0644 "${SCRIPT_DIR}/dev.musictag.MusicTag.metainfo.xml" \
    "${APPDIR}/usr/share/metainfo/dev.musictag.MusicTag.metainfo.xml"
install -m 0644 "${REPO_ROOT}/assets/icons/musictag.svg" \
    "${APPDIR}/dev.musictag.MusicTag.svg"
install -m 0644 "${REPO_ROOT}/assets/icons/musictag.svg" \
    "${APPDIR}/usr/share/icons/hicolor/scalable/apps/dev.musictag.MusicTag.svg"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
exec "${HERE}/usr/bin/musictag-gui" "$@"
EOF
chmod 0755 "${APPDIR}/AppRun"

mkdir -p "${OUT_DIR}"
APPIMAGE_PATH="${OUT_DIR}/MusicTag-${VERSION}-${ARCH}.AppImage"
ARCH="${ARCH}" appimagetool "${APPDIR}" "${APPIMAGE_PATH}"
echo "Built AppImage: ${APPIMAGE_PATH}"
