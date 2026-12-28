# `rsrar` — Architecture & Engineering Specification Summary

- **License:** `MIT OR Apache-2.0` (100% Pure-Rust core, zero C/C++ `-sys` archive bindings)
- **Toolchain:** Rust 2024 Edition (MSRV 1.98), `resolver = "3"`, Tauri v2.13.1, SolidJS 1.9 + Vite 6
- **Platforms:** Windows 10/11 (`x64`, `ARM64`), macOS 13+ (`aarch64`, `x86_64`), Linux (`x64`, `ARM64` Wayland/X11)

## Core Guarantees

1. **Hybrid RAR Policy (ADR 0001):**
   - `rsrar-formats` inspects RAR4/RAR5/RAR7 signatures safely via `winnow`.
   - Full read-only extraction executes inside `rsrar-worker`, jailed before reading untrusted bytes on macOS (Seatbelt) and Linux (Landlock + seccomp-bpf); Windows currently applies `JobObject` memory/UI limits (`active: false`, no FS/net jail yet).
   - Pure-Rust `rar-rs` (`BSD-2-Clause`) is exposed strictly read-only; external user-installed `unrar`/`rar` discovery in `rar_engine.rs` is currently diagnostic-only (no external invocation bridge).
2. **2,000,000+ Entry VFS & Binary IPC (ADR 0002):**
   - Flat 48-byte `NodeRecord` SoA arena in `rsrar-vfs::ArchiveIndex` with contiguous raw byte pool for undecoded names across 11 supported encodings (`UTF-8`, `CP866`, `Windows-1251`, `Shift-JIS`, `GBK`, `Big5`, `EUC-KR`, `Windows-1252`, `CP437`, `CP850`, `CP852`).
   - Sorting (`rayon`) and filtering (`fuzzy-matcher`, `globset`, `regex`) execute in Rust; only the visible slice crosses IPC as raw binary `"RSRV"` (`0x52535256`) `tauri::ipc::Response` (`24-byte` header + `52-byte` row descriptor + UTF-8 name bytes).
   - SolidJS `VirtualTable` scales scroll coordinates to `MAX_SAFE_SCROLL_PX = 16_000_000` to bypass Blink/WebKit's `33,554,431 px` height ceiling.
3. **Zero-Trust Extraction & MOTW (ADR 0003):**
   - Capability-based `cap-std` `CapStdExtractionSink`, two-phase `finalize_links()` (with chained `planned_symlinks` resolution), `ExtentOverlapDetector` against `zbsm.zip`, `QuotaGuardWriter` (1000:1 ratio guard after `64 MiB`), and MOTW/Quarantine stamping on open `.rsrar-part` files BEFORE applying `Read-Only` attributes and atomic `rename`.
4. **Native Drag-Out (ADR 0004):**
   - Mode A (`< 64 MiB`, or `< 256 MiB` for macOS folder drags so Finder gets native `NSURL` directories) instant staging; Mode B (`>= 64 MiB` / `>= 256 MiB` macOS folders) macOS `NSFilePromiseProvider`, Windows STA COM `IDataObject`/`IStream` (`SHCreateStreamOnFileEx` above `64 MiB`), Linux ephemeral FUSE3 mount with 30s Wayland grace period and off-reactor fallback staging.
5. **`.rsrar` v1 STREAM AEAD Vault (ADR 0005):**
   - 64-byte header (`RSRAR\x01\x00\x00`), `ChaCha20-Poly1305` / `AES-256-GCM`, `Argon2id` (`256 MiB`, `t=3`, `p=4`), optional 2FA keyfile (`blake3::Hasher::new_keyed` + `blake3::derive_key`), `Zeroizing` + single-page ref-counted `mlock`/`VirtualLock`, and chunked STREAM nonces preventing tampering, reordering, and truncation.
6. **CLI <-> GUI Parity:**
   - Single `OperationPlan` model shared by `rsrar-scheduler`, `rsrar-cli`, and `rsrar-gui`.
   - `rsrar_cli::serializer` (`serialize_plan_to_tokens` / `serialize_plan_to_string`) roundtrip verified via `proptest`. Standardized exit codes: `0` OK, `1` PartialWarn, `2` UsageErr, `3` CorruptData, `4` AuthFailed, `5` SecurityBlock, `6` IoError, `7` Unsupported, `130` Cancelled.
   - Plaintext `--password` CLI flag rejected (exit code `2`).
