# Changelog

All notable changes to `rsrar` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **Hybrid macOS Release Pipeline:** Moved macOS (`aarch64-apple-darwin` and `x86_64-apple-darwin`) CLI, `.dmg`, and signed Tauri updater builds out of GitHub Actions (`release.yml`) into local Apple Silicon automation via `scripts/release-macos.sh` (including `--skip-upload` / `--upload-only` and `latest.json` merging).
- **Updater Signing Key:** Rotated the Tauri v2 Ed25519 minisign updater public key in `gui/src-tauri/tauri.conf.json` (and re-signed the E2E verification fixture in `settings.rs`) to match the active CI and local macOS signing key.
- **Docs & Packaging Sync:** Updated `AGENTS.md`, `CONTRIBUTING.md`, `docs/adr/0006-build-sign-isolation.md`, `README.md`, `README.ru.md`, `docs/index.html`, and `packaging/` manifests (Homebrew Cask arch split, Homebrew Formula CLI URLs, Winget x64 MSI alignment, AUR CLI `PKGBUILD` dependencies).

## [0.1.4] - 2026-12-28

### Added & Changed

- **Adaptive Compact Welcome Screen:** Added CSS `@container welcome` breakpoints in `WelcomeDropzone` so tall desktop viewports (`> 640px` welcome area) keep the classic centered Hero while laptop/default windows (`1120×720`) switch to a compact brand header with `Drop an archive here` hint, a balanced 2-column split (action buttons with inline `⌘O`/`⌘N` keycaps on the left + recessed `Recent` tray on the right), and an ultra-compact `660×460` layout with zero bottom clipping.
- **Release Pipeline (`release.yml`):** Split macOS `x86_64-apple-darwin` CLI and Desktop GUI builds onto `macos-15-intel` and `aarch64-apple-darwin` onto `macos-15` to eliminate arm64 hosted-runner queue starvation.

## [0.1.3] - 2026-12-28

### Fixed

- **Security & Sandbox:**
  - Resolved chained planned symlinks in `CapStdExtractionSink::finalize_links()` (preventing reverse-ordered symlink escape chains), capped ZIP symlink targets to 4096 bytes, and enforced `CapStdExtractionSink`, MOTW/quarantine stamping, and extraction quotas inside `live_edit_open`.
  - Streamed `SandboxedRarReader` extraction over bounded channels without full-file buffering, bounded `CachedRangeBackend` remote L2 disk cache with private `0700` storage, added WIM directory DAG cycle guards, and capped `check_extract_conflicts` BLAKE3 reads to `dst_size + 1`.
  - Hardened `rsrar-preview://` with `X-Content-Type-Options: nosniff` and sandboxed `Content-Security-Policy`, served `HEAD` without decompressing entry bodies, and returned `416 Range Not Satisfiable` for suffix ranges on >64 MiB capped streams.
  - Hardened Windows shell extension (`platform/windows-shell`): full-path `CreateProcessW` invocation, `CommandLineToArgvW`-compliant MSVCRT quoting (`quote_windows_arg`), COM `E_POINTER` null checks, and `CMF_DEFAULTONLY` handling.
  - Wrapped `LockedKey` in 32-byte aligned `AlignedKey` for guaranteed single-page ref-counted `mlock`/`munlock` on Unix and implemented best-effort Windows `VirtualLock`/`VirtualUnlock`.
- **Formats, VFS & Scheduler:**
  - Replaced RAM-buffered extraction/repack paths with streaming adapters across DMG, ISO, DEB, WIM, ZIP-Zstd, and `repack_archive_with_updates`; added 7z symlink creation and `force_store` support; handled RAR5 `RedirectType` links cleanly.
  - Added Linux FUSE >64 MiB streaming and basename collision deduplication, bounded `MultiVolumeBackend` open FD cache, and switched archive extraction filters from O(N×M) scans to O(1) `HashSet` lookups.
  - Fixed `write_disk_inputs` to preserve empty directories, apply top-level globs, and dereference nested symlinks with cycle guards; wired `level`, `verify_after`, and OS-file preservation into `convert_archive_file` and `task_enqueue_batch_convert`; unified local/multi-volume/remote opening via `OpenedArchiveSource` (preserving remote `name_hint` in Test & Drag-Out, protecting multi-volume sessions in `live_edit_commit`, and trashing all split volumes on `trash_source`); fixed all 4 non-compiling fuzz targets (`fuzz_7z_reader`, `fuzz_zip_reader`, `fuzz_cab_deb_rpm`, `fuzz_iso_udf`).
- **CLI & OS Integration:**
  - Added Clap `value_parser` validators for sizes, formats, methods, and levels (`0..=22`); guarded leading-`-` extract archive paths (`./-...`) and fixed `ShellDialect::Cmd` quoting (`=`, `%%`, trailing backslashes) in `rsrar_cli::serializer` with expanded `proptest` coverage.
  - Rewrote `rsrar list --tree` iteratively with an explicit stack, unified secret-input flags via `SecretInputArgs` (`--password-fd` and `RSRAR_KEYFILE` across `list`/`test`/`info`/`cat`), implemented `PowerCountdownHandle::Drop` + locked cancellation in `tools.rs`, bounded `AppState.icon_cache` to 512 entries, stopped idle `subscribe_queue_channel` loops on window close, added Windows `SetConsoleCtrlHandler` Ctrl+C hook, and aligned `xtask`/`compare_archivers.sh` benchmark corpora.
