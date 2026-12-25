# rsrar

Fast, pure-Rust, zero-trust cross-platform archive manager (`rsrar` / `rr` CLI, `rsrar-gui` Tauri v2 + SolidJS desktop app, and `rsrar-worker` OS-sandboxed helper).

- **License:** `MIT OR Apache-2.0`
- **Core Codecs:** 100% Pure Rust (`zero` C/C++ `-sys` archive or TLS bindings; enforced by `cargo-deny`)
- **Platforms:** macOS 13+ (`aarch64`, `x86_64`), Linux (`x86_64`, `aarch64` Wayland/X11), Windows 10/11 (`x86_64`, `ARM64`)

## Highlights

- **Zero-Trust Extraction (`rsrar-security`):** Capability-based `cap-std` directory handles (`CapStdExtractionSink`), two-phase deferred link creation (`finalize_links()`), overlapping-extent zip-bomb detection (`zbsm.zip`), dynamic compression-ratio (`1000:1` after `64 MiB`) & free-space quotas, and transactional Mark-of-the-Web / `com.apple.quarantine` / `user.xdg.origin.url` stamping before atomic rename.
- **OS-Jailed RAR Sandbox (`rsrar-worker`):** Untrusted RAR4/RAR5/RAR7 payloads are extracted inside a dedicated child process jailed before reading archive bytes (macOS Seatbelt, Linux Landlock + seccomp-bpf, Windows AppContainer/Restricted Token + JobObject). Pure-Rust `rar-rs` is strictly read-only.
- **2,000,000+ Entry VFS & Binary IPC (`rsrar-vfs`):** Flat 48-byte `NodeRecord` Structure-of-Arrays arena in Rust memory with parallel `rayon` sorting and `fuzzy-matcher` / `globset` / `regex` filtering. Only visible rows cross Tauri IPC via the `"RSRV"` binary protocol (`0 bytes` of JSON entry arrays), paired with `"RSRQ"` binary queue telemetry.
- **`.rsrar` STREAM AEAD Vault (`rsrar-crypto`):** Authenticated container (`ChaCha20-Poly1305` / `AES-256-GCM`) with `Argon2id` (`256 MiB`, `t=3`, `p=4`), optional `BLAKE3` 2FA keyfile, encrypted headers, and OS Keychain integration.
- **Remote HTTP/HTTPS & S3 Range Browsing:** Inspect, preview, and extract individual files from remote `.zip` Archives over HTTP Byte-Range and S3 SigV4 with sparse page caching and ETag mutation detection.
- **Native Desktop Integration (`rsrar-gui`):** Translucent macOS vibrancy / Windows Mica UI, `< 65 KiB gzip` SolidJS 1.9 frontend, Quick Look (`syntect` syntax highlighting, Markdown, JSON tree, CSV, Hex, EXIF/IHDR, Mach-O/ELF/PE headers), `F4` Live Edit watcher, and native Drag-Out (`NSFilePromiseProvider` / Win32 `IDataObject` / Linux FUSE3).
- **100% CLI <-> GUI Parity:** Shared `OperationPlan` model and `CommandSerializer` verified via `proptest` roundtrip tests.

## Supported Formats

| Mode | Formats |
| --- | --- |
| **Read & Write** | `.tar.zst`, `.7z`, `.zip` (Deflate / LZMA / XZ / BZip2 / AE-2), `.tar`, `.tar.gz`, `.tar.xz`, `.tar.bz2`, `.tar.lz4`, `.tar.br`, `.gz`, `.zst`, `.xz`, `.bz2`, `.lz4`, `.br`, `.rsrar`, `.tar.zst.rsrar`, `.tar.gz.rsrar`, split multi-volume (`.001`) |
| **Read-Only** | `.rar` (RAR4 / RAR5 / RAR7 via sandboxed `rsrar-worker`), `.iso` / `.udf`, `.dmg`, `.wim`, `.cab`, `.msi` (CFB), `.deb`, `.rpm`, `.squashfs` / `.AppImage` |

## CLI Quickstart (`rsrar` / `rr`)

