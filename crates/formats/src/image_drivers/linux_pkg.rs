//! Debian `.deb` (`ar`+`tar`) and RPM (`rpm`+`cpio newc`) package drivers.

use std::collections::HashSet;
use std::io::{self, Read, Seek, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::registry::detect_from_magic;
use crate::stream_drivers::adapters::SubSliceBackend;
use crate::stream_drivers::{BackendReadSeek, open_stream_decoder};
use crate::tar_driver::{copy_limited, extract_tar_stream, read_tar_entry_stream, scan_tar_stream};
use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CompressionMethod, CoreError, EntryKind, ExtractionReport, MemoryBackend, OperationPhase,
    ProgressSink, SafeEntrySink, StorageBackend,
};

struct TrackingCursor {
    inner: BackendReadSeek,
    pos: Arc<AtomicU64>,
}

impl Read for TrackingCursor {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.pos.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl Seek for TrackingCursor {
    fn seek(&mut self, style: io::SeekFrom) -> io::Result<u64> {
        let p = self.inner.seek(style)?;
        self.pos.store(p, Ordering::Relaxed);
        Ok(p)
    }
}

pub struct DebArchiveReader {
    backend: Arc<dyn StorageBackend>,
}

impl std::fmt::Debug for DebArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DebArchiveReader")
            .field("len", &self.backend.len())
            .finish()
    }
}

impl DebArchiveReader {
    pub fn new(backend: Arc<dyn StorageBackend>) -> Self {
        Self { backend }
    }

    fn extract_data_tar_stream(&self) -> Result<Box<dyn Read + Send>, CoreError> {
        let pos = Arc::new(AtomicU64::new(0));
        let cursor = TrackingCursor {
            inner: BackendReadSeek::new(Arc::clone(&self.backend)),
            pos: Arc::clone(&pos),
        };
        let mut ar = ar::Archive::new(cursor);
        while let Some(entry_res) = ar.next_entry() {
            let entry = entry_res?;
            let id = String::from_utf8_lossy(entry.header().identifier()).into_owned();
            let trimmed = id.trim();
            if trimmed.starts_with("data.tar") {
                let start = pos.load(Ordering::Relaxed);
                let size = entry.header().size();
                let ext = std::path::Path::new(trimmed)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                let fmt = match ext.as_deref() {
                    Some("gz") => ArchiveFormatId::Gzip,
                    Some("xz") => ArchiveFormatId::Xz,
                    Some("bz2") => ArchiveFormatId::Bzip2,
                    Some("zst") => ArchiveFormatId::Zstd,
                    _ => ArchiveFormatId::Tar,
                };
                let slice: Arc<dyn StorageBackend> =
                    Arc::new(SubSliceBackend::new(Arc::clone(&self.backend), start, size));
                return open_stream_decoder(fmt, slice, None, None);
            }
        }
        Err(CoreError::CorruptData(
            "DEB archive missing data.tar.* member".to_owned(),
        ))
    }
}

