# Contributing to MusicTag

Thanks for contributing to MusicTag!

## Guidelines

1. **Licensing**: MusicTag is written from scratch in Rust under the `MIT` license. Do not copy code, lookup tables, UI XML, or artwork from GPL-licensed projects.
2. **Crate Boundaries**: Keep `musictag-core` free of GUI, filesystem, network, and audio-format library dependencies (`iced`, `lofty`, `reqwest`, `rusqlite`, `rodio`, `jwalk`). Keep `musictag-gui` and `musictag-cli` calling through `musictag-app` instead of importing `lofty` directly.
3. **Checks Before Submitting**:
   ```bash
   cargo fmt --all -- --check
   cargo check --workspace --all-targets
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo doc --workspace --no-deps
   ```
4. **Keep Docs Current**: Update `README.md` and `CHANGELOG.md` when adding user-facing features, CLI commands, or format changes.
