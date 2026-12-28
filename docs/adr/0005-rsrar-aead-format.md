# ADR 0005: `.rsrar` v1 STREAM AEAD Vault Format

- **Status:** Accepted (2026-12)
- **Context:** Standard ZIP AE-2 leaves filenames unencrypted and uses legacy PBKDF2-HMAC-SHA1 (1000 iterations). Users need a modern authenticated container with optional 2FA keyfiles and truncation/reordering protection.
- **Decision:**
  1. 64-byte cleartext header: `magic = b"RSRAR\x01\x00\x00"`, `cipher_id` (`0x01` ChaCha20-Poly1305, `0x02` AES-256-GCM), `flags` (`bit0` keyfile 2FA, `bit1` inner tar+zstd), Argon2id params (`256 MiB`, `t=3`, `p=4`), `chunk_size` (`1 MiB`), `salt` (`32B`), `nonce_prefix` (`8B`).
  2. Key derivation: optional `BLAKE3(keyfile)` mixed via `blake3::Hasher::new_keyed` domain-separated KDF with password, then `Argon2id` -> master key -> independent header & chunk subkeys (`blake3::derive_key`).
  3. Encrypted metadata block authenticated with the 64-byte header as AAD.
  4. Chunked STREAM AEAD: 12-byte nonce `[prefix[0..3] | chunk_idx_be[0..8] | is_last (0x00|0x01)]`, authenticating header on chunk 0. All secret material wrapped in `Zeroizing` and best-effort `mlock`/`VirtualLock`.
