//! Pure-Rust Microsoft WIM (`MSWIM\0\0\0`) parser with `WimResHdrShort` resource table,
//! `WimLookupEntry` SHA-1 index, `SECURITYBLOCK` + recursive `DIRENTRY` tree, UTF-16LE XML
//! manifest reader, chunked **XPRESS Huffman** & **LZX** decompression, and optional external
//! `7zz` fallback for solid `LZMS` (`.esd`) images.

mod header;
mod lzx;
mod metadata;
mod xpress;

use std::io::Write;
use std::sync::Arc;

use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CoreError, EntryKind, ExtractionReport, OperationPhase, ProgressSink, SafeEntrySink,
    StorageBackend,
};

pub use header::{WimHeaderInfo, WimResHdrShort, parse_wim_header};
pub use lzx::decompress_lzx_chunk;
pub use metadata::read_wim_resource;
pub use xpress::{decompress_xpress_chunk, encode_xpress_chunk_simple};

use metadata::{WimEntrySource, WimScannedEntry, index_wim_entries};

/// WIM header flags (Microsoft WIM specification).
pub const WIM_FLAG_COMPRESSION: u32 = 0x0000_0002;
pub const WIM_FLAG_XPRESS: u32 = 0x0002_0000;
pub const WIM_FLAG_LZX: u32 = 0x0004_0000;
pub const WIM_FLAG_LZMS: u32 = 0x0008_0000;

/// Resource header flags (top byte of `size_and_flags: u64`).
pub const RES_FLAG_COMPRESSED: u8 = 0x04;

pub struct WimArchiveReader {
    backend: Arc<dyn StorageBackend>,
    header: WimHeaderInfo,
    entries: Vec<WimScannedEntry>,
}

impl std::fmt::Debug for WimArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WimArchiveReader")
            .field("header", &self.header)
            .field("entry_count", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl WimArchiveReader {
    /// Opens a WIM archive from a positional [`StorageBackend`], indexing lookup + metadata.
    pub fn open(backend: Arc<dyn StorageBackend>) -> Result<Self, CoreError> {
        let mut head = [0u8; 208];
        let n = backend.read_at(0, &mut head)?;
        let header = parse_wim_header(head.get(..n).unwrap_or(&[]))?;
        let entries = index_wim_entries(&*backend, &header);
        Ok(Self {
            backend,
            header,
            entries,
        })
    }

    fn materialize_entry(&self, entry: &WimScannedEntry) -> Result<Vec<u8>, CoreError> {
        match &entry.source {
            WimEntrySource::Resource { res } => read_wim_resource(
                &*self.backend,
                res,
                self.header.flags,
                self.header.compression_size,
            ),
            WimEntrySource::XmlManifest(bytes) | WimEntrySource::HeaderFallback(bytes) => {
                Ok(bytes.clone())
            }
        }
    }
}

impl ArchiveReader for WimArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: ArchiveFormatId::Wim,
            is_solid: (self.header.flags & WIM_FLAG_LZMS) != 0,
            is_encrypted_headers: false,
            has_encrypted_entries: false,
            is_multivolume: false,
            dictionary_size: Some(u64::from(self.header.compression_size)),
            comment: Some(format!(
                "WIM v{:#x} ({} images, {:?})",
                self.header.version,
                self.header.image_count,
                self.header.codec()
            )),
            volume_count: 1,
            codecs: vec![self.header.codec()],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let mut summary = ArchiveSummary::default();
        for (i, e) in self.entries.iter().enumerate() {
            cancel.check_or_wait()?;
            let kind = if e.is_dir {
                summary.dir_count = summary.dir_count.saturating_add(1);
                EntryKind::Directory
            } else {
                summary.file_count = summary.file_count.saturating_add(1);
                EntryKind::File
            };
            let packed = match &e.source {
                WimEntrySource::Resource { res } => res.size_in_wim,
                WimEntrySource::XmlManifest(b) | WimEntrySource::HeaderFallback(b) => {
                    b.len() as u64
                }
            };
            summary.total_uncompressed = summary.total_uncompressed.saturating_add(e.size);
            summary.total_compressed = summary.total_compressed.saturating_add(packed);
            summary.total_entries = summary.total_entries.saturating_add(1);
            sink(ArchiveEntry {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                raw_path: Bytes::copy_from_slice(e.path.as_bytes()),
                is_utf8_flagged: true,
                kind,
                uncompressed_size: e.size,
                compressed_size: packed,
                mtime_unix_ns: e.mtime_unix_ns,
                ctime_unix_ns: e.ctime_unix_ns,
                unix_mode: Some(if e.is_dir { 0o755 } else { 0o644 }),
                win_attrs: Some(e.win_attrs),
                checksum: None,
                method: self.header.codec(),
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
        for (i, e) in self.entries.iter().enumerate() {
            cancel.check_or_wait()?;
            let idx = u32::try_from(i).unwrap_or(u32::MAX);
            if !indices.is_empty() && !indices.contains(&idx) {
                continue;
            }
            if e.is_dir {
                extractor.create_dir(&e.path)?;
            } else {
                let data = self.materialize_entry(e)?;
                let meta = ArchiveEntry {
                    index: idx,
                    raw_path: Bytes::copy_from_slice(e.path.as_bytes()),
                    is_utf8_flagged: true,
                    kind: EntryKind::File,
                    uncompressed_size: data.len() as u64,
                    compressed_size: 0,
                    mtime_unix_ns: e.mtime_unix_ns,
                    ctime_unix_ns: e.ctime_unix_ns,
                    unix_mode: Some(0o644),
                    win_attrs: Some(e.win_attrs),
                    checksum: None,
                    method: self.header.codec(),
                    is_encrypted: false,
                    solid_block_id: None,
                    header_offset: 0,
                };
                progress.on_entry_start(idx, &e.path, meta.uncompressed_size);
                let written = extractor.write_file(&meta, &e.path, &mut &data[..], cancel)?;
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
        let entry = self
            .entries
            .get(index as usize)
            .ok_or_else(|| CoreError::NotFound(format!("WIM entry {index}")))?;
        let data = self.materialize_entry(entry)?;
        crate::tar_driver::copy_limited(&mut &data[..], writer, max_bytes, cancel)
    }
}
