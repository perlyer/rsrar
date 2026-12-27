//! `.rsrar` v1 STREAM AEAD vault container (ADR 0005).
//!
//! Defends against:
//! - 1-bit tampering anywhere in header, metadata, or payload chunks
//! - chunk reordering (monotonic `chunk_index` in AEAD nonce)
//! - tail truncation (explicit `is_last = 0x01` flag in final chunk nonce)
//! - header substitution (64-byte header bound as AAD)

use aes_gcm::Aes256Gcm;
use chacha20poly1305::ChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use rsrar_core::CoreError;
use serde::{Deserialize, Serialize};

use crate::kdf::Argon2Params;
mod reader;
mod writer;
pub use reader::RsrarDecryptReader;
pub use writer::RsrarEncryptWriter;

/// 8-byte `.rsrar` v1 file magic.
pub const RSRAR_MAGIC: &[u8; 8] = b"RSRAR\x01\x00\x00";

/// Cleartext container header length in bytes.
pub const HEADER_SIZE: usize = 64;

/// Default streaming chunk size (`1 MiB`).
pub const DEFAULT_CHUNK_SIZE: u32 = 1_048_576;

/// Header flag: 2FA keyfile required for key derivation.
pub const FLAG_HAS_KEYFILE_2FA: u8 = 0x01;

/// Header flag: inner stream is `tar+zstd`.
pub const FLAG_INNER_ZSTD_TAR: u8 = 0x02;

/// AEAD cipher identifier stored in header byte 8.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CipherId {
    #[default]
    ChaCha20Poly1305 = 0x01,
    Aes256Gcm = 0x02,
}

impl CipherId {
    fn from_u8(v: u8) -> Result<Self, CoreError> {
        match v {
            0x01 => Ok(Self::ChaCha20Poly1305),
            0x02 => Ok(Self::Aes256Gcm),
            _ => Err(CoreError::CorruptData(format!(
                "unknown .rsrar cipher id: {v:#x}"
            ))),
        }
    }
}

/// Returns `true` if `prefix` begins with the `.rsrar` v1 magic bytes.
#[must_use]
pub fn is_rsrar_magic(prefix: &[u8]) -> bool {
    prefix.starts_with(RSRAR_MAGIC)
}

/// 64-byte cleartext container header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerHeader {
    pub cipher: CipherId,
    pub flags: u8,
    pub argon2: Argon2Params,
    pub chunk_size: u32,
    pub salt: [u8; 32],
    pub nonce_prefix: [u8; 8],
}

impl ContainerHeader {
    /// Creates a new header populated with CSPRNG salt and nonce prefix.
    ///
    /// # Errors
    /// Returns [`CoreError::InvalidArgument`] if parameters are out of bounds,
    /// or [`CoreError::Internal`] if the OS CSPRNG fails.
    pub fn new_random(
        cipher: CipherId,
        flags: u8,
        argon2: Argon2Params,
        chunk_size: u32,
    ) -> Result<Self, CoreError> {
        let clamped_chunk = chunk_size.max(4096);
        if clamped_chunk > 64 * 1024 * 1024 {
            return Err(CoreError::InvalidArgument(format!(
                "invalid .rsrar chunk size: {clamped_chunk}"
            )));
        }
        if !(8..=2_097_152).contains(&argon2.m_cost_kib)
            || !(1..=32).contains(&argon2.t_cost)
            || !(1..=64).contains(&argon2.p_cost)
        {
            return Err(CoreError::InvalidArgument(
                "invalid .rsrar Argon2id parameters".to_owned(),
            ));
        }
        let mut salt = [0u8; 32];
        let mut nonce_prefix = [0u8; 8];
        getrandom::fill(&mut salt)
            .map_err(|e| CoreError::Internal(format!("CSPRNG error: {e}")))?;
        getrandom::fill(&mut nonce_prefix)
            .map_err(|e| CoreError::Internal(format!("CSPRNG error: {e}")))?;
        Ok(Self {
            cipher,
            flags,
            argon2,
            chunk_size: clamped_chunk,
            salt,
            nonce_prefix,
        })
    }

