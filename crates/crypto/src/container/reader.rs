//! Streaming `.rsrar` v1 AEAD decrypting reader (`RsrarDecryptReader`).

use std::io::{self, Read};

use rsrar_core::CoreError;
use zeroize::Zeroizing;

use super::{ContainerHeader, ContainerMetadata, HEADER_SIZE, aead_decrypt, stream_nonce};
use crate::kdf::{DerivedKeys, derive_master_and_subkeys};
use crate::secret::{KeyfileDigest, SecretPassword};

/// Streaming reader verifying and decrypting a `.rsrar` v1 AEAD container.
pub struct RsrarDecryptReader<R: Read> {
    inner: R,
    header: ContainerHeader,
    header_bytes: [u8; HEADER_SIZE],
    metadata: ContainerMetadata,
    keys: DerivedKeys,
    chunk_buf: Zeroizing<Vec<u8>>,
    chunk_pos: usize,
    chunk_index: u64,
    seen_last: bool,
}

impl<R: Read> std::fmt::Debug for RsrarDecryptReader<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RsrarDecryptReader")
            .field("cipher", &self.header.cipher)
            .field("metadata", &self.metadata)
            .field("chunk_index", &self.chunk_index)
            .finish_non_exhaustive()
    }
}

impl<R: Read> RsrarDecryptReader<R> {
    /// Opens a `.rsrar` v1 stream, derives keys, and authenticates the encrypted metadata block.
    ///
    /// # Errors
    /// Returns [`CoreError::AuthFailed`], [`CoreError::CorruptData`], or [`CoreError::Io`].
    pub fn open(
        mut inner: R,
        password: &SecretPassword,
        keyfile: Option<&KeyfileDigest>,
    ) -> Result<Self, CoreError> {
        let mut header_bytes = [0u8; HEADER_SIZE];
        inner.read_exact(&mut header_bytes).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                CoreError::CorruptData("truncated .rsrar header".to_owned())
            } else {
                CoreError::Io(e)
            }
        })?;
        let header = ContainerHeader::decode(&header_bytes)?;
        if header.requires_keyfile() && keyfile.is_none() {
            return Err(CoreError::AuthFailed(
                "container requires a 2FA keyfile".to_owned(),
            ));
        }

        let keys = derive_master_and_subkeys(password, keyfile, &header.salt, header.argon2)?;

        let mut meta_len_buf = [0u8; 4];
        inner.read_exact(&mut meta_len_buf).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                CoreError::CorruptData("truncated .rsrar metadata length".to_owned())
            } else {
                CoreError::Io(e)
            }
        })?;
        let meta_len = u32::from_le_bytes(meta_len_buf) as usize;
        if meta_len > 4 * 1024 * 1024 {
            return Err(CoreError::CorruptData(
                "metadata block exceeds 4 MiB".to_owned(),
            ));
        }
        let mut meta_ct = vec![0u8; meta_len];
        inner.read_exact(&mut meta_ct).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                CoreError::CorruptData("truncated .rsrar metadata payload".to_owned())
            } else {
                CoreError::Io(e)
            }
        })?;
        let meta_nonce = stream_nonce(&header.nonce_prefix, u64::MAX, true);
        let meta_plain = Zeroizing::new(aead_decrypt(
            header.cipher,
            keys.header_key.as_bytes(),
            &meta_nonce,
            &header_bytes,
            &meta_ct,
        )?);
        let metadata: ContainerMetadata = serde_json::from_slice(&meta_plain)
            .map_err(|e| CoreError::CorruptData(format!("invalid container metadata: {e}")))?;

        Ok(Self {
            inner,
            header,
            header_bytes,
            metadata,
            keys,
            chunk_buf: Zeroizing::new(Vec::new()),
            chunk_pos: 0,
            chunk_index: 0,
            seen_last: false,
        })
    }

    /// Returns the authenticated container metadata.
    #[must_use]
    pub const fn metadata(&self) -> &ContainerMetadata {
        &self.metadata
    }

    fn read_next_chunk(&mut self) -> Result<bool, CoreError> {
        if self.seen_last {
            return Ok(false);
        }
        let mut len_buf = [0u8; 4];
        match self.inner.read_exact(&mut len_buf) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(CoreError::CorruptData(
                    "container truncated before final AEAD chunk".to_owned(),
                ));
            }
            Err(e) => return Err(CoreError::Io(e)),
        }
        let ct_len = u32::from_le_bytes(len_buf) as usize;
        let max_ct = (self.header.chunk_size as usize).saturating_add(64);
        if ct_len > max_ct {
            return Err(CoreError::CorruptData(
                "chunk ciphertext exceeds declared limit".to_owned(),
            ));
        }
        let mut flag = [0u8; 1];
        self.inner.read_exact(&mut flag).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                CoreError::CorruptData("truncated chunk flag".to_owned())
            } else {
                CoreError::Io(e)
            }
        })?;
        let is_last = match flag[0] {
            0 => false,
            1 => true,
            other => {
                return Err(CoreError::CorruptData(format!(
                    "invalid chunk final flag: {other}"
                )));
            }
        };
        let mut ct = vec![0u8; ct_len];
        self.inner.read_exact(&mut ct).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                CoreError::CorruptData("truncated chunk payload".to_owned())
            } else {
                CoreError::Io(e)
            }
        })?;

        let nonce = stream_nonce(&self.header.nonce_prefix, self.chunk_index, is_last);
        let aad: &[u8] = if self.chunk_index == 0 {
            &self.header_bytes
        } else {
            &[]
        };
        let plain = aead_decrypt(
            self.header.cipher,
            self.keys.payload_key.as_bytes(),
            &nonce,
            aad,
            &ct,
        )?;

        if is_last {
            // Reject unauthenticated trailing bytes appended after the final chunk.
            let mut trailing = [0u8; 1];
            if self.inner.read(&mut trailing)? != 0 {
                return Err(CoreError::CorruptData(
                    "unexpected trailing bytes after final AEAD chunk".to_owned(),
                ));
            }
        }

        self.chunk_buf = Zeroizing::new(plain);
        self.chunk_pos = 0;
        self.chunk_index = self.chunk_index.saturating_add(1);
        self.seen_last = is_last;
        Ok(true)
    }
}

impl<R: Read> Read for RsrarDecryptReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.chunk_pos >= self.chunk_buf.len() {
            if !self
                .read_next_chunk()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
            {
                return Ok(0);
            }
        }
        let avail = self.chunk_buf.len() - self.chunk_pos;
        let to_copy = avail.min(out.len());
        if let (Some(src), Some(dst)) = (
            self.chunk_buf.get(self.chunk_pos..self.chunk_pos + to_copy),
            out.get_mut(..to_copy),
        ) {
            dst.copy_from_slice(src);
            self.chunk_pos += to_copy;
            Ok(to_copy)
        } else {
            Ok(0)
        }
    }
}
