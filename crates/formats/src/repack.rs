//! Transactional archive repack engine used by Live Edit (`live_edit_commit`) and delete-in-place
//! workflows (`#![forbid(unsafe_code)]`).

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Arc;

use rsrar_core::{
    ArchiveFormatId, CancelToken, CoreError, EntryKind, LocalFileBackend, NullProgressSink,
    WriteEntryMeta,
};
use rsrar_crypto::{Argon2Params, KeyfileDigest, SecretPassword};
use uuid::Uuid;

use crate::{CreateArchiveParams, create_archive, open_archive};

fn normalize_repack_path(raw: &str) -> String {
    let mut s = raw.replace('\\', "/");
    while let Some(stripped) = s.strip_prefix("./").or_else(|| s.strip_prefix('/')) {
        s = stripped.to_owned();
    }
    s
}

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
    let norm_replacements: HashMap<String, &Vec<u8>> = replacements
        .iter()
        .map(|(k, v)| (normalize_repack_path(k), v))
        .collect();
    let norm_deletions: HashSet<String> =
        deletions.iter().map(|k| normalize_repack_path(k)).collect();

    let tmp_path = archive_path.with_extension(format!(
        "{}.rsrar-tmp-{}",
        archive_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("arc"),
        Uuid::new_v4().simple()
    ));

    // Keep source `backend`/`reader` and staging `writer` inside this block so all handles
    // are closed before `rename` (prevents sharing violations on Windows).
    let (format, write_result) = {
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

        let tmp_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)?;

        let res: Result<(), CoreError> = (|| {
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
                let norm = normalize_repack_path(&String::from_utf8_lossy(&entry.raw_path));
                if norm_deletions.contains(&norm) {
                    continue;
                }
                if norm_replacements.contains_key(&norm) && !matches!(entry.kind, EntryKind::File) {
                    // Skip existing dir/symlink if replacement supplies a file at the same path.
                    continue;
                }
                let mtime_sec = entry
                    .mtime_unix_ns
                    .and_then(|ns| i64::try_from(ns / 1_000_000_000).ok());
                match entry.kind {
                    EntryKind::Directory => {
                        writer.add_entry(
                            WriteEntryMeta {
                                archive_path: norm,
                                is_dir: true,
                                size_hint: Some(0),
                                mtime_unix_sec: mtime_sec,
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
                    EntryKind::Symlink { raw_target } => {
                        let target = String::from_utf8_lossy(&raw_target).into_owned();
                        writer.add_entry(
                            WriteEntryMeta {
                                archive_path: norm,
                                is_dir: false,
                                size_hint: Some(0),
                                mtime_unix_sec: mtime_sec,
                                unix_mode: entry.unix_mode,
                                symlink_target: Some(target),
                                force_store: false,
                            },
                            &mut &[][..],
                            &NullProgressSink,
                            cancel,
                        )?;
                        continue;
                    }
                    _ => {}
                }
                let payload = if let Some(new_bytes) = norm_replacements.get(&norm) {
                    replaced_keys.insert(norm.clone());
                    (*new_bytes).clone()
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
                        mtime_unix_sec: mtime_sec,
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
            for (norm, bytes) in &norm_replacements {
                if replaced_keys.contains(norm) || norm_deletions.contains(norm) {
                    continue;
                }
                writer.add_entry(
                    WriteEntryMeta {
                        archive_path: norm.clone(),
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
        (format, res)
    };

    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Ok(f) = OpenOptions::new().write(true).open(&tmp_path) {
        let _ = f.sync_all();
    }
    std::fs::rename(&tmp_path, archive_path)?;
    Ok(format)
}