impl ArchiveReader for DebArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: ArchiveFormatId::Deb,
            is_solid: true,
            is_encrypted_headers: false,
            has_encrypted_entries: false,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Zstd],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        scan_tar_stream(self.extract_data_tar_stream()?, sink, cancel)
    }

    fn extract_entries(
        &self,
        indices: &[u32],
        extractor: &dyn SafeEntrySink,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<ExtractionReport, CoreError> {
        extract_tar_stream(
            self.extract_data_tar_stream()?,
            indices,
            extractor,
            progress,
            cancel,
        )
    }

    fn read_entry_stream(
        &self,
        index: u32,
        writer: &mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError> {
        read_tar_entry_stream(
            self.extract_data_tar_stream()?,
            index,
            writer,
            max_bytes,
            cancel,
        )
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust `cpio newc` (070701 / 070702) parser & RPM reader
// ---------------------------------------------------------------------------

/// Parsed entry from a `cpio newc` stream (used by RPM payloads).
#[derive(Debug, Clone)]
pub struct CpioEntry {
    pub path: String,
    pub mode: u32,
    pub data: Vec<u8>,
}

/// Parses an entire `cpio newc`/`crc` payload stream safely.
pub fn parse_cpio_newc(data: &[u8]) -> Result<Vec<CpioEntry>, CoreError> {
    let mut pos = 0usize;
    let mut entries = Vec::new();
    while let Some(header) = data.get(pos..pos + 110) {
        let magic = header.get(0..6).unwrap_or(&[]);
        if magic != b"070701" && magic != b"070702" {
            return Err(CoreError::CorruptData("invalid cpio newc magic".to_owned()));
        }
        let mode = parse_hex_u32(header.get(14..22).unwrap_or(&[]))?;
        let filesize = parse_hex_u32(header.get(54..62).unwrap_or(&[]))? as usize;
        let namesize = parse_hex_u32(header.get(94..102).unwrap_or(&[]))? as usize;
        pos = pos.saturating_add(110);

        let name_end = pos.saturating_add(namesize);
        let name_bytes = data
            .get(pos..name_end)
            .ok_or_else(|| CoreError::CorruptData("truncated cpio name".to_owned()))?;
        let name = String::from_utf8_lossy(name_bytes.strip_suffix(&[0]).unwrap_or(name_bytes))
            .into_owned();
        pos = align4(name_end)?;

        if name == "TRAILER!!!" {
            break;
        }
        let file_end = pos.saturating_add(filesize);
        let payload = data
            .get(pos..file_end)
            .ok_or_else(|| CoreError::CorruptData("truncated cpio payload".to_owned()))?;
        pos = align4(file_end)?;

        entries.push(CpioEntry {
            path: name,
            mode,
            data: payload.to_vec(),
        });
    }
    Ok(entries)
}

fn parse_hex_u32(slice: &[u8]) -> Result<u32, CoreError> {
    let s = std::str::from_utf8(slice)
        .map_err(|_| CoreError::CorruptData("non-ASCII cpio field".to_owned()))?;
    u32::from_str_radix(s, 16)
        .map_err(|_| CoreError::CorruptData(format!("invalid cpio hex field: {s}")))
}

fn align4(n: usize) -> Result<usize, CoreError> {
    n.checked_add(3)
        .map(|v| v & !3)
        .ok_or_else(|| CoreError::CorruptData("cpio alignment overflow".to_owned()))
}

pub struct RpmArchiveReader {
    backend: Arc<dyn StorageBackend>,
}

impl std::fmt::Debug for RpmArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpmArchiveReader")
            .field("len", &self.backend.len())
            .finish()
    }
}

impl RpmArchiveReader {
    pub fn new(backend: Arc<dyn StorageBackend>) -> Self {
        Self { backend }
    }

    fn load_entries(&self) -> Result<Vec<CpioEntry>, CoreError> {
        let mut cursor = io::BufReader::new(BackendReadSeek::new(Arc::clone(&self.backend)));
        let pkg = rpm::Package::parse(&mut cursor)
            .map_err(|e| CoreError::CorruptData(format!("RPM parse error: {e}")))?;
        let raw_payload = pkg.payload;
        let fmt = detect_from_magic(&raw_payload);
        let max_cpio = 512u64 * 1024 * 1024;
        let cpio_bytes = match fmt {
            Some(
                fmt @ (ArchiveFormatId::Gzip
                | ArchiveFormatId::Xz
                | ArchiveFormatId::Bzip2
                | ArchiveFormatId::Zstd),
            ) => {
                let mem = Arc::new(MemoryBackend::new(Bytes::from(raw_payload)));
                let mut dec = open_stream_decoder(fmt, mem, None, None)?;
                let mut out = Vec::new();
                copy_limited(&mut dec, &mut out, Some(max_cpio), &CancelToken::new())?;
                if (out.len() as u64) >= max_cpio {
                    return Err(CoreError::Unsupported(
                        "RPM CPIO payload exceeds 512 MiB limit".to_owned(),
                    ));
                }
                out
            }
            _ => raw_payload,
        };
        parse_cpio_newc(&cpio_bytes)
    }
}

impl ArchiveReader for RpmArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: ArchiveFormatId::Rpm,
            is_solid: true,
            is_encrypted_headers: false,
            has_encrypted_entries: false,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Zstd],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let entries = self.load_entries()?;
        let mut summary = ArchiveSummary::default();
        for (i, e) in entries.iter().enumerate() {
            cancel.check_or_wait()?;
            let file_type = e.mode & 0o170_000;
            let kind = if file_type == 0o040_000 {
                summary.dir_count = summary.dir_count.saturating_add(1);
                EntryKind::Directory
            } else if file_type == 0o120_000 {
                EntryKind::Symlink {
                    raw_target: Bytes::copy_from_slice(&e.data),
                }
            } else if file_type == 0o100_000 || file_type == 0 {
                summary.file_count = summary.file_count.saturating_add(1);
                EntryKind::File
            } else {
                continue;
            };
            let size = e.data.len() as u64;
            summary.total_uncompressed = summary.total_uncompressed.saturating_add(size);
            summary.total_entries = summary.total_entries.saturating_add(1);
            sink(ArchiveEntry {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                raw_path: Bytes::copy_from_slice(e.path.as_bytes()),
                is_utf8_flagged: true,
                kind,
                uncompressed_size: size,
                compressed_size: 0,
                mtime_unix_ns: None,
                ctime_unix_ns: None,
                unix_mode: Some(e.mode & 0o7777),
                win_attrs: None,
                checksum: None,
                method: CompressionMethod::Store,
                is_encrypted: false,
                solid_block_id: None,
                header_offset: 0,
            })?;
        }
        Ok(summary)
    }

    fn extract_entries(
        &self,
        indices: &[u32],
        extractor: &dyn SafeEntrySink,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<ExtractionReport, CoreError> {
        progress.on_phase_change(OperationPhase::Extracting);
        let wanted: Option<HashSet<u32>> =
            (!indices.is_empty()).then(|| indices.iter().copied().collect());
        for (i, e) in self.load_entries()?.into_iter().enumerate() {
            cancel.check_or_wait()?;
            let idx = u32::try_from(i).unwrap_or(u32::MAX);
            if wanted.as_ref().is_some_and(|s| !s.contains(&idx)) {
                continue;
            }
            let file_type = e.mode & 0o170_000;
            if file_type == 0o040_000 {
                extractor.create_dir(&e.path)?;
            } else if file_type == 0o120_000 {
                let target = String::from_utf8_lossy(&e.data).into_owned();
                extractor.queue_symlink(&e.path, &target)?;
            } else if file_type == 0o100_000 || file_type == 0 {
                let meta = ArchiveEntry {
                    index: idx,
                    raw_path: Bytes::copy_from_slice(e.path.as_bytes()),
                    is_utf8_flagged: true,
                    kind: EntryKind::File,
                    uncompressed_size: e.data.len() as u64,
                    compressed_size: 0,
                    mtime_unix_ns: None,
                    ctime_unix_ns: None,
                    unix_mode: Some(e.mode & 0o7777),
                    win_attrs: None,
                    checksum: None,
                    method: CompressionMethod::Store,
                    is_encrypted: false,
                    solid_block_id: None,
                    header_offset: 0,
                };
                progress.on_entry_start(idx, &e.path, meta.uncompressed_size);
                let written = extractor.write_file(&meta, &e.path, &mut &e.data[..], cancel)?;
                progress.on_bytes_processed(written, 0);
            }
        }
        progress.on_phase_change(OperationPhase::FinalizingLinks);
        extractor.finalize_links()
    }

    fn read_entry_stream(
        &self,
        index: u32,
        writer: &mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError> {
        let entries = self.load_entries()?;
        let entry = entries
            .get(index as usize)
            .ok_or_else(|| CoreError::NotFound(format!("RPM entry {index}")))?;
        copy_limited(&mut &entry.data[..], writer, max_bytes, cancel)
    }
}
