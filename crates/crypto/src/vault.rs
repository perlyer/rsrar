//! Password & profile vault backed by OS Keychain (`keyring`) or portable `.rsrar` vault file.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rsrar_core::CoreError;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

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

mod zeroizing_string {
    use serde::{Deserialize, Deserializer, Serializer};
    use zeroize::Zeroizing;

    pub fn serialize<S: Serializer>(val: &Zeroizing<String>, ser: S) -> Result<S::Ok, S::Error> {
        ser.serialize_str(val.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<Zeroizing<String>, D::Error> {
        String::deserialize(de).map(Zeroizing::new)
    }
}

/// Entry stored inside an encrypted portable `vault.rsrar` file.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultRecord {
    pub profile: PasswordProfile,
    #[serde(with = "zeroizing_string")]
    pub secret_utf8: Zeroizing<String>,
}

impl std::fmt::Debug for VaultRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultRecord")
            .field("profile", &self.profile)
            .field("secret_utf8", &"<REDACTED>")
            .finish()
    }
}

struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Portable encrypted password vault serialized inside a `.rsrar` AEAD container.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableVault {
    pub records: Vec<VaultRecord>,
}

impl PortableVault {
    /// Saves the vault encrypted with `master_password` (and optional 2FA `keyfile`) atomically.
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
        let json = Zeroizing::new(
            serde_json::to_vec(self)
                .map_err(|e| CoreError::Internal(format!("vault serialize error: {e}")))?,
        );
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let base_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("vault");

        let (file, mut guard) = {
            let mut opened = None;
            for _ in 0..8 {
                let mut rand_bytes = [0u8; 16];
                getrandom::fill(&mut rand_bytes)
                    .map_err(|e| CoreError::Internal(format!("CSPRNG error: {e}")))?;
                let mut hex = String::with_capacity(32);
                for b in rand_bytes {
                    use std::fmt::Write as _;
                    let _ = write!(&mut hex, "{b:02x}");
                }
                let tmp_path = parent.join(format!(".{base_name}.rsrar-vault-tmp-{hex}"));
                let mut opts = std::fs::OpenOptions::new();
                opts.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                match opts.open(&tmp_path) {
                    Ok(f) => {
                        opened = Some((
                            f,
                            TempFileGuard {
                                path: tmp_path,
                                active: true,
                            },
                        ));
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
            }
            opened.ok_or_else(|| {
                CoreError::Io(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "failed to allocate unique vault temp file",
                ))
            })?
        };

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
        let mut inner = writer.finish()?;
        inner.flush()?;
        let _ = inner.sync_all();
        drop(inner);

        std::fs::rename(&guard.path, path)?;
        guard.active = false;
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
        let mut buf = Zeroizing::new(Vec::new());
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
            secret_utf8: Zeroizing::new("super-secret-archive-pw".to_owned()),
        });
        assert!(!format!("{vault:?}").contains("super-secret-archive-pw"));
        vault
            .save_to_path(&path, &master, None, Argon2Params::fast_test())
            .unwrap();

        let loaded = PortableVault::load_from_path(&path, &master, None).unwrap();
        assert_eq!(loaded, vault);

        let wrong = SecretPassword::from_bytes(b"nope".to_vec());
        assert!(PortableVault::load_from_path(&path, &wrong, None).is_err());
    }
}
