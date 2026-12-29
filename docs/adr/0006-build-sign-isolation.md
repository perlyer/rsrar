# ADR 0006: Multi-Platform Build, Signing & Updater Isolation

- **Status:** Accepted (2026-12, amended 2026-12-29)
- **Context:** `rsrar` ships on Windows 10/11 (`x64` GUI, `x64`/`ARM64` CLI), macOS 13+ (separate `aarch64` and `x86_64` `.dmg` & CLI `.tar.gz`), and Linux (`x64` GUI `.AppImage`/`.deb`/`.rpm`, `x64`/`ARM64` `gnu` CLI) across standalone installers and distro package managers. Hosted macOS CI runners suffer queue starvation and cost overhead, while local Apple Silicon hardware cross-builds both `aarch64-apple-darwin` and `x86_64-apple-darwin` cleanly.
- **Decision:**
  1. Keep OS-specific shell extensions (`platform/windows-shell`, `platform/macos-extensions`) and `fuzz/` outside root workspace `members` so `cargo test --workspace` works cross-platform everywhere.
  2. Split release production into a deterministic hybrid pipeline using `--locked` and `SOURCE_DATE_EPOCH`:
     - `.github/workflows/release.yml` builds Linux and Windows CLI archives (`SHA256SUMS` + `BLAKE3SUMS` via `xtask checksums`, plus `actions/attest-build-provenance@v2` attestations) and signed Desktop GUI / `latest.json` updater artifacts via `tauri-apps/tauri-action@v0` (Ed25519 minisign).
     - `scripts/release-macos.sh` builds macOS `aarch64-apple-darwin` and `x86_64-apple-darwin` CLI archives, checksums, `.dmg` bundles (ad-hoc `-` signed unless `APPLE_SIGNING_IDENTITY`/`APPLE_CERTIFICATE` is configured), and optional Ed25519 minisign updater `.app.tar.gz`/`.sig` bundles locally on Apple Silicon, merging `darwin-*` entries into GitHub Release's `latest.json` after CI finishes (`--skip-upload` / `--upload-only` supported to avoid `latest.json` upload races).
  3. Gate `tauri-plugin-updater` and CLI self-update checks off when `RSRAR_PACKAGED_BY_DISTRO=1` so Flatpak, Homebrew, winget, deb, rpm, and AUR installs defer updates to the system package manager.