```bash
# Smart-extract an archive (prevents tarbombs and double-nested folders)
rsrar extract archive.tar.zst

# Create a fast Zstd archive respecting .gitignore
rsrar compress -f tar.zst -l 3 --gitignore backup.tar.zst ./project

# Create an encrypted .rsrar AEAD vault (plaintext --password flag is rejected by design)
printf '%s\n' "$ARCHIVE_SECRET" | rsrar compress -f tar.zst.rsrar --encrypt --password-stdin vault.tar.zst.rsrar ./secrets

# Inspect or extract a single file from a remote archive via HTTP Range
rsrar remote ls https://example.com/release.zip
rsrar remote cat https://example.com/release.zip README.md

# Compare two archives by BLAKE3 content digest
rsrar diff --deep v1.tar.zst v2.tar.zst

# Check for signed releases
rsrar update
```

### Standardized Exit Codes

| Code | Meaning |
| --- | --- |
| `0` | Success (`Ok`) |
| `1` | Completed with non-fatal warnings (`PartialWarn`) |
| `2` | CLI usage error or rejected insecure `--password` flag (`UsageErr`) |
| `3` | Corrupt archive or CRC32/BLAKE3 mismatch (`CorruptData`) |
| `4` | Missing or invalid password/keyfile (`AuthFailed`) |
| `5` | Blocked by security policy: path traversal, symlink escape, or zip-bomb (`SecurityBlock`) |
| `6` | Local I/O or network failure (`IoError`) |
| `7` | Unsupported format or missing external engine (`Unsupported`) |
| `130` | Cancelled by user (`Cancelled`) |

## Building from Source

### Prerequisites

- Rust `1.98+` (2024 Edition)
- Node.js `22+` and `pnpm 10+` (for `rsrar-gui` frontend)
- Linux system libraries (Ubuntu/Debian): `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev pkg-config fuse3`

### Build & Test

```bash
# Build CLI and sandboxed RAR worker
cargo build --release -p rsrar-cli -p rsrar-worker-sandbox

# Build frontend and desktop GUI
pnpm --dir gui/frontend install --frozen-lockfile
pnpm --dir gui/frontend run build
cargo build --release -p rsrar-gui

# Run full verification suite
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir gui/frontend run typecheck && pnpm --dir gui/frontend run test
```

## Auto-Update & Distro Packaging

Standalone builds verify release updates from GitHub Releases (`latest.json`) using Ed25519 minisign signatures (`tauri-plugin-updater`). System package managers (Homebrew, Flatpak, AUR, Winget, Scoop) set `RSRAR_PACKAGED_BY_DISTRO=1` at build or runtime to defer updates to the host package manager (see [ADR 0006](docs/adr/0006-build-sign-isolation.md)).

## Workspace Architecture

| Path | Crate / Package | Role |
| --- | --- | --- |
| `crates/core` | `rsrar-core` | Shared traits, `OperationPlan`, `CancelToken`, errors, `ExitCode` |
| `crates/security` | `rsrar-security` | `CapStdExtractionSink`, path sanitizer, zip-bomb quotas, MOTW/xattr |
| `crates/crypto` | `rsrar-crypto` | `.rsrar` STREAM AEAD, Argon2id + 2FA keyfile, Keychain & portable vault |
| `crates/worker-sandbox` | `rsrar-worker-sandbox` | OS self-jail (`Seatbelt` / `Landlock`+`seccomp` / `AppContainer`), RAR RPC |
| `crates/formats` | `rsrar-formats` | Magic registry and pure-Rust R/W & RO archive drivers |
| `crates/vfs` | `rsrar-vfs` | 48B SoA `ArchiveIndex`, `"RSRV"` binary IPC, HTTP/S3 Range, Linux FUSE |
| `crates/scheduler` | `rsrar-scheduler` | `TaskQueue`, `"RSRQ"` telemetry, Smart Extract/Compress, transactional files |
| `crates/os-integration` | `rsrar-os-integration` | Native Trash, Drag-Out, Live Edit watcher, desktop actions, power management |
| `crates/cli` | `rsrar-cli` | `rsrar` & `rr` binaries, NDJSON streaming, `CommandSerializer`, updater check |
| `gui/src-tauri` | `rsrar-gui` | Tauri v2 desktop host, `rsrar-preview://` Range protocol, native tray & dialogs |
| `gui/frontend` | `@rsrar/frontend` | SolidJS 1.9 + Vite 6 dual-entrypoint UI (`explorer.html`, `quick-progress.html`) |

Architecture Decision Records live in [`docs/adr/`](docs/adr/).

## License

Dual-licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.
