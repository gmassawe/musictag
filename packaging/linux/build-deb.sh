#!/usr/bin/env bash
set -euo pipefail

# Build a Debian (.deb) package containing musictag-gui, musictag CLI, desktop metadata, and icon.
# Expects release binaries already built via: cargo build --workspace --release

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
VERSION="${VERSION:-0.1.0}"
ARCH="${ARCH:-$(dpkg --print-architecture 2>/dev/null || echo amd64)}"
OUT_DIR="${OUT_DIR:-${REPO_ROOT}/target/packages}"
STAGE_DIR="$(mktemp -d)"

trap 'rm -rf "${STAGE_DIR}"' EXIT

GUI_BIN="${REPO_ROOT}/target/release/musictag-gui"
CLI_BIN="${REPO_ROOT}/target/release/musictag"

if [[ ! -x "${GUI_BIN}" || ! -x "${CLI_BIN}" ]]; then
    echo "Release binaries not found. Build them first with:" >&2
    echo "  cargo build --workspace --release" >&2
    exit 1
fi

PKG_ROOT="${STAGE_DIR}/musictag_${VERSION}_${ARCH}"
install -d \
    "${PKG_ROOT}/DEBIAN" \
    "${PKG_ROOT}/usr/bin" \
    "${PKG_ROOT}/usr/share/applications" \
    "${PKG_ROOT}/usr/share/metainfo" \
    "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps" \
    "${PKG_ROOT}/usr/share/icons/hicolor/256x256/apps" \
    "${PKG_ROOT}/usr/share/pixmaps" \
    "${PKG_ROOT}/usr/share/doc/musictag"

install -m 0755 "${GUI_BIN}" "${PKG_ROOT}/usr/bin/musictag-gui"
install -m 0755 "${CLI_BIN}" "${PKG_ROOT}/usr/bin/musictag"
install -m 0644 "${SCRIPT_DIR}/dev.musictag.MusicTag.desktop" \
    "${PKG_ROOT}/usr/share/applications/dev.musictag.MusicTag.desktop"
install -m 0644 "${SCRIPT_DIR}/dev.musictag.MusicTag.metainfo.xml" \
    "${PKG_ROOT}/usr/share/metainfo/dev.musictag.MusicTag.metainfo.xml"
install -m 0644 "${REPO_ROOT}/assets/icons/musictag.svg" \
    "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps/dev.musictag.MusicTag.svg"
install -m 0644 "${REPO_ROOT}/assets/icons/musictag-256.png" \
    "${PKG_ROOT}/usr/share/icons/hicolor/256x256/apps/dev.musictag.MusicTag.png"
install -m 0644 "${REPO_ROOT}/assets/icons/musictag-256.png" \
    "${PKG_ROOT}/usr/share/pixmaps/dev.musictag.MusicTag.png"
install -m 0644 "${REPO_ROOT}/LICENSE" "${PKG_ROOT}/usr/share/doc/musictag/LICENSE"
install -m 0644 "${REPO_ROOT}/README.md" "${PKG_ROOT}/usr/share/doc/musictag/README.md"

INSTALLED_KB="$(du -sk "${PKG_ROOT}/usr" | awk '{print $1}')"

cat > "${PKG_ROOT}/DEBIAN/control" <<EOF
Package: musictag
Version: ${VERSION}
Section: sound
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_KB}
Maintainer: George Massawe <https://musictag.dev>
Homepage: https://musictag.dev
Depends: libc6, libgcc-s1, libasound2t64 | libasound2
Recommends: libwayland-client0 | libx11-6, xdg-desktop-portal
Description: Modern native audio metadata editor built in Rust
 MusicTag is a fast, clean-room desktop audio tagger and companion CLI
 supporting MP3, MP2, FLAC, Ogg Vorbis, Opus, Speex, MP4/M4A, WAV, AIFF,
 WavPack, and ADTS AAC with atomic writes, batch pattern/rename workflows,
 embedded artwork editing, and CSV/JSON metadata exchange.
EOF

cat > "${PKG_ROOT}/DEBIAN/postinst" <<'EOF'
#!/usr/bin/env bash
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
EOF
chmod 0755 "${PKG_ROOT}/DEBIAN/postinst"

cat > "${PKG_ROOT}/DEBIAN/postrm" <<'EOF'
#!/usr/bin/env bash
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
EOF
chmod 0755 "${PKG_ROOT}/DEBIAN/postrm"

mkdir -p "${OUT_DIR}"
DEB_PATH="${OUT_DIR}/musictag_${VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "${PKG_ROOT}" "${DEB_PATH}"

echo "Built Debian package: ${DEB_PATH}"
