<div align="center">
  <img src="gui/src-tauri/icons/128x128@2x.png" width="96" height="96" alt="rsrar logo" />

  <h1>rsrar</h1>

  <p>
    <strong>Pure-Rust, zero-trust cross-platform archive manager &amp; encrypted STREAM AEAD vault.</strong><br />
    2,000,000+ entry virtualized explorer · OS-sandboxed RAR worker · HTTP/S3 Byte-Range streaming · <code>rsrar</code> / <code>rr</code> CLI
  </p>

  <p>
    <a href="https://github.com/perlyer/rsrar/actions/workflows/ci.yml"><img src="https://github.com/perlyer/rsrar/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="https://github.com/perlyer/rsrar/releases"><img src="https://img.shields.io/github/v/release/perlyer/rsrar?color=D8642E&label=release" alt="Release" /></a>
    <img src="https://img.shields.io/badge/rust-2024_edition-BC442A?logo=rust" alt="Rust 2024" />
    <img src="https://img.shields.io/badge/codecs-100%25_Pure_Rust-2E8B57" alt="100% Pure Rust" />
    <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-4A5568" alt="License: MIT OR Apache-2.0" /></a>
  </p>

  <p>
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_x64-setup.exe"><img src="docs/assets/os-windows.svg" width="16" height="16" align="absmiddle" alt="Windows" /> <strong>Windows x64</strong></a>
    &nbsp;·&nbsp;
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_aarch64.dmg"><img src="docs/assets/os-macos.svg" width="16" height="16" align="absmiddle" alt="macOS Apple Silicon" /> <strong>macOS (Apple Silicon)</strong></a>
    &nbsp;·&nbsp;
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_x64.dmg"><img src="docs/assets/os-macos-intel.svg" width="16" height="16" align="absmiddle" alt="macOS Intel" /> <strong>macOS (Intel)</strong></a>
    &nbsp;·&nbsp;
    <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_amd64.AppImage"><img src="docs/assets/os-linux.svg" width="16" height="16" align="absmiddle" alt="Linux" /> <strong>Linux x64</strong></a>
  </p>

  <p>
    <strong>English</strong> · <a href="README.ru.md">Русский</a>
    &nbsp;&nbsp;|&nbsp;&nbsp;
    <a href="https://perlyer.github.io/rsrar/"><strong>Website</strong></a> ·
    <a href="#highlights">Highlights</a> ·
    <a href="#formats">Formats</a> ·
    <a href="#installation">Install</a> ·
    <a href="#cli-quickstart">CLI</a> ·
    <a href="#architecture">Architecture</a> ·
    <a href="https://github.com/perlyer/rsrar/releases">Releases</a>
  </p>
</div>

<p align="center">
  <img src="docs/assets/hero-explorer.png" width="100%" alt="rsrar 3-pane archive explorer inspecting 1.24M entries with live Rust syntax preview" />
</p>

---

## Why `rsrar`?

Traditional archive utilities parse untrusted compressed streams inside the main UI process using C/C++ decoders, unpack entries directly with ambient filesystem paths, and choke on repositories or datasets exceeding a few hundred thousand files.

`rsrar` rethinks archive management from first principles in **100% Pure Rust** (`zero` C/C++ `-sys` archive, compression, D-Bus, or TLS bindings — enforced in CI by `cargo-deny`):

