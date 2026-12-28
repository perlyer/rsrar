//! Safe TAR reader/writer (USTAR, GNU, PAX).
//!
//! `tar::Archive::unpack` is NEVER called anywhere in `rsrar` — all extraction routes
//! through `rsrar_core::SafeEntrySink`.

use std::collections::HashSet;
use std::io::{self, Read, Write};

use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveSummary, ArchiveWriter, CancelToken,
    CompressionMethod, CoreError, EntryKind, ExtractionReport, OperationPhase, ProgressSink,
    SafeEntrySink, WriteEntryMeta, WriteSummary,
};

/// Scans a TAR stream into entries without writing anything to disk.
///
/// # Errors
/// Returns [`CoreError`] on corrupt headers or cancellation.
pub fn scan_tar_stream<R: Read>(
    reader: R,
    sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
    cancel: &CancelToken,
) -> Result<ArchiveSummary, CoreError> {
    let mut archive = tar::Archive::new(reader);
    let mut summary = ArchiveSummary::default();
    let mut idx = 0u32;

    for item in archive.entries()? {
        cancel.check_or_wait()?;
        let entry = item?;
        let raw_path_bytes = entry.path_bytes().to_vec();
        let header = entry.header();
        let size = header.size()?;
        let entry_type = header.entry_type();
        let kind = if entry_type.is_dir() {
            summary.dir_count = summary.dir_count.saturating_add(1);
            EntryKind::Directory
        } else if entry_type.is_symlink() {
            let target = entry
                .link_name_bytes()
                .map_or_else(Bytes::new, |b| Bytes::copy_from_slice(&b));
            EntryKind::Symlink { raw_target: target }
        } else if entry_type.is_hard_link() {
            EntryKind::Hardlink { target_index: 0 }
        } else if entry_type.is_file() {
            summary.file_count = summary.file_count.saturating_add(1);
            EntryKind::File
        } else {
            idx = idx.saturating_add(1);
            continue;
        };
        let mtime = header.mtime().ok().map(|t| i128::from(t) * 1_000_000_000);
        let mode = header.mode().ok();
        let offset = entry.raw_header_position();

        summary.total_uncompressed = summary.total_uncompressed.saturating_add(size);
        summary.total_compressed = summary.total_compressed.saturating_add(size);
        summary.total_entries = summary.total_entries.saturating_add(1);

        sink(ArchiveEntry {
            index: idx,
            raw_path: Bytes::from(raw_path_bytes),
            is_utf8_flagged: true,
            kind,
            uncompressed_size: size,
            compressed_size: size,
            mtime_unix_ns: mtime,
            ctime_unix_ns: None,
            unix_mode: mode,
            win_attrs: None,
            checksum: None,
            method: CompressionMethod::Store,
            is_encrypted: false,
            solid_block_id: None,
            header_offset: offset,
        })?;
        idx = idx.saturating_add(1);
    }
    Ok(summary)
}

