# Contributing to `rsrar`

Thank you for contributing to `rsrar`! All contributions are dual-licensed under `MIT OR Apache-2.0`.

## Engineering Invariants

Before modifying a subsystem, read [`AGENTS.md`](AGENTS.md) and the corresponding Architecture Decision Record in [`docs/adr/`](docs/adr/):

- **Pure-Rust core:** Do not introduce C/C++ `-sys` archive or TLS bindings (`zstd-sys`, `libz-sys`, `liblzma-sys`, `openssl-sys`, `unrar_sys`, `onig_sys`), `sevenz-rust`, `trash`, or `nucleo-matcher`. Run `cargo deny check` to verify.
- **Safe extraction:** Route all archive entry extraction through `rsrar_security::CapStdExtractionSink`.
- **No panics in library/production code:** `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, and `dbg!()` are denied workspace-wide outside `#[cfg(test)]`.
- **Zero-JSON file lists:** Keep archive directory listings on the `"RSRV"` binary IPC protocol (`vfs_get_viewport`).
- **CLI parity:** Any field added to `CompressOpts` or `ExtractOpts` must be wired into `rsrar_cli::serializer` (`serialize_plan_to_tokens` / `serialize_plan_to_string`) and covered by the `proptest` roundtrip suite.
- **Frontend bundle budget:** Keep `@rsrar/frontend` total JS+CSS `< 80 KiB gzip` and `quick-progress.html` `< 15 KiB gzip`.

## Verification Suite

Run all checks locally before opening a pull request:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm --dir gui/frontend run typecheck
pnpm --dir gui/frontend run test
pnpm --dir gui/frontend run build
```

## Local macOS Releases

Linux and Windows releases build in GitHub Actions (`.github/workflows/release.yml`); macOS `aarch64` and `x86_64` releases are built locally on Apple Silicon via [`scripts/release-macos.sh`](scripts/release-macos.sh) (see [`AGENTS.md`](AGENTS.md) and [`docs/adr/0006-build-sign-isolation.md`](docs/adr/0006-build-sign-isolation.md)).

## Commit Messages

Use [Conventional Commits](https://www.conventionalcommits.org/) in English (for example: `feat(vfs): ...`, `fix(security): ...`, `docs: ...`, `ci: ...`) with a concise imperative subject line (`<= 72` chars) and an explanatory body when the motivation or trade-offs are non-obvious.
