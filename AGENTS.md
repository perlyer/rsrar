# AGENTS.md — `rsrar` Engineering Invariants

Cross-platform archive manager (`rsrar` CLI, `rsrar-gui` Tauri v2 + SolidJS, `rsrar-worker` sandboxed helper).
License: `MIT OR Apache-2.0`. Rust 2024 Edition (MSRV 1.98), `resolver = "3"`.

## Crate Ownership Map

| Path | Crate | `unsafe` Policy | Responsibility |
| --- | --- | --- | --- |
| `crates/core` | `rsrar-core` | `#![forbid(unsafe_code)]` | Traits, `CancelToken`, `OperationPlan`, errors, `ExitCode` |
| `crates/security` | `rsrar-security` | `#![deny(unsafe_code)]` | `cap-std` `CapStdExtractionSink`, path sanitizer, quotas, MOTW/xattr |
| `crates/crypto` | `rsrar-crypto` | `#![deny(unsafe_code)]` | `.rsrar` STREAM AEAD, Argon2id+2FA, AE-2, 7z AES, keyring/vault |
| `crates/worker-sandbox` | `rsrar-worker-sandbox` | `#![deny(unsafe_code)]` | OS self-jail (`Seatbelt`/`Landlock`+`seccomp`/Windows `JobObject` limits), postcard RPC, read-only RAR |
| `crates/formats` | `rsrar-formats` | `#![forbid(unsafe_code)]` | Format magic registry + R/W ZIP, 7z, TAR, streams, read-only images/RAR bridge |
| `crates/vfs` | `rsrar-vfs` | `#![deny(unsafe_code)]` | 48B SoA `ArchiveIndex` (2M+ rows), `"RSRV"` binary IPC, HTTP/S3 Range, encodings, Linux FUSE |
| `crates/scheduler` | `rsrar-scheduler` | `#![forbid(unsafe_code)]` | `TaskQueue`, `"RSRQ"` telemetry, Smart Extract/Compress, shared archive `ops`, transactional rollback |
| `crates/os-integration` | `rsrar-os-integration` | `#![deny(unsafe_code)]` | Native Trash (no `trash` crate), Drag-Out, Live Edit watcher, desktop actions, power |
| `crates/cli` | `rsrar-cli` | `#![forbid(unsafe_code)]` | `rsrar` binary (alias `rr`), pipes, NDJSON, `serializer` (`serialize_plan_to_tokens` / `serialize_plan_to_string`) |
| `gui/src-tauri` | `rsrar-gui` | `#![deny(unsafe_code)]` | Tauri v2 host, `rsrar-preview://` Range protocol, binary `Response`/`Channel` |
| `gui/frontend` | `@rsrar/frontend` | Strict TS | SolidJS 1.9 + Vite 6 dual-entrypoint (`explorer.html`, `quick-progress.html`) |

## Non-Negotiable Security & Architectural Invariants

1. **Extraction sink:** NEVER call `std::fs::File::create` or `tar::Archive::unpack` to extract archive entries. All writes MUST go through `rsrar_security::CapStdExtractionSink` / `SafeEntrySink`.
2. **Deferred links:** NEVER create symlinks or hardlinks during entry pass 1. Queue them for `finalize_links()` and reject external/absolute targets by default.
3. **MOTW / Quarantine:** Stamp `Zone.Identifier` / `com.apple.quarantine` / `user.xdg.origin.url` onto the open `.rsrar-part` file BEFORE applying `Read-Only` attributes and BEFORE atomic `rename`.
4. **Zero-JSON file lists:** NEVER send archive entry arrays from Rust to JS as JSON. Use binary `"RSRV"` `tauri::ipc::Response` via `vfs_get_viewport`.
5. **CLI parity:** Every field added to `CompressOpts` or `ExtractOpts` MUST be wired into `rsrar_cli::serializer` (`serialize_plan_to_tokens` / `serialize_plan_to_string`) and covered by the `proptest` roundtrip test.
6. **Secret hygiene:** NEVER accept `--password <TEXT>` on the CLI. Use TTY prompt, `--password-stdin`, `--password-fd`, `--password-file`, or `RSRAR_PASSWORD` (cleared at startup).
7. **RAR licensing:** `rar-rs` is strictly Read-Only inside `rsrar-worker-sandbox`. Never implement in-house RAR creation; external `unrar`/`rar` binary discovery in `rar_engine.rs` is currently diagnostic-only (no external invocation bridge).
8. **No panics in library code:** `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, `dbg!()` are denied workspace-wide outside `#[cfg(test)]`.
9. **Pure-Rust codecs:** No C `zstd-sys`, `libz-sys`, `openssl-sys`, `unrar_sys`, `sevenz-rust`, `trash`, or `nucleo-matcher` (`MPL-2.0`).

