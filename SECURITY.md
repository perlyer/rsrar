# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Security Architecture

`rsrar` treats every archive header, filename, link target, and compressed stream as untrusted input:

1. **Capability-Scoped Extraction (`ADR 0003`):** All filesystem writes go exclusively through `rsrar_security::CapStdExtractionSink` (`cap-std` directory capabilities). Direct `std::fs::File::create` or `tar::Archive::unpack` extraction is prohibited.
2. **Deferred Two-Phase Links:** Symlinks and hardlinks are never materialized during pass 1; they are validated and committed in `finalize_links()`, blocking external and absolute targets by default.
3. **Quarantine / Mark-of-the-Web Preservation:** `Zone.Identifier`, `com.apple.quarantine`, and `user.xdg.origin.url` are stamped onto open `.rsrar-part` descriptors before applying read-only permissions and before atomic `rename`.
4. **Zip-Bomb & Resource Quotas:** Overlapping archive extents (`zbsm.zip`) are rejected prior to extraction, and `QuotaGuardWriter` enforces dynamic compression-ratio (`1000:1` after `64 MiB` by default) and disk-space reserves.
5. **Process-Isolated RAR Parsing (`ADR 0001`):** RAR decompression runs inside `rsrar-worker`, which drops privileges via macOS Seatbelt, Linux Landlock + seccomp-bpf, or Windows AppContainer/Restricted Token + JobObject before reading untrusted bytes.
6. **Secret Hygiene:** Plaintext `--password <TEXT>` CLI flags are rejected with exit code `2` to prevent process-table (`ps`) leaks. Secrets are read via `--password-stdin`, `--password-fd`, `--password-file`, or `RSRAR_PASSWORD` (scrubbed at startup) and stored in `Zeroizing` buffers.
7. **Signed Updates (`ADR 0006`):** In-app updates require cryptographic Ed25519 minisign verification (`tauri-plugin-updater`) and are automatically disabled when `RSRAR_PACKAGED_BY_DISTRO=1`.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for suspected security vulnerabilities (such as path traversal, symlink escape, sandbox bypass, memory exhaustion, or cryptographic flaws).

Instead, report vulnerabilities privately via [GitHub Private Vulnerability Reporting](https://github.com/perlyer/rsrar/security/advisories/new). Include:

- Affected `rsrar` version, OS, and architecture
- Minimal proof-of-concept archive or reproduction steps
- Expected vs. observed behavior

We aim to acknowledge reports within 48 hours and coordinate a fix and advisory release promptly.