| Capability | How `rsrar` Engineers It |
| --- | --- |
| **Zero-Trust Extraction** | All writes go exclusively through capability-bound `cap-std` directory handles (`CapStdExtractionSink`) into `.rsrar-part` staging files. Symlinks & hardlinks are deferred to pass 2 (`finalize_links()`) and confined to the extraction root. |
| **Quarantine & Zip-Bomb Defense** | Overlapping-extent detection (`zbsm.zip`), dynamic ratio ceilings (`1000:1` after `64 MiB`), free-space reserve quotas, and transactional Mark-of-the-Web / `com.apple.quarantine` / `user.xdg.origin.url` stamping **before** `chmod` and atomic `rename`. |
| **OS-Jailed RAR Sandbox** | RAR4/RAR5/RAR7 archives are decoded out-of-process inside `rsrar-worker` using read-only pure-Rust `rar-rs`, self-jailed via **macOS Seatbelt** or **Linux Landlock + seccomp-bpf** (and **Windows JobObject** 1 GiB/UI resource caps — no Windows FS/network jail yet) *before* reading the first archive byte. |
| **2,000,000+ Entry VFS** | Flat `48-byte` Structure-of-Arrays (`ArchiveIndex`) arena with parallel `rayon` sorting and 11 supported encodings (`UTF-8`, `CP866`, `Windows-1251`, `Shift-JIS`, `GBK`, `Big5`, `EUC-KR`, `Windows-1252`, `CP437`, `CP850`, `CP852`). Zero JSON arrays cross IPC — only visible rows stream via binary `"RSRV"` frames (`24-byte` header + `52-byte` row descriptor). |
| **`.rsrar` STREAM AEAD Vault** | Chunked authenticated encryption (`ChaCha20-Poly1305` / `AES-256-GCM`), `Argon2id` (`256 MiB`, `t=3`, `p=4`), domain-separated keyed BLAKE3 (`blake3::Hasher::new_keyed`) with optional 2FA keyfile, full filename/header encryption, `Zeroizing` + ref-counted `mlock`/`VirtualLock`, and OS Keychain integration. |
| **Remote HTTP & S3 Range** | Browse, search, preview, and extract single files from multi-gigabyte remote `.zip` archives over `HTTP/HTTPS` Byte-Range and `S3 SigV4` with sparse page caching and ETag mutation checks. |
| **`< 75 KiB gzip` Native UI** | Tauri v2 + SolidJS 1.9 desktop app (`~74.7 KiB` total JS+CSS gzipped; `< 15 KiB` `quick-progress.html`), warm obsidian &amp; terracotta Rust theme, native OS file &amp; folder icons (`SHGetFileInfoW` / `NSWorkspace`), `90%–140%` Interface Scale (`Ctrl/⌘ + =`), OS-adaptive tactile 3D shortcut keycaps, `syntect` Quick Look, `F4` Live Edit watcher, native OS Drag-Out, `Auto / English / Русский` localization, and Ed25519 minisign-verified auto-updates. |

---

<a id="highlights"></a>
## Visual Tour

### Real-Time `"RSRQ"` Queue Telemetry & Throughput Sparklines

Background tasks stream binary `"RSRQ"` frames directly to a 60 fps `<canvas>` sparkline with per-task I/O priority controls, pause/resume, and a lightweight `~11.7 KiB gzip` (`< 15 KiB` budget) Quick-Extract mini progress window.

<p align="center">
  <img src="docs/assets/queue-telemetry.png" width="100%" alt="rsrar real-time task queue telemetry and throughput sparklines" />
</p>

<table>
  <tr>
    <td width="50%" valign="top">
      <h4>Create Archive &amp; <code>.rsrar</code> AEAD Vaults</h4>
      <p>One-click presets, live RAM estimator, Smart Compression (auto-<code>Store</code> for high-entropy media), <code>.gitignore</code> filtering, and 1:1 <code>rsrar_cli::serializer</code> CLI preview.</p>
      <img src="docs/assets/create-vault.png" width="100%" alt="Create Archive and .rsrar STREAM AEAD Vault dialog" />
    </td>
    <td width="50%" valign="top">
      <h4>OS Shell Integration &amp; Sandbox Diagnostics</h4>
      <p>Live sandbox inspection, HTTP/S3 Range page cache controls, one-click default handler registration for 25+ archive formats, and Finder / Explorer context menus.</p>
      <img src="docs/assets/settings-system.png" width="100%" alt="Settings dialog with sandbox diagnostics and OS file associations" />
    </td>
  </tr>
</table>

---

<a id="formats"></a>
## Supported Formats