/// Extracts selected (or all if `indices` is empty) TAR entries through `SafeEntrySink`.
///
/// # Errors
/// Returns [`CoreError`] on security violations, corrupt TAR headers, cancellation, or I/O errors.
pub fn extract_tar_stream<R: Read>(
    reader: R,
    indices: &[u32],
    extractor: &dyn SafeEntrySink,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<ExtractionReport, CoreError> {
    progress.on_phase_change(OperationPhase::Extracting);
    let wanted: Option<HashSet<u32>> =
        (!indices.is_empty()).then(|| indices.iter().copied().collect());
    let mut archive = tar::Archive::new(reader);
    let mut idx = 0u32;

    for item in archive.entries()? {
        cancel.check_or_wait()?;
        let mut entry = item?;
        let selected = wanted.as_ref().is_none_or(|s| s.contains(&idx));
        if selected {
            let raw_path_bytes = entry.path_bytes().to_vec();
            let decoded = String::from_utf8_lossy(&raw_path_bytes).into_owned();
            let header = entry.header();
            let entry_type = header.entry_type();
            let size = header.size()?;

            if entry_type.is_dir() {
                extractor.create_dir(&decoded)?;
            } else if entry_type.is_symlink() {
                if let Some(link) = entry.link_name_bytes() {
                    let target = String::from_utf8_lossy(&link).into_owned();
                    extractor.queue_symlink(&decoded, &target)?;
                }
            } else if entry_type.is_hard_link() {
                if let Some(link) = entry.link_name_bytes() {
                    let target = String::from_utf8_lossy(&link).into_owned();
                    extractor.queue_hardlink(&decoded, &target)?;
                }
            } else if entry_type.is_file() {
                progress.on_entry_start(idx, &decoded, size);
                let meta_entry = ArchiveEntry {
                    index: idx,
                    raw_path: Bytes::from(raw_path_bytes),
                    is_utf8_flagged: true,
                    kind: EntryKind::File,
                    uncompressed_size: size,
                    compressed_size: size,
                    mtime_unix_ns: header.mtime().ok().map(|t| i128::from(t) * 1_000_000_000),
                    ctime_unix_ns: None,
                    unix_mode: header.mode().ok(),
                    win_attrs: None,
                    checksum: None,
                    method: CompressionMethod::Store,
                    is_encrypted: false,
                    solid_block_id: None,
                    header_offset: entry.raw_header_position(),
                };
                let written = extractor.write_file(&meta_entry, &decoded, &mut entry, cancel)?;
                progress.on_bytes_processed(written, written);
            }
        }
        idx = idx.saturating_add(1);
    }

    progress.on_phase_change(OperationPhase::FinalizingLinks);
    extractor.finalize_links()
}

/// Streams a single TAR entry matching `target_index` into `writer`.
///
/// # Errors
/// Returns [`CoreError::NotFound`] if the index does not exist.
pub fn read_tar_entry_stream<R: Read>(
    reader: R,
    target_index: u32,
    writer: &mut dyn Write,
    max_bytes: Option<u64>,
    cancel: &CancelToken,
) -> Result<u64, CoreError> {
    let mut archive = tar::Archive::new(reader);
    for (i, item) in archive.entries()?.enumerate() {
        cancel.check_or_wait()?;
        let mut entry = item?;
        if u32::try_from(i).ok() == Some(target_index) {
            return copy_limited(&mut entry, writer, max_bytes, cancel);
        }
    }
    Err(CoreError::NotFound(format!("tar entry {target_index}")))
}

/// Default container descriptor for TAR variants.
#[must_use]
pub fn tar_format_info(
    format: ArchiveFormatId,
    outer_codec: CompressionMethod,
) -> ArchiveFormatInfo {
    let codecs = if matches!(format, ArchiveFormatId::Tar) {
        vec![CompressionMethod::Store]
    } else {
        vec![outer_codec]
    };
    ArchiveFormatInfo {
        format,
        is_solid: !matches!(format, ArchiveFormatId::Tar),
        is_encrypted_headers: false,
        has_encrypted_entries: false,
        is_multivolume: false,
        dictionary_size: None,
        comment: None,
        volume_count: 1,
        codecs,
    }
}

type FinishHook<W> = Box<dyn FnOnce(W) -> Result<(), CoreError> + Send>;

/// TAR archive writer wrapping any destination `Write` stream (raw, Gzip, Zstd, XZ, AEAD).
pub struct TarStreamWriter<W: Write> {
    builder: tar::Builder<W>,
    summary: WriteSummary,
    on_finish: Option<FinishHook<W>>,
}

impl<W: Write> std::fmt::Debug for TarStreamWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TarStreamWriter")
            .field("summary", &self.summary)
            .finish_non_exhaustive()
    }
}

impl<W: Write + Send> TarStreamWriter<W> {
    /// Creates a new TAR stream writer.
    #[must_use]
    pub fn new(writer: W) -> Self {
        Self {
            builder: tar::Builder::new(writer),
            summary: WriteSummary::default(),
            on_finish: None,
        }
    }

