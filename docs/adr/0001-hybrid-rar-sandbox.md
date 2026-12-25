# ADR 0001: Hybrid Read-Only RAR Architecture & OS Sandbox

- **Status:** Accepted (2026-12)
- **Context:** `rsrar` is licensed under `MIT OR Apache-2.0`. Official C++ `UnRAR` is non-free and incompatible with clean permissive distribution, while third-party RAR compressors carry legal risk against RARLAB terms.
- **Decision:**
  1. `rsrar-formats` includes a safe `winnow` magic/header inspector for RAR4 (`52 61 72 21 1A 07 00`) and RAR5/7 (`52 61 72 21 1A 07 01 00`).
  2. Full RAR decompression runs inside an isolated child process (`rsrar-worker`) jailed before reading untrusted bytes (macOS Seatbelt, Linux Landlock+seccomp-bpf, Windows AppContainer/Restricted Token + JobObject).
  3. Inside the worker, Tier 1 uses pure-Rust `rar-rs` (`BSD-2-Clause`) strictly read-only; Tier 2 delegates to user-installed `unrar >= 7.30` if present.
  4. Creating `.rar` archives is NEVER implemented in-house; it is only enabled when an external user-installed `rar` / `Rar.exe` is detected and invoked directly via `Command::args` (no shell).
