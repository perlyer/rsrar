# Changelog

All notable changes to `rsrar` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.1] - 2026-12-26

### Added & Changed

- **Signature Rust Accent Theme:** Warm terracotta-copper dark & light color tokens across active tabs, row selection pills, primary buttons, compression gauges, and live `"RSRQ"` `<canvas>` throughput sparklines.
- **Full-Color File & Folder Icons:** Shaded two-tone golden folders (`..` parent folder + directory icons) and distinct semantic vector icons for archives, images, code/config, executables, media, PDFs, spreadsheets, and documents on Windows and Linux with zero 404 protocol lookups.
- **WinRAR-Ergonomic Toolbar & Compact Window Support:** Grouped secondary utilities (`Live Edit`, `URL / S3`, `Batch Converter`, `Archive Diff`, `Password Vault`) under a clean `Tools ▾` (`Утилиты ▾`) popover menu, added archive/folder icon in the address bar and total size in the status bar, reordered columns (`Name`, `Size`, `Packed`, `Ratio`, `Type`, `Modified`), and added CSS `@container` column queries plus responsive breakpoints down to `660×460` without toolbar overlap or forced horizontal scrolling.

### Fixed

- Fixed flexbox overlap between left action tiles and right panel toggles in `ActionToolbar` on narrower windows.

## [0.1.0] - 2026-12-26

### Added

- **Pure-Rust Archive Core (`rsrar-core`, `rsrar-formats`):** Read/write drivers for `.zip`, `.7z`, `.tar`, `.tar.zst`, `.tar.gz`, `.tar.xz`, `.tar.bz2`, `.tar.lz4`, `.tar.br`, single-stream codecs, split multi-volume archives (`.001`), and `.rsrar` AEAD vaults, plus read-only inspection/extraction for `.rar` (RAR4/5/7), `.iso`/`.udf`, `.dmg`, `.wim`, `.cab`, `.msi`, `.deb`, `.rpm`, and `.squashfs`/`.AppImage`.
- **Zero-Trust Extraction (`rsrar-security`):** Handle-based `cap-std` `CapStdExtractionSink`, path traversal/ADS/BiDi/DOS-device sanitization, deferred two-phase `finalize_links()`, overlapping-extent zip-bomb guard (`zbsm.zip`), dynamic ratio & disk-space quotas, and transactional Mark-of-the-Web / `com.apple.quarantine` / `user.xdg.origin.url` propagation.
- **OS-Sandboxed RAR Worker (`rsrar-worker-sandbox`):** Out-of-process `rsrar-worker` binary with macOS Seatbelt, Linux Landlock + seccomp-bpf, and Windows AppContainer/JobObject isolation over `postcard` RPC.
- **`.rsrar` v1 STREAM AEAD Vault (`rsrar-crypto`):** `ChaCha20-Poly1305` & `AES-256-GCM` streaming encryption, `Argon2id` KDF, optional `BLAKE3` 2FA keyfile, `Zeroizing` + best-effort `mlock`/`VirtualLock`, and OS Keychain profile storage.
- **2M+ Entry VFS & Binary IPC (`rsrar-vfs`):** 48-byte `NodeRecord` Structure-of-Arrays arena, cascade encoding detector (`UTF-8`, `CP866`, `Windows-1251`, `Shift-JIS`, `GBK`), HTTP/HTTPS & S3 SigV4 Byte-Range backend, content search, and `"RSRV"` binary viewport framing.
- **Scheduler & OS Integration (`rsrar-scheduler`, `rsrar-os-integration`):** Background `TaskQueue` with `"RSRQ"` binary telemetry, Smart Extract & Smart Compress heuristics, transactional output files, native Trash support, platform-native Drag-Out, default archive file-association registration, OS context menu installer, Windows NSIS Setup integration wizard (file associations, Explorer context menu, user `PATH`, startup option, and bundled `rsrar`/`rsrar-worker` sidecars), and `F4` Live Edit external editor watcher.
- **CLI (`rsrar` / `rr`):** `extract`, `compress`, `list`, `test`, `info`, `cat`, `convert`, `diff`, `remote`, `completions`, `config`, and `update` subcommands with NDJSON progress, standardized exit codes, and `proptest`-verified `CommandSerializer`.
- **Desktop GUI (`rsrar-gui` + `@rsrar/frontend`):** Tauri v2 + SolidJS 1.9 application (`< 65 KiB gzip`) with `Auto / English / Русский` reactive localization, `90%–140%` Interface Scale (`Ctrl/⌘ + =` / `-` / `0`), OS-adaptive tactile 3D shortcut keycaps, virtualized 2M-row table, Quick Look modal, Quick-Extract mini progress window, password vault & unlock flow, row context menu, `rsrar-preview` streaming Range protocol (including Windows WebView2 `http://rsrar-preview.localhost`), and Ed25519 minisign-verified auto-updates (`tauri-plugin-updater`).
