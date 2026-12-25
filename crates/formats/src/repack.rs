//! Transactional archive repack engine used by Live Edit (`live_edit_commit`) and delete-in-place
//! workflows (`#![forbid(unsafe_code)]`).

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::path::Path;
use std::sync::Arc;

use rsrar_core::{
    ArchiveFormatId, CancelToken, CoreError, EntryKind, LocalFileBackend, NullProgressSink,
    WriteEntryMeta,
};
use rsrar_crypto::{Argon2Params, KeyfileDigest, SecretPassword};
use uuid::Uuid;

use crate::{CreateArchiveParams, create_archive, open_archive};

/// Rewrites `archive_path` atomically via a `.rsrar-tmp-{uuid}` staging file, replacing entries
/// in `replacements` and omitting normalized paths in `deletions`.
#[allow(clippy::implicit_hasher)]
pub fn repack_archive_with_updates(
    archive_path: &Path,
    replacements: &HashMap<String, Vec<u8>>,
    deletions: &HashSet<String>,
    password: Option<&SecretPassword>,
    keyfile: Option<&KeyfileDigest>,
    cancel: &CancelToken,
) -> Result<ArchiveFormatId, CoreError> {
    let backend = Arc::new(LocalFileBackend::open(archive_path)?);
    let reader = open_archive(
        backend,
        Some(archive_path),
        password.cloned(),
        keyfile.cloned(),
    )?;
    let info = reader.format_info();
    let format = info.format;

    let mut existing = Vec::new();
    reader.scan_entries(
        &mut |entry| {
            existing.push(entry);
            Ok(())
        },
        cancel,
    )?;

    let tmp_path = archive_path.with_extension(format!(
        "{}.rsrar-tmp-{}",
        archive_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("arc"),
        Uuid::new_v4().simple()
    ));
    let tmp_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp_path)?;

    let write_result: Result<(), CoreError> = (|| {
        let mut writer = create_archive(
            tmp_file,
            &CreateArchiveParams {
                format,
                method: None,
                level: None,
                password,
                keyfile,
                encrypt_headers: info.is_encrypted_headers,
                argon2: Argon2Params::default(),
            },
        )?;

        let mut replaced_keys: HashSet<String> = HashSet::new();
        for entry in existing {
            cancel.check_or_wait()?;
            let norm = String::from_utf8_lossy(&entry.raw_path)
                .replace('\\', "/")
                .trim_start_matches('/')
                .to_owned();
            if deletions.contains(&norm) {
                continue;
            }
            let is_dir = matches!(entry.kind, EntryKind::Directory);
            if is_dir {
                writer.add_entry(
                    WriteEntryMeta {
                        archive_path: norm,
                        is_dir: true,
                        size_hint: Some(0),
                        mtime_unix_sec: entry
                            .mtime_unix_ns
                            .and_then(|ns| i64::try_from(ns / 1_000_000_000).ok()),
                        unix_mode: entry.unix_mode,
                        symlink_target: None,
                        force_store: false,
                    },
                    &mut &[][..],
                    &NullProgressSink,
                    cancel,
                )?;
                continue;
            }
            let payload = if let Some(new_bytes) = replacements.get(&norm) {
                replaced_keys.insert(norm.clone());
                new_bytes.clone()
            } else {
                let mut buf = Vec::new();
                let _ = reader.read_entry_stream(entry.index, &mut buf, None, cancel)?;
                buf
            };
            writer.add_entry(
                WriteEntryMeta {
                    archive_path: norm,
                    is_dir: false,
                    size_hint: Some(payload.len() as u64),
                    mtime_unix_sec: entry
                        .mtime_unix_ns
                        .and_then(|ns| i64::try_from(ns / 1_000_000_000).ok()),
                    unix_mode: entry.unix_mode,
                    symlink_target: None,
                    force_store: false,
                },
                &mut &payload[..],
                &NullProgressSink,
                cancel,
            )?;
        }

        // Append any brand-new replacement entries that were not previously present.
        for (path, bytes) in replacements {
            let norm = path.replace('\\', "/").trim_start_matches('/').to_owned();
            if replaced_keys.contains(&norm) || deletions.contains(&norm) {
                continue;
            }
            writer.add_entry(
                WriteEntryMeta {
                    archive_path: norm,
                    is_dir: false,
                    size_hint: Some(bytes.len() as u64),
                    mtime_unix_sec: None,
                    unix_mode: Some(0o644),
                    symlink_target: None,
                    force_store: false,
                },
                &mut &bytes[..],
                &NullProgressSink,
                cancel,
            )?;
        }

        writer.finish(cancel)?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Ok(f) = File::open(&tmp_path) {
        let _ = f.sync_all();
    }
    std::fs::rename(&tmp_path, archive_path)?;
    Ok(format)
}