| Access | Extensions & Containers | Codecs & Cryptography |
| --- | --- | --- |
| **Read & Write** | `.tar.zst`, `.7z`, `.zip`, `.tar`, `.tar.gz` / `.tgz`, `.tar.xz` / `.txz`, `.tar.bz2` / `.tbz2`, `.tar.lz4`, `.tar.br`, `.zst`, `.gz`, `.xz`, `.bz2`, `.lz4`, `.br`, `.rsrar`, `.tar.zst.rsrar`, `.tar.gz.rsrar`, split volumes (`.001`) | Zstd, LZMA / LZMA2 (`7z` AES-256 + encrypted headers), Deflate (`zlib-rs`), BZip2, LZ4, Brotli, ZIP WinZip `AE-2`, `.rsrar` v1 STREAM AEAD (`ChaCha20-Poly1305` / `AES-256-GCM` + `Argon2id`) |
| **Read-Only** | `.rar` (RAR4 / RAR5 / RAR7), `.iso` / `.udf`, `.dmg`, `.wim`, `.cab`, `.msi` (CFB), `.deb`, `.rpm`, `.squashfs` / `.AppImage` | Pure-Rust `rar-rs` strictly read-only inside jailed `rsrar-worker` (external `unrar`/`rar` detection is diagnostic-only) |

---

<a id="installation"></a>
## Installation

### Prebuilt Binaries & Desktop Installers

<table align="center">
  <tr>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_x64-setup.exe">
        <img src="docs/assets/os-windows.svg" width="44" height="44" alt="Windows" /><br />
        <strong>Windows</strong>
      </a><br />
      <sub>x64 · Windows 10 / 11</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_x64-setup.exe"><strong>Setup (.exe)</strong></a> ·
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_x64_en-US.msi">.msi</a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar-cli-x86_64-pc-windows-msvc.zip">CLI x64</a> · <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar-cli-aarch64-pc-windows-msvc.zip">CLI ARM64</a></sub>
    </td>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_aarch64.dmg">
        <img src="docs/assets/os-macos.svg" width="44" height="44" alt="macOS Apple Silicon" /><br />
        <strong>macOS (Apple Silicon)</strong>
      </a><br />
      <sub>M1 / M2 / M3 / M4</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_aarch64.dmg"><strong>.dmg (aarch64)</strong></a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar-cli-aarch64-apple-darwin.tar.gz">CLI aarch64</a></sub>
    </td>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_x64.dmg">
        <img src="docs/assets/os-macos-intel.svg" width="44" height="44" alt="macOS Intel" /><br />
        <strong>macOS (Intel)</strong>
      </a><br />
      <sub>x86_64 Macs</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_x64.dmg"><strong>.dmg (x64)</strong></a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar-cli-x86_64-apple-darwin.tar.gz">CLI x86_64</a></sub>
    </td>
    <td align="center" width="25%">
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_amd64.AppImage">
        <img src="docs/assets/os-linux.svg" width="44" height="44" alt="Linux" /><br />
        <strong>Linux</strong>
      </a><br />
      <sub>x64 / ARM64 CLI</sub><br /><br />
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_amd64.AppImage"><strong>.AppImage</strong></a> ·
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar_0.1.3_amd64.deb">.deb</a> ·
      <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar-0.1.3-1.x86_64.rpm">.rpm</a><br />
      <sub><a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar-cli-x86_64-unknown-linux-gnu.tar.gz">CLI x64</a> · <a href="https://github.com/perlyer/rsrar/releases/download/v0.1.3/rsrar-cli-aarch64-unknown-linux-gnu.tar.gz">CLI ARM64</a></sub>
    </td>
  </tr>
</table>

