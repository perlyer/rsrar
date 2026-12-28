//! Hybrid RAR backend: Tier 1 pure-Rust Read-Only `rar-rs` (strictly no write APIs exposed),
//! Tier 2 optional user-installed external `unrar` / `rar` discovery.

use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rar_rs::{ArchiveReader as RarReadOnly, RedirectType};
use rsrar_core::CoreError;

use crate::client::find_in_path;
use crate::protocol::{WorkerEntryMeta, WorkerResponse};

/// Discovered external RARLAB tools installed by the user on the host OS.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExternalRarEngines {
    pub unrar_bin: Option<PathBuf>,
    pub rar_bin: Option<PathBuf>,
}

impl ExternalRarEngines {
    /// Probes `PATH` for `unrar` and `rar` binaries.
    #[must_use]
    pub fn discover() -> Self {
        Self {
            unrar_bin: find_in_path("unrar"),
            rar_bin: find_in_path("rar"),
        }
    }
}

struct ChunkEmitter<'a, W: Write> {
    index: u32,
    writer: &'a mut W,
    bytes_sent: u64,
    buf: Vec<u8>,
}

impl<W: Write> Write for ChunkEmitter<'_, W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut rest = data;
        while !rest.is_empty() {
            let take = (64 * 1024usize)
                .saturating_sub(self.buf.len())
                .min(rest.len());
            let Some((head, tail)) = rest.split_at_checked(take) else {
                break;
            };
            self.buf.extend_from_slice(head);
            rest = tail;
            if self.buf.len() >= 64 * 1024 {
                self.flush_chunk()?;
            }
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            self.flush_chunk()?;
        }
        Ok(())
    }
}

impl<W: Write> ChunkEmitter<'_, W> {
    fn flush_chunk(&mut self) -> io::Result<()> {
        let chunk = std::mem::take(&mut self.buf);
        self.bytes_sent = self.bytes_sent.saturating_add(chunk.len() as u64);
        let msg = WorkerResponse::FileChunk {
            index: self.index,
            data: chunk,
        };
        crate::protocol::write_frame(self.writer, &msg).map_err(|e| io::Error::other(e.to_string()))
    }
}

fn system_time_to_unix_sec(st: std::time::SystemTime) -> Option<i64> {
    match st.duration_since(std::time::UNIX_EPOCH) {
        Ok(dur) => i64::try_from(dur.as_secs()).ok(),
        Err(err) => i64::try_from(err.duration().as_secs())
            .ok()
            .and_then(i64::checked_neg),
    }
}

fn classify_redirect(kind: RedirectType, target: &str) -> (bool, bool, bool, Option<String>) {
    match kind {
        RedirectType::UnixSymlink
        | RedirectType::WindowsSymlink
        | RedirectType::WindowsJunction => (true, false, false, Some(target.to_owned())),
        RedirectType::Hardlink => (false, true, false, Some(target.to_owned())),
        RedirectType::FileCopy => (false, false, true, Some(target.to_owned())),
    }
}

/// Strictly Read-Only inspection of a RAR archive using `rar-rs`.
///
/// # Errors
/// Returns [`CoreError`] on auth, format, or I/O errors.
pub fn inspect_rar_readonly(
    archive_path: &Path,
    password: Option<&str>,
) -> Result<Vec<WorkerEntryMeta>, CoreError> {
    let reader = open_readonly(archive_path, password)?;
    let mut out = Vec::new();
    for (idx, entry) in reader.entries().enumerate() {
        let name = entry.name().to_owned();
        let raw_path = name.as_bytes().to_vec();
        let host_os = entry.host_os();
        let raw_attrs = entry.attributes();
        let unix_mode = if host_os == 1 {
            u32::try_from(raw_attrs & 0xFFFF).ok()
        } else {
            None
        };
        let win_attrs = if host_os == 0 {
            u32::try_from(raw_attrs & 0xFFFF_FFFF).ok()
        } else {
            None
        };
        let (is_symlink, is_hardlink, is_file_copy, link_target) = match entry.redirect() {
            Some(redir) => classify_redirect(redir.kind, &redir.target),
            None => (false, false, false, None),
        };
        out.push(WorkerEntryMeta {
            index: u32::try_from(idx).unwrap_or(u32::MAX),
            path: name,
            raw_path,
            is_dir: entry.is_dir(),
            is_symlink,
            is_hardlink,
            is_file_copy,
            link_target,
            is_encrypted: entry.is_encrypted(),
            uncompressed_size: entry.unpacked_size(),
            compressed_size: entry.packed_size(),
            crc32: entry.crc32(),
            mtime_unix_sec: entry.modified_time().and_then(system_time_to_unix_sec),
            ctime_unix_sec: entry.created_time().and_then(system_time_to_unix_sec),
            unix_mode,
            win_attrs,
        });
    }
    Ok(out)
}