    /// Serializes the header to exactly 64 bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; HEADER_SIZE] {
        let mut out = [0u8; HEADER_SIZE];
        out[0..8].copy_from_slice(RSRAR_MAGIC);
        out[8] = self.cipher as u8;
        out[9] = self.flags;
        out[10..14].copy_from_slice(&self.argon2.m_cost_kib.to_le_bytes());
        out[14..18].copy_from_slice(&self.argon2.t_cost.to_le_bytes());
        out[18..20].copy_from_slice(&self.argon2.p_cost.to_le_bytes());
        out[20..24].copy_from_slice(&self.chunk_size.to_le_bytes());
        out[24..56].copy_from_slice(&self.salt);
        out[56..64].copy_from_slice(&self.nonce_prefix);
        out
    }

    /// Parses a 64-byte header.
    ///
    /// # Errors
    /// Returns [`CoreError::CorruptData`] on bad magic, cipher ID, or invalid sizes.
    pub fn decode(raw: &[u8; HEADER_SIZE]) -> Result<Self, CoreError> {
        if !is_rsrar_magic(raw) {
            return Err(CoreError::CorruptData(
                "invalid .rsrar magic bytes".to_owned(),
            ));
        }
        let cipher = CipherId::from_u8(raw[8])?;
        let flags = raw[9];
        let m_cost_kib = u32::from_le_bytes([raw[10], raw[11], raw[12], raw[13]]);
        let t_cost = u32::from_le_bytes([raw[14], raw[15], raw[16], raw[17]]);
        let p_cost = u16::from_le_bytes([raw[18], raw[19]]);
        let chunk_size = u32::from_le_bytes([raw[20], raw[21], raw[22], raw[23]]);
        if !(8..=2_097_152).contains(&m_cost_kib) {
            return Err(CoreError::CorruptData(format!(
                "invalid .rsrar Argon2id memory cost: {m_cost_kib} KiB"
            )));
        }
        if !(1..=32).contains(&t_cost) {
            return Err(CoreError::CorruptData(format!(
                "invalid .rsrar Argon2id time cost: {t_cost}"
            )));
        }
        if !(1..=64).contains(&p_cost) {
            return Err(CoreError::CorruptData(format!(
                "invalid .rsrar Argon2id parallelism: {p_cost}"
            )));
        }
        if !(1024..=64 * 1024 * 1024).contains(&chunk_size) {
            return Err(CoreError::CorruptData(format!(
                "invalid .rsrar chunk size: {chunk_size}"
            )));
        }
        let mut salt = [0u8; 32];
        salt.copy_from_slice(&raw[24..56]);
        let mut nonce_prefix = [0u8; 8];
        nonce_prefix.copy_from_slice(&raw[56..64]);
        Ok(Self {
            cipher,
            flags,
            argon2: Argon2Params {
                m_cost_kib,
                t_cost,
                p_cost,
            },
            chunk_size,
            salt,
            nonce_prefix,
        })
    }

    /// Returns `true` if a 2FA keyfile is required.
    #[must_use]
    pub const fn requires_keyfile(&self) -> bool {
        (self.flags & FLAG_HAS_KEYFILE_2FA) != 0
    }
}

/// Encrypted metadata stored immediately after the 64-byte header.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerMetadata {
    pub inner_format: String,
    pub original_name: Option<String>,
    pub created_unix_sec: Option<i64>,
    pub uncompressed_hint: Option<u64>,
}

pub(super) fn stream_nonce(prefix: &[u8; 8], chunk_index: u64, is_last: bool) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0..3].copy_from_slice(&prefix[0..3]);
    n[3..11].copy_from_slice(&chunk_index.to_be_bytes());
    n[11] = u8::from(is_last);
    n
}

