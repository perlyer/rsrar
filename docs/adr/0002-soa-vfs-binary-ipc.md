# ADR 0002: Flat SoA VFS Arena & `"RSRV"` Binary Viewport IPC

- **Status:** Accepted (2026-12)
- **Context:** Serializing 500k–2M archive entries over Tauri JSON IPC allocates hundreds of MiB in JS heap and freezes the WebView for seconds. Both Blink and WebKit clamp CSS scroll height at `33,554,431 px`.
- **Decision:**
  1. Keep the entire archive tree in Rust memory (`rsrar-vfs::ArchiveIndex`) as a flat 48-byte `NodeRecord` array + parallel metadata arrays + contiguous raw byte pool for undecoded entry names.
  2. Run sorting (`rayon`) and filtering (`fuzzy-matcher`, `globset`, `regex`) exclusively in Rust.
  3. Expose only the visible slice (`~100–120` rows) via `tauri::ipc::Response` using the Little-Endian `"RSRV"` (`0x52535256`) wire format (24-byte header + 52-byte row descriptor including `ctime_unix` and `child_count` + UTF-8 name bytes).
  4. Clamp DOM scroll height in SolidJS `VirtualTable` to `MAX_SAFE_SCROLL_PX = 16_000_000` with linear coordinate scaling.
