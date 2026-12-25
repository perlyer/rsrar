# ADR 0006: Multi-Platform Build, Signing & Updater Isolation

- **Status:** Accepted (2026-12)
- **Context:** `rsrar` ships on Windows 10/11 (x64, ARM64), macOS 13+ (Universal2), and Linux (x64, ARM64, musl CLI) across standalone installers and distro package managers.
- **Decision:**
  1. Keep OS-specific shell extensions (`platform/windows-shell`, `platform/macos-extensions`) and `fuzz/` outside root workspace `members` so `cargo test --workspace` works cross-platform everywhere.
  2. Build releases with `--locked`, `SOURCE_DATE_EPOCH`, CycloneDX SBOM, `SHA256SUMS` + `BLAKE3SUMS`, Sigstore `cosign`, and SLSA Level 3 provenance attestations.
  3. Gate `tauri-plugin-updater` off when `RSRAR_PACKAGED_BY_DISTRO=1` so Flatpak, Homebrew, winget, deb, and rpm installs defer updates to the package manager.