pub(super) fn aead_encrypt(
    cipher: CipherId,
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, CoreError> {
    let payload = Payload {
        msg: plaintext,
        aad,
    };
    match cipher {
        CipherId::ChaCha20Poly1305 => {
            let c = ChaCha20Poly1305::new(key.into());
            c.encrypt(nonce.into(), payload)
                .map_err(|_| CoreError::Internal("ChaCha20-Poly1305 encrypt failed".to_owned()))
        }
        CipherId::Aes256Gcm => {
            let c = Aes256Gcm::new(key.into());
            c.encrypt(nonce.into(), payload)
                .map_err(|_| CoreError::Internal("AES-256-GCM encrypt failed".to_owned()))
        }
    }
}

pub(super) fn aead_decrypt(
    cipher: CipherId,
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CoreError> {
    let payload = Payload {
        msg: ciphertext,
        aad,
    };
    match cipher {
        CipherId::ChaCha20Poly1305 => {
            let c = ChaCha20Poly1305::new(key.into());
            c.decrypt(nonce.into(), payload).map_err(|_| {
                CoreError::AuthFailed(
                    "AEAD authentication failed (wrong password or corrupted data)".to_owned(),
                )
            })
        }
        CipherId::Aes256Gcm => {
            let c = Aes256Gcm::new(key.into());
            c.decrypt(nonce.into(), payload).map_err(|_| {
                CoreError::AuthFailed(
                    "AEAD authentication failed (wrong password or corrupted data)".to_owned(),
                )
            })
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation
)]
mod tests {
    use super::*;
    use crate::secret::{KeyfileDigest, SecretPassword};
    use std::io::{Read, Write};

    fn roundtrip_bytes(cipher: CipherId, data: &[u8], chunk_size: u32, use_kf: bool) -> Vec<u8> {
        let pw = SecretPassword::from_bytes(b"correct horse battery staple".to_vec());
        let kf = use_kf.then(|| KeyfileDigest::from_bytes(b"secret-2fa-keyfile"));
        let meta = ContainerMetadata {
            inner_format: "tar.zst".to_owned(),
            original_name: Some("backup.tar.zst".to_owned()),
            created_unix_sec: Some(1_766_654_000),
            uncompressed_hint: Some(data.len() as u64),
        };
        let mut enc = RsrarEncryptWriter::create(
            Vec::new(),
            cipher,
            FLAG_INNER_ZSTD_TAR,
            Argon2Params::fast_test(),
            chunk_size,
            &pw,
            kf.as_ref(),
            &meta,
        )
        .unwrap();
        enc.write_all(data).unwrap();
        let sealed = enc.finish().unwrap();

        let mut dec = RsrarDecryptReader::open(&sealed[..], &pw, kf.as_ref()).unwrap();
        assert_eq!(dec.metadata(), &meta);
        let mut out = Vec::new();
        dec.read_to_end(&mut out).unwrap();
        assert_eq!(out, data);
        sealed
    }

    #[test]
    fn roundtrip_empty_and_multichunk_both_ciphers() {
        roundtrip_bytes(CipherId::ChaCha20Poly1305, b"", 4096, false);
        let big: Vec<u8> = (0..(4096 * 3 + 123)).map(|i| (i % 251) as u8).collect();
        roundtrip_bytes(CipherId::ChaCha20Poly1305, &big, 4096, true);
        roundtrip_bytes(CipherId::Aes256Gcm, &big, 4096, false);
    }

    #[test]
    fn detects_tamper_truncation_and_wrong_keyfile() {
        let big: Vec<u8> = vec![0x42u8; 4096 * 2 + 55];
        let sealed = roundtrip_bytes(CipherId::ChaCha20Poly1305, &big, 4096, true);
        let pw = SecretPassword::from_bytes(b"correct horse battery staple".to_vec());
        let kf = KeyfileDigest::from_bytes(b"secret-2fa-keyfile");
        let wrong_kf = KeyfileDigest::from_bytes(b"wrong-keyfile");

        // Wrong keyfile rejected.
        assert!(RsrarDecryptReader::open(&sealed[..], &pw, Some(&wrong_kf)).is_err());
        // Missing keyfile rejected.
        assert!(RsrarDecryptReader::open(&sealed[..], &pw, None).is_err());

        // 1-bit flip in middle of payload rejected.
        let mut flipped = sealed.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0x01;
        let mut dec = RsrarDecryptReader::open(&flipped[..], &pw, Some(&kf)).unwrap();
        let mut out = Vec::new();
        assert!(dec.read_to_end(&mut out).is_err());

        // Truncated tail rejected.
        let truncated = &sealed[..sealed.len() - 40];
        let mut dec2 = RsrarDecryptReader::open(truncated, &pw, Some(&kf)).unwrap();
        let mut out2 = Vec::new();
        assert!(dec2.read_to_end(&mut out2).is_err());

        // Chunk reordering (swap chunk 0 and chunk 1) rejected.
        let meta_len = u32::from_le_bytes([
            sealed[HEADER_SIZE],
            sealed[HEADER_SIZE + 1],
            sealed[HEADER_SIZE + 2],
            sealed[HEADER_SIZE + 3],
        ]) as usize;
        let c0_start = HEADER_SIZE + 4 + meta_len;
        let c0_len = u32::from_le_bytes([
            sealed[c0_start],
            sealed[c0_start + 1],
            sealed[c0_start + 2],
            sealed[c0_start + 3],
        ]) as usize;
        let c1_start = c0_start + 5 + c0_len;
        let c1_len = u32::from_le_bytes([
            sealed[c1_start],
            sealed[c1_start + 1],
            sealed[c1_start + 2],
            sealed[c1_start + 3],
        ]) as usize;
        let c2_start = c1_start + 5 + c1_len;
        let mut reordered = Vec::with_capacity(sealed.len());
        reordered.extend_from_slice(&sealed[..c0_start]);
        reordered.extend_from_slice(&sealed[c1_start..c2_start]);
        reordered.extend_from_slice(&sealed[c0_start..c1_start]);
        reordered.extend_from_slice(&sealed[c2_start..]);
        let mut dec3 = RsrarDecryptReader::open(&reordered[..], &pw, Some(&kf)).unwrap();
        let mut out3 = Vec::new();
        assert!(dec3.read_to_end(&mut out3).is_err());
    }

    #[test]
    fn rejects_excessive_argon2_header_costs() {
        let mut hdr = ContainerHeader::new_random(
            CipherId::ChaCha20Poly1305,
            0,
            Argon2Params::fast_test(),
            4096,
        )
        .unwrap();
        hdr.argon2 = Argon2Params {
            m_cost_kib: u32::MAX,
            t_cost: 3,
            p_cost: 4,
        };
        assert!(ContainerHeader::decode(&hdr.encode()).is_err());
        hdr.argon2 = Argon2Params {
            m_cost_kib: 1024,
            t_cost: 99,
            p_cost: 4,
        };
        assert!(ContainerHeader::decode(&hdr.encode()).is_err());
        hdr.argon2 = Argon2Params {
            m_cost_kib: 1024,
            t_cost: 1,
            p_cost: 128,
        };
        assert!(ContainerHeader::decode(&hdr.encode()).is_err());
        assert!(
            ContainerHeader::new_random(
                CipherId::ChaCha20Poly1305,
                0,
                Argon2Params {
                    m_cost_kib: u32::MAX,
                    t_cost: 3,
                    p_cost: 4,
                },
                4096,
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_unauthenticated_trailing_garbage_and_truncated_meta() {
        let mut sealed = roundtrip_bytes(CipherId::ChaCha20Poly1305, b"hello", 4096, false);
        sealed.push(0xAA);
        let pw = SecretPassword::from_bytes(b"correct horse battery staple".to_vec());
        let mut dec = RsrarDecryptReader::open(&sealed[..], &pw, None).unwrap();
        let mut out = Vec::new();
        assert!(dec.read_to_end(&mut out).is_err());

        let trunc_meta = &sealed[..HEADER_SIZE + 2];
        assert!(matches!(
            RsrarDecryptReader::open(trunc_meta, &pw, None),
            Err(CoreError::CorruptData(_))
        ));
    }
}