- **Tauri Host & SolidJS UI:**
  - Unified GUI shell argument parsing (`parse_gui_launch_args`) fixing `--quick-extract --smart-extract=always <path>`, multi-archive/multi-volume quick-extract, `--test`, `--extract-dialog`, and `--quick-compress` (`take_pending_shell_action` + `rsrar://shell-action`), and eliminated single-instance double tab opens (`rsrar://open-paths` only).
  - Synced all 11 VFS encodings (`big5`, `euc-kr`, `cp850`, `cp852`) across backend/frontend, simplified `vfs_set_encoding` to `Result<(), String>`, added `"fail"` to default overwrite settings, wired selected-node `inner_paths` in `cli_serialize_command`, and exposed `keyfile_path` in `PasswordProfile`/`vault_save_profile`.
  - Portaled dialogs, row context menu, and Tools popover via SolidJS `<Portal>` with dynamic `getBoundingClientRect()` viewport clamping; fixed `VirtualTable` tab-switch & empty-tab remount scroll restore, 0 px subfolder scroll jump, and pointer drag-selection; stabilized `InspectorPreviewPane` across scroll slices; locked encryption & preserved comma-containing paths in `CreateArchiveDialog`; lifted `QueueDrawer` `powerAction` state & paused badge; added `Dialog` focus trap & header ellipsis; added `1440×900` CRC32 container queries, `660×460` Welcome scroll, `390×844` `ConflictDialog` footer wrapping, `transform`/`opacity`-only transitions, ARIA/focus-visible polish, and `docs/index.html` sync.

## [0.1.2] - 2026-12-27

### Added & Changed

- **Shared `rsrar-scheduler::ops` Layer:** Unified `extract`, `compress`, `verify`, `diff`, and `convert` pipelines across `rsrar-cli` and `rsrar-gui` with `extract_with_reader_policy` preserving GUI extraction permissions and quota settings (`zipBombMaxRatio`, `freeSpaceReserveMb`).
- **Quick Look Media & Navigation:** Added native `<audio controls>` / `<video controls>` preview modes, `AbortController` + monotonic `reqSeq` cancellation, `ArrowLeft`/`ArrowRight` file cycling, grouped Markdown `<ul>` lists with `appOpenUrl`, and RFC 4180 doubled-quote CSV parsing.
- **Queue & Settings Controls:** Added per-task I/O priority selector and post-queue power action controls (`schedule_post_queue_power` / `cancel_post_queue_power`) in `QueueDrawer`; synced theme/language, error display, and `Close` action in `QuickProgressMini`; deduplicated `settings_get_diagnostics` fetches in `SettingsDialog`.
- **Bundle & Dependency Cleanup:** Removed unused workspace crates (`bumpalo`, `memmap2`, `grep-matcher`, `lzfse_rust`, `tauri-plugin-notification`), `crates/crypto/src/compat.rs`, and `crates/scheduler/src/device.rs`; kept `quick-progress` at `~10.65 KiB gzip` and total JS+CSS at `~72.28 KiB gzip`.
- **Docs Sync:** Updated `AGENTS.md`, `README.md`, `README.ru.md`, `docs/index.html`, and `docs/adr/0003-cap-std-and-motw-security.md` to match the codebase.

### Fixed

- **Security & Sandbox:** Fixed lost-wakeup deadlock in `CancelToken`, DEL/C1 & UNC path sanitization, FD-based quarantine/MOTW stamping on `.rsrar-part-{seq}-{short}` staging files, chained symlink escape vectors, actual-written quota accounting, ref-counted `mlock` (`memlock.rs`), redacted `WorkerRequest` `Debug`, expanded Linux seccomp denylist (keeping `clone3` allowed so glibc 2.34+ parallel threads keep working), and checked Windows JobObject return values.
- **Formats & VFS:** Magic-first format detection, single-worker RAR extraction preserving metadata & links, Rayon ZIP extraction and warning-free `civil_from_days`, ordinal 7z matching, SquashFS compressor ID offset 20, WIM header/XPRESS/LZX fixes, non-UTF-8 `decoded_name()` & Shift-JIS/GBK-safe splitting, double-count-free `compute_view_totals`, single-mutex FUSE grace tracker with 64 MiB LRU cache, and S3 SigV4 / weak-ETag / atomic L2 bitmap fixes.
- **CLI, OS Integration & Windows Shell:** Full `ExtractOpts`/`CompressOpts` parity in `CommandSerializer` with expanded `proptest!` roundtrip tests; `OverwritePolicy::Prompt` only prompts on real conflicts; `SIGINT` cancel hook and RAII echo-disable guard; symlink-safe Trash with atomic Linux `.trashinfo` and Windows `\\?\UNC\`; checked power actions with Windows `SeShutdownPrivilege`; fixed `IID_IENUM_EXPLORER_COMMAND`, `CF_HDROP` extraction, and aligned CLSID in `AppxManifest.xml`.
- **Tauri Host & SolidJS UI:** Added `ViewportCache` + async `vfs_get_viewport`, `queue_sub_gens` per-window subscription guards, `app_set_window_title`, RFC 9110 `Range` + `Origin`-checked CORS in `rsrar-preview://`, removed `'unsafe-inline'` from `script-src`, fixed `ConflictDialog` `Escape` isolation & modal shortcut blocking, `Ctrl/⌘+L` address prefill, `SettingsDialog` layout at 140% scale, `VirtualTable` `Space`/2M `End` anchor, `ContentSearchDialog` jumping to `parent_dir_node`/`node_id`, `CreateArchiveDialog` format/encryption sync, and disabled archive-only commands in `CommandPaletteDialog` without an open session.
- **Cross-OS Build Hygiene:** Fixed Linux/Windows `unused_imports`, `unused_mut`, `items_after_statements`, and `cast_sign_loss` lints across `crates/crypto`, `crates/security`, `crates/vfs`, `crates/os-integration`, and `platform/windows-shell`.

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
