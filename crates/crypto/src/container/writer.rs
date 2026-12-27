//! Streaming `.rsrar` v1 AEAD encrypting writer (`RsrarEncryptWriter`).

use std::io::{self, Write};

use rsrar_core::CoreError;
use zeroize::Zeroizing;

use super::{
    CipherId, ContainerHeader, ContainerMetadata, FLAG_HAS_KEYFILE_2FA, HEADER_SIZE, aead_encrypt,
    stream_nonce,
};
use crate::kdf::{Argon2Params, DerivedKeys, derive_master_and_subkeys};
use crate::secret::{KeyfileDigest, SecretPassword};

pub struct RsrarEncryptWriter<W: Write> {
    inner: W,
    header: ContainerHeader,
    header_bytes: [u8; HEADER_SIZE],
    keys: DerivedKeys,
    buf: Zeroizing<Vec<u8>>,
    chunk_index: u64,
}

impl<W: Write> std::fmt::Debug for RsrarEncryptWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RsrarEncryptWriter")
            .field("cipher", &self.header.cipher)
            .field("chunk_index", &self.chunk_index)
            .finish_non_exhaustive()
    }
}

impl<W: Write> RsrarEncryptWriter<W> {
    /// Writes the 64-byte header and encrypted metadata block, returning a streaming writer.
    ///
    /// # Errors
    /// Returns [`CoreError`] on KDF, encryption, or I/O failure.
    pub fn create(
        mut inner: W,
        cipher: CipherId,
        flags: u8,
        argon2: Argon2Params,
        chunk_size: u32,
        password: &SecretPassword,
        keyfile: Option<&KeyfileDigest>,
        metadata: &ContainerMetadata,
    ) -> Result<Self, CoreError> {
        let mut effective_flags = flags;
        if keyfile.is_some() {
            effective_flags |= FLAG_HAS_KEYFILE_2FA;
        } else {
            effective_flags &= !FLAG_HAS_KEYFILE_2FA;
        }
        let header = ContainerHeader::new_random(cipher, effective_flags, argon2, chunk_size)?;
        let header_bytes = header.encode();
        let keys = derive_master_and_subkeys(password, keyfile, &header.salt, header.argon2)?;

        let meta_plain = Zeroizing::new(
            serde_json::to_vec(metadata)
                .map_err(|e| CoreError::Internal(format!("metadata serialize error: {e}")))?,
        );
        let meta_nonce = stream_nonce(&header.nonce_prefix, u64::MAX, true);
        let meta_ct = aead_encrypt(
            header.cipher,
            keys.header_key.as_bytes(),
            &meta_nonce,
            &header_bytes,
            &meta_plain,
        )?;
        let meta_len = u32::try_from(meta_ct.len())
            .map_err(|_| CoreError::Internal("metadata block too large".to_owned()))?;

        inner.write_all(&header_bytes)?;
        inner.write_all(&meta_len.to_le_bytes())?;
        inner.write_all(&meta_ct)?;

        Ok(Self {
            inner,
            header_bytes,
            keys,
            buf: Zeroizing::new(Vec::with_capacity(header.chunk_size as usize)),
            chunk_index: 0,
            header,
        })
    }

    fn flush_chunk(&mut self, is_last: bool) -> Result<(), CoreError> {
        let nonce = stream_nonce(&self.header.nonce_prefix, self.chunk_index, is_last);
        let aad: &[u8] = if self.chunk_index == 0 {
            &self.header_bytes
        } else {
            &[]
        };
        let ct = aead_encrypt(
            self.header.cipher,
            self.keys.payload_key.as_bytes(),
            &nonce,
            aad,
            &self.buf,
        )?;
        let ct_len = u32::try_from(ct.len())
            .map_err(|_| CoreError::Internal("chunk ciphertext too large".to_owned()))?;
        let flag = u8::from(is_last);
        self.inner.write_all(&ct_len.to_le_bytes())?;
        self.inner.write_all(&[flag])?;
        self.inner.write_all(&ct)?;
        self.buf.clear();
        self.chunk_index = self
            .chunk_index
            .checked_add(1)
            .ok_or_else(|| CoreError::Internal("chunk index overflow".to_owned()))?;
        Ok(())
    }

    /// Emits the authenticated final chunk (`is_last = 0x01`) and returns the underlying writer.
    ///
    /// # Errors
    /// Returns [`CoreError`] on encryption or I/O failure.
    pub fn finish(mut self) -> Result<W, CoreError> {
        self.flush_chunk(true)?;
        self.inner.flush()?;
        Ok(self.inner)
    }
}

impl<W: Write> Write for RsrarEncryptWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let max_chunk = self.header.chunk_size as usize;
        let mut remaining = data;
        while !remaining.is_empty() {
            let space = max_chunk.saturating_sub(self.buf.len());
            let take = space.min(remaining.len());
            let Some((head, tail)) = remaining.split_at_checked(take) else {
                break;
            };
            self.buf.extend_from_slice(head);
            remaining = tail;
            if self.buf.len() == max_chunk {
                self.flush_chunk(false)
                    .map_err(|e| io::Error::other(e.to_string()))?;
            }
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
