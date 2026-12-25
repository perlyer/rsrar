//! Compatibility KDF helpers (WinZip AE-2, 7z SHA-256) and CSPRNG password generator.

use hmac::Hmac;
use rsrar_core::CoreError;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// Derived key tuple for WinZip AE-2 (`AES-256` uses 32+32+2 = 66 bytes).
#[derive(Debug)]
pub struct WinZipAe2Keys {
    pub enc_key: Zeroizing<[u8; 32]>,
    pub mac_key: Zeroizing<[u8; 32]>,
    pub verifier: [u8; 2],
}

/// Derives WinZip AE-2 keys using PBKDF2-HMAC-SHA1 (1000 iterations per specification).
#[must_use]
pub fn pbkdf2_winzip_ae2_keys(password: &[u8], salt: &[u8; 16]) -> WinZipAe2Keys {
    let mut dk = Zeroizing::new([0u8; 66]);
    pbkdf2::pbkdf2_hmac::<Sha1>(password, salt, 1000, &mut *dk);
    let mut enc_key = [0u8; 32];
    let mut mac_key = [0u8; 32];
    if let Some(s) = dk.get(0..32) {
        enc_key.copy_from_slice(s);
    }
    if let Some(s) = dk.get(32..64) {
        mac_key.copy_from_slice(s);
    }
    let verifier = [
        dk.get(64).copied().unwrap_or(0),
        dk.get(65).copied().unwrap_or(0),
    ];
    let _ = std::marker::PhantomData::<Hmac<Sha1>>;
    WinZipAe2Keys {
        enc_key: Zeroizing::new(enc_key),
        mac_key: Zeroizing::new(mac_key),
        verifier,
    }
}

/// Derives a 32-byte 7z AES-256-CBC key using `2^num_cycles_power` rounds of SHA-256.
#[must_use]
pub fn sevenz_sha256_key(
    password_utf16le: &[u8],
    salt: &[u8],
    num_cycles_power: u8,
) -> Zeroizing<[u8; 32]> {
    if num_cycles_power == 0x3F {
        let mut out = [0u8; 32];
        let slen = salt.len().min(32);
        if let (Some(dst), Some(src)) = (out.get_mut(..slen), salt.get(..slen)) {
            dst.copy_from_slice(src);
        }
        let plen = password_utf16le.len().min(32 - slen);
        if let (Some(dst), Some(src)) =
            (out.get_mut(slen..slen + plen), password_utf16le.get(..plen))
        {
            dst.copy_from_slice(src);
        }
        return Zeroizing::new(out);
    }
    let rounds = 1u64 << num_cycles_power.min(24);
    let mut hasher = Sha256::new();
    for counter in 0..rounds {
        hasher.update(salt);
        hasher.update(password_utf16le);
        hasher.update(counter.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    Zeroizing::new(key)
}

const PASSWORD_ALPHABET: &[u8] =
    b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*()-_=+";

/// Generates a CSPRNG password of the requested length without modulo bias.
///
/// # Errors
/// Returns [`CoreError::Internal`] if the OS CSPRNG fails.
pub fn generate_password(length: usize) -> Result<Zeroizing<String>, CoreError> {
    let target = length.clamp(12, 128);
    let mut out = Zeroizing::new(String::with_capacity(target));
    let alpha_len = u8::try_from(PASSWORD_ALPHABET.len())
        .map_err(|_| CoreError::Internal("password alphabet exceeds u8".to_owned()))?;
    let limit = (u8::MAX / alpha_len) * alpha_len;
    let mut buf = [0u8; 32];
    while out.len() < target {
        getrandom::fill(&mut buf).map_err(|e| CoreError::Internal(format!("CSPRNG error: {e}")))?;
        for &b in &buf {
            if b < limit && out.len() < target {
                let idx = (b % alpha_len) as usize;
                if let Some(&ch) = PASSWORD_ALPHABET.get(idx) {
                    out.push(ch as char);
                }
            }
        }
    }
    Ok(out)
}