    /// Creates a TAR stream writer with a post-TAR finalization hook (e.g., finishing Zstd/AEAD).
    #[must_use]
    pub fn with_finalizer<F>(writer: W, finalizer: F) -> Self
    where
        F: FnOnce(W) -> Result<(), CoreError> + Send + 'static,
    {
        Self {
            builder: tar::Builder::new(writer),
            summary: WriteSummary::default(),
            on_finish: Some(Box::new(finalizer)),
        }
    }
}

impl<W: Write + Send + 'static> ArchiveWriter for TarStreamWriter<W> {
    fn add_entry(
        &mut self,
        meta: WriteEntryMeta,
        source: &mut dyn Read,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), CoreError> {
        cancel.check_or_wait()?;
        let clean = meta.archive_path.trim_start_matches(['/', '\\']);
        let mut header = tar::Header::new_gnu();
        if let Some(mtime) = meta.mtime_unix_sec
            && mtime >= 0
        {
            header.set_mtime(mtime.cast_unsigned());
        }
        if let Some(mode) = meta.unix_mode {
            header.set_mode(mode);
        } else {
            header.set_mode(if meta.is_dir { 0o755 } else { 0o644 });
        }

        if meta.is_dir {
            header.set_entry_type(tar::EntryType::Directory);
            header.set_size(0);
            header.set_cksum();
            let dir_path = if clean.ends_with('/') {
                clean.to_owned()
            } else {
                format!("{clean}/")
            };
            self.builder
                .append_data(&mut header, &dir_path, io::empty())?;
            self.summary.dirs_written = self.summary.dirs_written.saturating_add(1);
        } else if let Some(target) = &meta.symlink_target {
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_cksum();
            self.builder.append_link(&mut header, clean, target)?;
        } else {
            let size = if let Some(s) = meta.size_hint {
                header.set_size(s);
                header.set_cksum();
                progress.on_entry_start(self.summary.files_written, clean, s);
                self.builder.append_data(&mut header, clean, source)?;
                s
            } else {
                let mut buf = Vec::new();
                source.read_to_end(&mut buf)?;
                let len = buf.len() as u64;
                header.set_size(len);
                header.set_cksum();
                progress.on_entry_start(self.summary.files_written, clean, len);
                self.builder.append_data(&mut header, clean, &buf[..])?;
                len
            };
            progress.on_bytes_processed(size, size);
            self.summary.files_written = self.summary.files_written.saturating_add(1);
            self.summary.bytes_input = self.summary.bytes_input.saturating_add(size);
        }
        Ok(())
    }

    fn finish(self: Box<Self>, cancel: &CancelToken) -> Result<WriteSummary, CoreError> {
        cancel.check_or_wait()?;
        let inner = self.builder.into_inner()?;
        if let Some(fin) = self.on_finish {
            fin(inner)?;
        }
        Ok(self.summary)
    }
}

/// Copies up to `max_bytes` from `reader` to `writer` while respecting `CancelToken`.
///
/// # Errors
/// Returns [`CoreError`] on cancellation or I/O failure.
pub fn copy_limited(
    reader: &mut dyn Read,
    writer: &mut dyn Write,
    max_bytes: Option<u64>,
    cancel: &CancelToken,
) -> Result<u64, CoreError> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        cancel.check_or_wait()?;
        let max_take = match max_bytes {
            Some(limit) => {
                let rem = limit.saturating_sub(total);
                if rem == 0 {
                    break;
                }
                usize::try_from(rem).unwrap_or(buf.len()).min(buf.len())
            }
            None => buf.len(),
        };
        let Some(slice) = buf.get_mut(..max_take) else {
            break;
        };
        let n = reader.read(slice)?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            writer.write_all(chunk)?;
        }
        total = total.saturating_add(n as u64);
    }
    Ok(total)
}
