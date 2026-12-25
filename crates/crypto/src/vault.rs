//! Password & profile vault backed by OS Keychain (`keyring`) or portable `.rsrar` vault file.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rsrar_core::CoreError;
use serde::{Deserialize, Serialize};

use crate::container::{CipherId, ContainerMetadata, RsrarDecryptReader, RsrarEncryptWriter};
use crate::kdf::Argon2Params;
use crate::secret::{KeyfileDigest, SecretPassword};

const KEYRING_SERVICE: &str = "dev.rsrar.desktop";

/// Named saved password profile (secret stored separately in Keychain or portable vault).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasswordProfile {
    pub id: String,
    pub label: String,
    pub hint: Option<String>,
    pub has_keyfile: bool,
    pub keyfile_path: Option<PathBuf>,
}

/// Thin OS Keychain wrapper (`Windows Credential Locker`, `macOS Keychain`, `Secret Service`).
#[derive(Debug, Default)]
pub struct KeychainStore;

impl KeychainStore {
    /// Stores a password under `profile_id` in the OS keychain.
    ///
    /// # Errors
    /// Returns [`CoreError::AuthFailed`] if keychain access fails.
    pub fn store(profile_id: &str, password: &SecretPassword) -> Result<(), CoreError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, profile_id)
            .map_err(|e| CoreError::AuthFailed(format!("keychain entry error: {e}")))?;
        let text = std::str::from_utf8(password.as_bytes())
            .map_err(|_| CoreError::InvalidArgument("password must be valid UTF-8".to_owned()))?;
        entry
            .set_password(text)
            .map_err(|e| CoreError::AuthFailed(format!("keychain write error: {e}")))?;
        Ok(())
    }

    /// Reads a password from the OS keychain.
    ///
    /// # Errors
    /// Returns [`CoreError::AuthFailed`] or [`CoreError::NotFound`].
    pub fn load(profile_id: &str) -> Result<SecretPassword, CoreError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, profile_id)
            .map_err(|e| CoreError::AuthFailed(format!("keychain entry error: {e}")))?;
        let pw = entry
            .get_password()
            .map_err(|e| CoreError::NotFound(format!("keychain item {profile_id}: {e}")))?;
        Ok(SecretPassword::from_string(pw))
    }

    /// Deletes a password from the OS keychain.
    ///
    /// # Errors
    /// Returns [`CoreError::AuthFailed`] on keychain errors.
    pub fn delete(profile_id: &str) -> Result<(), CoreError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, profile_id)
            .map_err(|e| CoreError::AuthFailed(format!("keychain entry error: {e}")))?;
        entry
            .delete_credential()
            .map_err(|e| CoreError::AuthFailed(format!("keychain delete error: {e}")))?;
        Ok(())
    }
}

/// Entry stored inside an encrypted portable `vault.rsrar` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultRecord {
    pub profile: PasswordProfile,
    pub secret_utf8: String,
}

/// Portable encrypted password vault serialized inside a `.rsrar` AEAD container.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableVault {
    pub records: Vec<VaultRecord>,
}

impl PortableVault {
    /// Saves the vault encrypted with `master_password` (and optional 2FA `keyfile`).
    ///
    /// # Errors
    /// Returns [`CoreError`] on serialization, crypto, or I/O errors.
    pub fn save_to_path(
        &self,
        path: &Path,
        master_password: &SecretPassword,
        keyfile: Option<&KeyfileDigest>,
        argon2: Argon2Params,
    ) -> Result<(), CoreError> {
        let json = serde_json::to_vec(self)
            .map_err(|e| CoreError::Internal(format!("vault serialize error: {e}")))?;
        let file = std::fs::File::create(path)?;
        let meta = ContainerMetadata {
            inner_format: "rsrar-vault-v1".to_owned(),
            original_name: Some("vault.json".to_owned()),
            created_unix_sec: None,
            uncompressed_hint: Some(json.len() as u64),
        };
        let mut writer = RsrarEncryptWriter::create(
            file,
            CipherId::ChaCha20Poly1305,
            0,
            argon2,
            64 * 1024,
            master_password,
            keyfile,
            &meta,
        )?;
        writer.write_all(&json)?;
        writer.finish()?;
        Ok(())
    }

    /// Loads and authenticates a portable encrypted vault.
    ///
    /// # Errors
    /// Returns [`CoreError::AuthFailed`], [`CoreError::CorruptData`], or [`CoreError::Io`].
    pub fn load_from_path(
        path: &Path,
        master_password: &SecretPassword,
        keyfile: Option<&KeyfileDigest>,
    ) -> Result<Self, CoreError> {
        let file = std::fs::File::open(path)?;
        let mut reader = RsrarDecryptReader::open(file, master_password, keyfile)?;
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf)?;
        serde_json::from_slice(&buf)
            .map_err(|e| CoreError::CorruptData(format!("invalid vault payload: {e}")))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn portable_vault_roundtrip() {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("vault.rsrar");
        let master = SecretPassword::from_bytes(b"master-pass-123".to_vec());
        let mut vault = PortableVault::default();
        vault.records.push(VaultRecord {
            profile: PasswordProfile {
                id: "work".to_owned(),
                label: "Work Backups".to_owned(),
                hint: Some("quarterly".to_owned()),
                has_keyfile: false,
                keyfile_path: None,
            },
            secret_utf8: "super-secret-archive-pw".to_owned(),
        });
        vault
            .save_to_path(&path, &master, None, Argon2Params::fast_test())
            .unwrap();

        let loaded = PortableVault::load_from_path(&path, &master, None).unwrap();
        assert_eq!(loaded, vault);

        let wrong = SecretPassword::from_bytes(b"nope".to_vec());
        assert!(PortableVault::load_from_path(&path, &wrong, None).is_err());
    }
}
