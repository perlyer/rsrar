//! Secret password and 2FA keyfile digest wrappers with automatic zeroization.

use std::io::Read;
use std::path::Path;

use rsrar_core::CoreError;
use zeroize::Zeroizing;

/// Password bytes zeroized automatically on drop.
#[derive(Clone)]
pub struct SecretPassword(Zeroizing<Vec<u8>>);

impl std::fmt::Debug for SecretPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretPassword([REDACTED])")
    }
}

impl SecretPassword {
    /// Wraps raw UTF-8 password bytes.
    #[must_use]
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// Wraps a password string and clears its source buffer.
    #[must_use]
    pub fn from_string(mut s: String) -> Self {
        let bytes = s.as_bytes().to_vec();
        zeroize::Zeroize::zeroize(&mut s);
        Self(Zeroizing::new(bytes))
    }

    /// Borrows the secret bytes for key derivation.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Returns `true` if empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 256-bit BLAKE3 digest of a second-factor keyfile.
#[derive(Clone)]
pub struct KeyfileDigest(Zeroizing<[u8; 32]>);

impl std::fmt::Debug for KeyfileDigest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyfileDigest([REDACTED])")
    }
}

impl KeyfileDigest {
    /// Streams a keyfile from disk and hashes it with BLAKE3 without loading huge files into RAM.
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] if reading the keyfile fails.
    pub fn from_path(path: &Path) -> Result<Self, CoreError> {
        let mut file = std::fs::File::open(path)?;
        let mut hasher = blake3::Hasher::new();
        let mut buf = Zeroizing::new(vec![0u8; 64 * 1024]);
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if let Some(chunk) = buf.get(..n) {
                hasher.update(chunk);
            }
        }
        Ok(Self(Zeroizing::new(*hasher.finalize().as_bytes())))
    }

    /// Constructs a digest directly from bytes (for tests and pipes).
    #[must_use]
    pub fn from_bytes(data: &[u8]) -> Self {
        Self(Zeroizing::new(*blake3::hash(data).as_bytes()))
    }

    /// Returns the 32-byte digest.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}
