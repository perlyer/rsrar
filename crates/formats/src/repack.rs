//! Transactional archive repack engine used by Live Edit (`live_edit_commit`) and delete-in-place
//! workflows (`#![forbid(unsafe_code)]`).

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use bytes::Bytes;
use rsrar_core::{
    ArchiveFormatId, ArchiveReader, CancelToken, CoreError, EntryKind, LocalFileBackend,
    NullProgressSink, WriteEntryMeta,
};
use rsrar_crypto::{Argon2Params, KeyfileDigest, SecretPassword};
use uuid::Uuid;

use crate::stream_drivers::adapters::{ChannelChunkWriter, ResultChannelReader};
use crate::{CreateArchiveParams, create_archive, open_archive};

struct StagingFileGuard {
    path: PathBuf,
    committed: bool,
}

impl Drop for StagingFileGuard {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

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
    let mut staging_guard = StagingFileGuard {
        path: tmp_path,
        committed: false,
    };

    // Keep source `backend`/`reader` and staging `writer` inside this block so all handles
    // are closed before `rename` (prevents sharing violations on Windows).
    let format = {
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
            .create_new(true)
            .open(&staging_guard.path)?;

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
                // Skip existing dir/symlink/hardlink if replacement supplies a file at the same path.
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
                EntryKind::Hardlink { .. } => {
                    return Err(CoreError::Unsupported(
                        "repacking archives with hardlink entries is not supported".to_owned(),
                    ));
                }
                EntryKind::File => {}
            }

            if let Some(new_bytes) = norm_replacements.get(&norm) {
                replaced_keys.insert(norm.clone());
                writer.add_entry(
                    WriteEntryMeta {
                        archive_path: norm,
                        is_dir: false,
                        size_hint: Some(new_bytes.len() as u64),
                        mtime_unix_sec: mtime_sec,
                        unix_mode: entry.unix_mode,
                        symlink_target: None,
                        force_store: false,
                    },
                    &mut &new_bytes[..],
                    &NullProgressSink,
                    cancel,
                )?;
            } else {
                let reader_ref: &dyn ArchiveReader = &*reader;
                let entry_index = entry.index;
                let meta = WriteEntryMeta {
                    archive_path: norm,
                    is_dir: false,
                    size_hint: Some(entry.uncompressed_size),
                    mtime_unix_sec: mtime_sec,
                    unix_mode: entry.unix_mode,
                    symlink_target: None,
                    force_store: false,
                };
                std::thread::scope(|scope| -> Result<(), CoreError> {
                    let (tx, rx) = mpsc::sync_channel::<Result<Bytes, CoreError>>(8);
                    let producer = scope.spawn(move || -> Result<(), CoreError> {
                        let mut chunk_w = ChannelChunkWriter::new(tx);
                        match reader_ref.read_entry_stream(entry_index, &mut chunk_w, None, cancel)
                        {
                            Ok(_) => {
                                let _ = chunk_w.flush();
                                Ok(())
                            }
                            Err(CoreError::Io(ref io_err))
                                if io_err.kind() == std::io::ErrorKind::BrokenPipe =>
                            {
                                Ok(())
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                chunk_w.send_error(CoreError::CorruptData(msg));
                                Err(e)
                            }
                        }
                    });
                    let mut channel_reader = ResultChannelReader::new(rx);
                    let write_res =
                        writer.add_entry(meta, &mut channel_reader, &NullProgressSink, cancel);
                    drop(channel_reader);
                    let prod_res = producer.join().map_err(|_| {
                        CoreError::Internal("repack streaming thread panicked".to_owned())
                    })?;
                    write_res?;
                    prod_res
                })?;
            }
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
        format
    };

    if let Ok(f) = OpenOptions::new().write(true).open(&staging_guard.path) {
        let _ = f.sync_all();
    }
    std::fs::rename(&staging_guard.path, archive_path)?;
    staging_guard.committed = true;
    Ok(format)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn repack_rejects_tar_with_hardlink_and_cleans_staging_file() {
        let td = tempfile::tempdir().unwrap();
        let tar_path = td.path().join("with_hardlink.tar");
        {
            let f = std::fs::File::create(&tar_path).unwrap();
            let mut builder = tar::Builder::new(f);
            let mut h1 = tar::Header::new_gnu();
            h1.set_size(5);
            h1.set_mode(0o644);
            h1.set_cksum();
            builder
                .append_data(&mut h1, "orig.txt", &b"hello"[..])
                .unwrap();

            let mut h2 = tar::Header::new_gnu();
            h2.set_entry_type(tar::EntryType::Link);
            h2.set_size(0);
            h2.set_mode(0o644);
            h2.set_cksum();
            builder
                .append_link(&mut h2, "alias.txt", "orig.txt")
                .unwrap();
            builder.finish().unwrap();
        }
        let before = std::fs::read(&tar_path).unwrap();

        let mut repl = HashMap::new();
        repl.insert("orig.txt".to_owned(), b"world".to_vec());
        let err = repack_archive_with_updates(
            &tar_path,
            &repl,
            &HashSet::new(),
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::Unsupported(_)));
        assert_eq!(std::fs::read(&tar_path).unwrap(), before);
        // No staging temp file left behind.
        let leftover: Vec<_> = std::fs::read_dir(td.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains("rsrar-tmp"))
            .collect();
        assert!(leftover.is_empty());
    }
}
