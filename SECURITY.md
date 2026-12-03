# Security Policy

## Supported Versions

Security fixes apply to the current stable release of MusicTag:

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Security Design

- **Memory safety**: The entire Rust workspace sets `#![forbid(unsafe_code)]`.
- **Safe file writes**: Tag updates write to a temporary file first (or local `/tmp` staging on GVFS/SMB shares), check for external changes on disk before replacing the target file, preserve symlinks, and never re-encode or alter audio streams.
- **Offline by default**: MusicTag makes no background network requests. Online lookup (**Find Info** and optional **Shazam**) runs only when you trigger it, over HTTPS using `reqwest` and `rustls` (no OpenSSL).
- **Safe external links**: Outbound links from the GUI only open validated `https://` URLs.
- **Download verification**: GitHub Releases include a `checksums.txt` file with SHA-256 hashes for all official packages. See [Verify Your Download](https://musictag.dev/download/#verify).

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for suspected security bugs.

In-scope reports include:
- Crashes, panics, or excessive memory use triggered by malformed audio or image files
- Path traversal or unexpected file overwrite/deletion in pattern, rename, or install/uninstall scripts
- Accidental exposure of user API keys or credentials in logs, errors, or caches

To report an issue privately:
1. Open a private advisory on GitHub at `https://github.com/gmassawe/musictag/security/advisories/new`, or
2. Reach out to the maintainer via GitHub (`https://github.com/gmassawe`).

Please include:
- MusicTag version, operating system, and CPU architecture
- Steps to reproduce (and a small sample file or command, if relevant)
- What happened vs. what you expected

Reports are acknowledged within 7 days so a fix can be prepared before public disclosure.