## Architecture Decision Records

Read the relevant ADR in `docs/adr/` before modifying its subsystem:
- `0001-hybrid-rar-sandbox.md`
- `0002-soa-vfs-binary-ipc.md`
- `0003-cap-std-and-motw-security.md`
- `0004-native-drag-out-per-os.md`
- `0005-rsrar-aead-format.md`
- `0006-build-sign-isolation.md`

## Verification Commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir gui/frontend run typecheck && pnpm --dir gui/frontend run test && pnpm --dir gui/frontend run build
```

## Release & Local macOS Publishing

`.github/workflows/release.yml` builds Linux (`x86_64`/`aarch64` CLI + `x86_64` GUI) and Windows (`x86_64`/`aarch64` CLI + `x86_64` GUI) on tag push (`v*`). macOS CLI archives (`SHA256SUMS` + `BLAKE3SUMS`), `.dmg` bundles (`aarch64-apple-darwin` and `x86_64-apple-darwin`), and signed Tauri updater bundles (`latest.json` merge) are built and uploaded locally on Apple Silicon via `scripts/release-macos.sh`.

### Release Checklist

1. **Version bump (keep all in sync):** `Cargo.toml` (workspace + internal crate deps), `Cargo.lock`, `gui/src-tauri/tauri.conf.json`, `gui/frontend/package.json`, `gui/frontend/src/features/dialogs/SettingsDialog.tsx`, `README.md`, `README.ru.md`, `docs/index.html`, `docs/sitemap.xml` (`lastmod`), `CHANGELOG.md` (promote `[Unreleased]`), `packaging/*`, and `platform/windows-shell/{Cargo.toml,Cargo.lock,AppxManifest.xml}`.
2. **Verify locally:** run all commands in `## Verification Commands` above and confirm bundle sizes stay within `gui/frontend/AGENTS.md` budgets.
3. **Tag & push:** commit, tag `vX.Y.Z`, and push to trigger `.github/workflows/release.yml`.
4. **Build & publish macOS (avoid `latest.json` race):**
   - Wait for `release.yml` (`gui-updater` + `cli`) to finish **before** uploading so `latest.json` already contains Linux/Windows entries, **or** build locally in parallel with `--skip-upload` and upload once CI completes with `--upload-only`:
   ```bash
   ./scripts/release-macos.sh                                   # build aarch64 + x86_64 and upload (after CI finishes)
   ./scripts/release-macos.sh --skip-upload                     # build locally while CI runs
   ./scripts/release-macos.sh --upload-only                     # upload prepared artifacts & merge darwin into latest.json
   ./scripts/release-macos.sh --targets aarch64-apple-darwin --skip-upload
   ```
   - **Signing key:** set `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if encrypted) or place the minisign private key matching `gui/src-tauri/tauri.conf.json` in `~/.tauri/rsrar.key` (`chmod 600`). Without it, `.dmg` builds succeed but `.app.tar.gz.sig` and `latest.json` darwin updater entries are skipped.
   - **Sandboxed agent shells:** if `gh` hits TLS/network restrictions inside an agent sandbox, run `./scripts/release-macos.sh --skip-upload` in the agent and `./scripts/release-macos.sh --upload-only` from a normal macOS terminal.