All releases, SHA-256 / BLAKE3 checksums, and `.sig` updater signatures are published on [**GitHub Releases**](https://github.com/perlyer/rsrar/releases/latest).

> [!NOTE]
> **macOS Gatekeeper (ad-hoc signed open-source build):** After dragging `rsrar.app` into `/Applications`, if macOS says the app cannot be opened or is "damaged", clear the browser quarantine attribute once:
> ```bash
> xattr -cr /Applications/rsrar.app
> ```

### Package Managers

```bash
# macOS (Homebrew Tap)
brew install --cask perlyer/tap/rsrar

# Windows (Winget / Scoop)
winget install perlyer.rsrar
scoop install rsrar

# Arch Linux (AUR)
paru -S rsrar-bin
```

*(Packaging manifests for Homebrew, Winget, Scoop, AUR, and Flatpak live in [`packaging/`](packaging/).)*

### Default Archive Handler & OS Context Menus

During Windows Setup (interactive checkboxes for default archive associations, Windows Explorer context menu, adding `rsrar` CLI to `PATH`, and optional launch at sign-in) — or on any OS via **Settings -> System & Cache** or the CLI — `rsrar` can register itself as the default handler for `.rar`, `.7z`, `.zip`, `.tar.zst`, `.rsrar`, `.iso`, and 20+ other archive extensions, and install one-click **Extract Here** actions in macOS Finder Quick Actions, Windows Explorer, KDE Dolphin, GNOME Nautilus, and Nemo:

```bash
rsrar config register-associations
rsrar config install-desktop-actions
```

---

<a id="cli-quickstart"></a>
## CLI Quickstart (`rsrar` / `rr`)

`rsrar` ships with a short alias binary `rr`, supports `--json` (summary JSON) and `--ndjson` (streaming NDJSON progress events), and accepts `--password-stdin`, `--password-fd`, `--password-file`, `RSRAR_PASSWORD`, and `--keyfile` / `RSRAR_KEYFILE` across archive and inspection subcommands (`extract`, `compress`, `list`, `test`, `info`, `cat`).

```bash
# Smart-extract an archive (prevents tarbombs and double-nested folders automatically)
rsrar extract release.tar.zst

# Create a fast Zstd archive while respecting .gitignore rules
rr compress -f tar.zst -l 3 --gitignore workspace.tar.zst ./project

# Create an encrypted .rsrar STREAM AEAD vault (plaintext --password flag is rejected by design!)
printf '%s\n' "$VAULT_SECRET" \
  | rsrar compress -f tar.zst.rsrar --encrypt --encrypt-headers --password-stdin vault.tar.zst.rsrar ./secrets

# List or stream a single file from a remote archive over HTTP Range / S3 SigV4
rsrar remote ls https://example.com/sdk-bundle.zip
rsrar remote cat https://example.com/sdk-bundle.zip docs/API.md

# Compare two archives by BLAKE3 content digest
rsrar diff --deep v0.1.0.tar.zst v0.2.0.tar.zst

# Generate shell completions & check for Ed25519-signed updates
rsrar completions zsh > ~/.zfunc/_rsrar
rsrar update
```

<details>
<summary><strong>Standardized CLI Exit Codes</strong></summary>

| Code | Name | Meaning |
| --- | --- | --- |
| `0` | `Ok` | Operation completed cleanly |
| `1` | `PartialWarn` | Completed with non-fatal warnings |
| `2` | `UsageErr` | Invalid arguments or rejected insecure `--password <TEXT>` flag |
| `3` | `CorruptData` | Corrupt header, AEAD tag failure, or CRC32/BLAKE3 mismatch |
| `4` | `AuthFailed` | Password or 2FA keyfile required or invalid |
| `5` | `SecurityBlock` | Blocked by security policy (path traversal, symlink escape, zip-bomb, quota) |
| `6` | `IoError` | Filesystem or network I/O failure |
| `7` | `Unsupported` | Unsupported archive format or missing external tool |
| `130` | `Cancelled` | Interrupted by user (`SIGINT` / cancel token) |

</details>

---

<a id="architecture"></a>
## Architecture

```mermaid
flowchart LR
  CLI["rsrar / rr CLI<br/>(NDJSON + TTY)"]
  GUI["SolidJS 1.9 UI<br/>(< 75 KiB gzip)"]
  Host["Tauri v2 Host<br/>(rsrar-gui)"]
  VFS["rsrar-vfs<br/>(48B SoA · 2M+ rows<br/>HTTP/S3 Range · FUSE)"]
  Sched["rsrar-scheduler<br/>(TaskQueue · Smart Extract)"]
  Core["rsrar-formats & rsrar-crypto<br/>(Pure-Rust Codecs · STREAM AEAD)"]
  Sink["rsrar-security<br/>(CapStdExtractionSink · MOTW · Quotas)"]
  Worker["rsrar-worker<br/>(Seatbelt / Landlock+seccomp / Win JobObject)"]

  CLI --> Sched
  GUI <-->|"Binary RSRV & RSRQ + rsrar-preview"| Host
  Host --> VFS
  Host --> Sched
  Sched --> Core
  Core --> Sink
  Core <-->|"postcard RPC over stdio"| Worker
```

### Workspace Crate Map

| Path | Crate / Package | `unsafe` Policy | Responsibility |
| --- | --- | --- | --- |
| [`crates/core`](crates/core) | `rsrar-core` | `#![forbid(unsafe_code)]` | Traits, `OperationPlan`, `CancelToken`, errors, `ExitCode` |
| [`crates/security`](crates/security) | `rsrar-security` | `#![deny(unsafe_code)]` | `CapStdExtractionSink`, path sanitizer, zip-bomb quotas, MOTW/xattr |
| [`crates/crypto`](crates/crypto) | `rsrar-crypto` | `#![deny(unsafe_code)]` | `.rsrar` STREAM AEAD, Argon2id + 2FA keyfile, AE-2, 7z AES, Keychain |
| [`crates/worker-sandbox`](crates/worker-sandbox) | `rsrar-worker-sandbox` | `#![deny(unsafe_code)]` | OS self-jail (`Seatbelt` / `Landlock`+`seccomp` / Windows `JobObject` limits), read-only RAR RPC |
| [`crates/formats`](crates/formats) | `rsrar-formats` | `#![forbid(unsafe_code)]` | Format magic registry and pure-Rust R/W & read-only container drivers |
| [`crates/vfs`](crates/vfs) | `rsrar-vfs` | `#![deny(unsafe_code)]` | 48B SoA `ArchiveIndex`, `"RSRV"` binary IPC (`52B` rows), HTTP/S3 Range, Linux FUSE |
| [`crates/scheduler`](crates/scheduler) | `rsrar-scheduler` | `#![forbid(unsafe_code)]` | `TaskQueue`, `"RSRQ"` telemetry, Smart Extract/Compress, shared archive `ops`, transactional output |
| [`crates/os-integration`](crates/os-integration) | `rsrar-os-integration` | `#![deny(unsafe_code)]` | Native Trash, Drag-Out, Live Edit watcher, file associations, context menus |
| [`crates/cli`](crates/cli) | `rsrar-cli` | `#![forbid(unsafe_code)]` | `rsrar` & `rr` binaries, NDJSON streaming, `serializer` (`serialize_plan_to_tokens` / `serialize_plan_to_string`), updater |
| [`gui/src-tauri`](gui/src-tauri) | `rsrar-gui` | `#![deny(unsafe_code)]` | Tauri v2 host, `rsrar-preview://` Range protocol, native tray & dialogs |
| [`gui/frontend`](gui/frontend) | `@rsrar/frontend` | Strict TypeScript | SolidJS 1.9 + Vite 6 dual-entrypoint UI (`explorer.html`, `quick-progress.html`) |

Deep-dive design rationale is documented in [`docs/adr/`](docs/adr/):
- [ADR 0001 — Hybrid Sandboxed RAR Architecture](docs/adr/0001-hybrid-rar-sandbox.md)
- [ADR 0002 — 48-Byte SoA VFS & Zero-JSON `"RSRV"` Binary IPC](docs/adr/0002-soa-vfs-binary-ipc.md)
- [ADR 0003 — `cap-std` Extraction Sink & Transactional MOTW](docs/adr/0003-cap-std-and-motw-security.md)
- [ADR 0004 — Native Per-OS Drag-Out](docs/adr/0004-native-drag-out-per-os.md)
- [ADR 0005 — `.rsrar` STREAM AEAD Encrypted Container](docs/adr/0005-rsrar-aead-format.md)
- [ADR 0006 — Build/Sign Isolation & Distro Update Policy](docs/adr/0006-build-sign-isolation.md)

---

## Building from Source

### Prerequisites

- **Rust `1.98+`** (2024 Edition, `resolver = "3"`)
- **Node.js `22+`** and **`pnpm 10+`** (for `@rsrar/frontend`)
- **Linux system packages** *(Ubuntu/Debian)*:
  `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libfuse3-dev pkg-config`

```bash
# 1. Build CLI (rsrar + rr) and sandboxed RAR worker
cargo build --release -p rsrar-cli -p rsrar-worker-sandbox

# 2. Build frontend & desktop GUI
pnpm --dir gui/frontend install --frozen-lockfile
pnpm --dir gui/frontend run build
cargo build --release -p rsrar-gui

# 3. Run full verification suite
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir gui/frontend run typecheck && pnpm --dir gui/frontend run test
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for engineering invariants and [SECURITY.md](SECURITY.md) for vulnerability disclosure.

---

<a id="license"></a>
## License

Licensed under either of:

- **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE))
- **MIT License** ([LICENSE-MIT](LICENSE-MIT))

at your option.
