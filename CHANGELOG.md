# Changelog

All notable changes to `rsrar` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.1] - 2026-12-26

### Added & Changed

- **Warm Obsidian & Terracotta Rust Palette:** Cohesive warm charcoal / alabaster surfaces paired with the signature terracotta Rust accent across tabs, selection pills, gauges, scrollbars, and sparklines.
- **Native OS File & Folder Icons:** Real `SHGetFileInfoW` icons on Windows and `NSWorkspace` icons on macOS served via `rsrar-preview://`, with pure-Rust PNG encoding and crisp vector fallbacks on Linux.
- **Transparent Floating Book-Stack App Icon:** Removed the dark rounded-square backdrop from all `.png` / `.ico` / `.icns` assets and `RsrarBrandMark` so associated archive files and Dock icons display only the clean floating book stack.
- **macOS Polish:** Removed the unnecessary macOS Menu Bar tray icon (kept on Windows/Linux) and explicitly applied the app icon in unbundled macOS launches.
- **WinRAR-Ergonomic Toolbar & Compact Window Support:** Grouped secondary utilities under `Tools ▾`, removed harsh active-tab underlines and distracting border boxes, added CSS `@container` column queries and responsive breakpoints down to `660×460`.

### Fixed

- **Queue Drawer Stability:** Eliminated 60 Hz / 8 Hz DOM thrashing in `QueueDrawer` and `TitlebarTabs` (stable ID-keyed SolidJS `<For>` + frozen finished-task telemetry + deterministic task ordering + idle `"RSRQ"` frame deduplication), fixing the flickering and unclickable `Dismiss` `[×]` button.
- **Windows & macOS Drag-Out:** Rewrote Windows OLE `IDataObject` with the complete 12-slot COM vtable, `SHCreateMemStream`, and main-thread STA `DoDragDrop`; fixed folder staging (`extract_entries(&[])` guard) and weak `NSFilePromiseProvider` delegate retention on macOS.
- **Security & Integrity (P0 Audit):** Wired `set_compressed_hint` into every extraction path so `zipBombMaxRatio` is enforced; implemented real mtime comparison for `OverwritePolicy::Newer`; applied Unix permissions on open temp descriptors after MOTW/Quarantine; preserved MOTW/Smart Extract in headless and GUI `--quick-extract`; fixed WinZip AE-2 small-file `ChecksumMismatch`; eliminated pipe deadlock & OOM in `SandboxedRarReader`; bounded `.rsrar` Argon2id header costs and WIM `size_in_wim` allocations; sanitized `check_extract_conflicts` paths with Smart Extract awareness; fixed CLI `rsrar extract` empty-filter full-archive extraction and `rsrar convert` `stage/` prefix.
- **Cross-Platform & UI Fixes (P1 Audit):** Enabled GUI unlock for encrypted ZIP, RAR (structured `WorkerErrorKind`), single-file `.rsrar`, and data-only encrypted 7z archives; fixed `CommandPaletteDialog` modal launch order, `QuickLookModal` Text/Hex toggle and HTTP error handling, `BatchConvertDialog` `.rsrar` password input, Live Edit atomic-save debounce & Windows handle release before `rename`, Windows Trash `\\?\` prefix & `SplitVolumeWriter` handle release, Linux Trash `EXDEV` fallback, macOS Seatbelt canonical paths & fail-closed worker jail, `CachedRangeBackend` HTTP `200 OK` guard, async Tauri IPC commands, and inline dialog error handling.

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
