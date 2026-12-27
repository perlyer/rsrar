//! Key derivation: optional 2FA Keyfile mixing via BLAKE3 keyed-KDF + Argon2id.

use argon2::{Algorithm, Argon2, Params, Version};
use rsrar_core::CoreError;
use zeroize::Zeroizing;

use crate::memlock::LockedKey;
use crate::secret::{KeyfileDigest, SecretPassword};

/// Argon2id parameters stored in the `.rsrar` container header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2Params {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u16,
}

impl Default for Argon2Params {
    fn default() -> Self {
        // Production defaults per ADR 0005: 256 MiB RAM, 3 iterations, 4 lanes.
        Self {
            m_cost_kib: 262_144,
            t_cost: 3,
            p_cost: 4,
        }
    }
}

impl Argon2Params {
    /// Lightweight preset reserved for fast automated tests.
    #[must_use]
    pub const fn fast_test() -> Self {
        Self {
            m_cost_kib: 1024,
            t_cost: 1,
            p_cost: 1,
        }
    }
}

/// Independent subkeys derived from the Argon2id master key.
#[derive(Debug)]
pub struct DerivedKeys {
    pub header_key: LockedKey,
    pub payload_key: LockedKey,
}

/// Derives independent metadata and payload keys from `password`, optional `keyfile`, and `salt`.
///
/// # Errors
/// Returns [`CoreError::AuthFailed`] if Argon2id parameters are invalid.
pub fn derive_master_and_subkeys(
    password: &SecretPassword,
    keyfile: Option<&KeyfileDigest>,
    salt: &[u8; 32],
    params: Argon2Params,
) -> Result<DerivedKeys, CoreError> {
    // Combine password and optional 2FA keyfile using keyed BLAKE3.
    let combined_ikm: Zeroizing<Vec<u8>> = if let Some(kf) = keyfile {
        let mut hasher = blake3::Hasher::new_keyed(kf.as_bytes());
        hasher.update(password.as_bytes());
        let mixed = hasher.finalize();
        Zeroizing::new(mixed.as_bytes().to_vec())
    } else {
        Zeroizing::new(password.as_bytes().to_vec())
    };

    let argon_params = Params::new(
        params.m_cost_kib,
        params.t_cost,
        u32::from(params.p_cost),
        Some(32),
    )
    .map_err(|e| CoreError::AuthFailed(format!("invalid Argon2id params: {e}")))?;

    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut master = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(&combined_ikm, salt, &mut *master)
        .map_err(|e| CoreError::AuthFailed(format!("Argon2id failed: {e}")))?;

    let header_raw = Zeroizing::new(blake3::derive_key(
        "rsrar-v1-header-aead-key",
        master.as_ref(),
    ));
    let payload_raw = Zeroizing::new(blake3::derive_key(
        "rsrar-v1-payload-stream-key",
        master.as_ref(),
    ));

    Ok(DerivedKeys {
        header_key: LockedKey::new(*header_raw),
        payload_key: LockedKey::new(*payload_raw),
    })
}