/// Streams selected RAR entries back to the host via `WorkerResponse` frames.
///
/// # Errors
/// Returns [`CoreError`] on auth, format, or IPC errors.
pub fn stream_extract_rar_readonly<W: Write>(
    archive_path: &Path,
    indices: &[u32],
    password: Option<&str>,
    ipc_writer: &mut W,
) -> Result<(u32, u64), CoreError> {
    let mut reader = open_readonly(archive_path, password)?;
    let wanted: Option<HashSet<u32>> =
        (!indices.is_empty()).then(|| indices.iter().copied().collect());
    let ids: Vec<(u32, rar_rs::EntryId, String, u64)> = reader
        .entries()
        .enumerate()
        .filter_map(|(i, e)| {
            let idx = u32::try_from(i).ok()?;
            if wanted.as_ref().is_none_or(|s| s.contains(&idx))
                && !e.is_dir()
                && e.redirect().is_none()
            {
                Some((idx, e.id(), e.name().to_owned(), e.unpacked_size()))
            } else {
                None
            }
        })
        .collect();

    let mut count = 0u32;
    let mut total_bytes = 0u64;
    for (idx, entry_id, name, unpacked_size) in ids {
        crate::protocol::write_frame(
            ipc_writer,
            &WorkerResponse::FileBegin {
                index: idx,
                path: name,
                uncompressed_size: unpacked_size,
            },
        )?;
        let mut emitter = ChunkEmitter {
            index: idx,
            writer: ipc_writer,
            bytes_sent: 0,
            buf: Vec::with_capacity(64 * 1024),
        };
        reader
            .copy_entry_to(entry_id, &mut emitter)
            .map_err(|e| map_rar_err(&e))?;
        emitter.flush()?;
        total_bytes = total_bytes.saturating_add(emitter.bytes_sent);
        crate::protocol::write_frame(ipc_writer, &WorkerResponse::FileEnd { index: idx })?;
        count = count.saturating_add(1);
    }
    Ok((count, total_bytes))
}

fn open_readonly(archive_path: &Path, password: Option<&str>) -> Result<RarReadOnly, CoreError> {
    let res = match password {
        Some(pw) if !pw.is_empty() => RarReadOnly::open_with_password(archive_path, pw),
        _ => RarReadOnly::open(archive_path),
    };
    res.map_err(|e| map_rar_err(&e))
}

fn map_rar_err(err: &rar_rs::RarError) -> CoreError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("encrypt") || lower.contains("decrypt") {
        CoreError::AuthFailed(msg)
    } else if lower.contains("not found") {
        CoreError::NotFound(msg)
    } else {
        CoreError::CorruptData(msg)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn classify_redirect_uses_enum_variant_not_target_text() {
        assert_eq!(
            classify_redirect(RedirectType::UnixSymlink, "hardware/spec.txt"),
            (true, false, false, Some("hardware/spec.txt".to_owned()))
        );
        assert_eq!(
            classify_redirect(RedirectType::WindowsSymlink, "hardlink_docs/readme.md"),
            (
                true,
                false,
                false,
                Some("hardlink_docs/readme.md".to_owned())
            )
        );
        assert_eq!(
            classify_redirect(RedirectType::WindowsJunction, "hard/dir"),
            (true, false, false, Some("hard/dir".to_owned()))
        );
        assert_eq!(
            classify_redirect(RedirectType::Hardlink, "plain/file.bin"),
            (false, true, false, Some("plain/file.bin".to_owned()))
        );
        assert_eq!(
            classify_redirect(RedirectType::FileCopy, "copy/source.bin"),
            (false, false, true, Some("copy/source.bin".to_owned()))
        );
    }
}
