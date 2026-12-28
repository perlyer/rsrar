# ADR 0001: Hybrid Read-Only RAR Architecture & OS Sandbox

- **Status:** Accepted (2026-12)
- **Context:** `rsrar` is licensed under `MIT OR Apache-2.0`. Official C++ `UnRAR` is non-free and incompatible with clean permissive distribution, while third-party RAR compressors carry legal risk against RARLAB terms.
- **Decision:**
  1. `rsrar-formats` includes a safe `winnow` magic/header inspector for RAR4 (`52 61 72 21 1A 07 00`) and RAR5/7 (`52 61 72 21 1A 07 01 00`).
  2. Full RAR decompression runs inside an isolated child process (`rsrar-worker`) jailed before reading untrusted bytes (macOS Seatbelt, Linux Landlock+seccomp-bpf; Windows currently applies JobObject memory/UI caps without an AppContainer FS/net jail and reports `active: false`).
  3. Inside the worker, pure-Rust `rar-rs` (`BSD-2-Clause`) runs strictly read-only. External `unrar`/`rar` binary discovery in `rar_engine.rs` is diagnostic-only (no Tier-2 execution bridge is wired yet).
  4. Creating `.rar` archives is NEVER implemented in-house and returns `CoreError::ExternalEngineMissing`.
