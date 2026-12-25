//! Cryptography engine for `rsrar`: `.rsrar` v1 STREAM AEAD vault container,
//! Argon2id + 2FA Keyfile KDF, WinZip AE-2 / 7z AES helpers, memory locking, and Keychain vault.

#![deny(unsafe_code)]

pub mod compat;
pub mod container;
pub mod kdf;
pub mod memlock;
pub mod secret;
pub mod vault;

pub use compat::{generate_password, pbkdf2_winzip_ae2_keys, sevenz_sha256_key};
pub use container::{
    CipherId, ContainerHeader, ContainerMetadata, DEFAULT_CHUNK_SIZE, FLAG_HAS_KEYFILE_2FA,
    FLAG_INNER_ZSTD_TAR, HEADER_SIZE, RSRAR_MAGIC, RsrarDecryptReader, RsrarEncryptWriter,
    is_rsrar_magic,
};
pub use kdf::{Argon2Params, DerivedKeys, derive_master_and_subkeys};
pub use memlock::LockedKey;
pub use secret::{KeyfileDigest, SecretPassword};
pub use vault::{KeychainStore, PasswordProfile, PortableVault};
