//! SquashFS & AppImage (`backhand`) read-only archive driver.

use std::io::{self, Write};
use std::sync::Arc;

use crate::registry::find_subslice;
use crate::stream_drivers::BackendReadSeek;
use crate::tar_driver::copy_limited;
use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CompressionMethod, CoreError, EntryKind, ExtractionReport, OperationPhase, ProgressSink,
    SafeEntrySink, StorageBackend,
};

pub struct SquashFsArchiveReader {
    backend: Arc<dyn StorageBackend>,
    format: ArchiveFormatId,
    offset: u64,
}

impl std::fmt::Debug for SquashFsArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SquashFsArchiveReader")
            .field("format", &self.format)
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

impl SquashFsArchiveReader {
    pub fn open(
        backend: Arc<dyn StorageBackend>,
        format: ArchiveFormatId,
    ) -> Result<Self, CoreError> {
        let offset = if matches!(format, ArchiveFormatId::AppImage) {
            locate_squashfs_offset(&*backend)?
        } else {
            0
        };
        Ok(Self {
            backend,
            format,
            offset,
        })
    }
}

fn locate_squashfs_offset(backend: &dyn StorageBackend) -> Result<u64, CoreError> {
    let scan_cap = backend.len().min(4 * 1024 * 1024);
    let mut buf = vec![0u8; usize::try_from(scan_cap).unwrap_or(0)];
    let n = backend.read_at(0, &mut buf)?;
    if let Some(slice) = buf.get(..n)
        && let Some(pos) = find_subslice(slice, b"hsqs")
    {
        return Ok(pos as u64);
    }
    Err(CoreError::CorruptData(
        "AppImage missing embedded SquashFS superblock".to_owned(),
    ))
}

impl ArchiveReader for SquashFsArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: self.format,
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
        let cursor = io::BufReader::new(BackendReadSeek::new(Arc::clone(&self.backend)));
        let fs = backhand::FilesystemReader::from_reader_with_offset(cursor, self.offset)
            .map_err(|e| CoreError::CorruptData(format!("SquashFS parse: {e}")))?;
        let mut summary = ArchiveSummary::default();
        for (i, node) in fs.files().enumerate() {
            cancel.check_or_wait()?;
            let path = node
                .fullpath
                .to_string_lossy()
                .trim_start_matches('/')
                .to_owned();
            if path.is_empty() {
                continue;
            }
            let (kind, size) = match &node.inner {
                backhand::InnerNode::Dir(_) => {
                    summary.dir_count = summary.dir_count.saturating_add(1);
                    (EntryKind::Directory, 0)
                }
                backhand::InnerNode::File(f) => {
                    summary.file_count = summary.file_count.saturating_add(1);
                    (EntryKind::File, f.file_len() as u64)
                }
                backhand::InnerNode::Symlink(s) => (
                    EntryKind::Symlink {
                        raw_target: Bytes::copy_from_slice(s.link.to_string_lossy().as_bytes()),
                    },
                    0,
                ),
                _ => continue,
            };
            summary.total_uncompressed = summary.total_uncompressed.saturating_add(size);
            summary.total_entries = summary.total_entries.saturating_add(1);
            sink(ArchiveEntry {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                raw_path: Bytes::copy_from_slice(path.as_bytes()),
                is_utf8_flagged: true,
                kind,
                uncompressed_size: size,
                compressed_size: 0,
                mtime_unix_ns: None,
                ctime_unix_ns: None,
                unix_mode: Some(u32::from(node.header.permissions)),
                win_attrs: None,
                checksum: None,
                method: CompressionMethod::Zstd,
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
        let cursor = io::BufReader::new(BackendReadSeek::new(Arc::clone(&self.backend)));
        let fs = backhand::FilesystemReader::from_reader_with_offset(cursor, self.offset)
            .map_err(|e| CoreError::CorruptData(format!("SquashFS parse: {e}")))?;
        for (i, node) in fs.files().enumerate() {
            cancel.check_or_wait()?;
            let idx = u32::try_from(i).unwrap_or(u32::MAX);
            if !indices.is_empty() && !indices.contains(&idx) {
                continue;
            }
            let path = node
                .fullpath
                .to_string_lossy()
                .trim_start_matches('/')
                .to_owned();
            if path.is_empty() {
                continue;
            }
            match &node.inner {
                backhand::InnerNode::Dir(_) => extractor.create_dir(&path)?,
                backhand::InnerNode::Symlink(s) => {
                    extractor.queue_symlink(&path, &s.link.to_string_lossy())?;
                }
                backhand::InnerNode::File(file) => {
                    let mut reader = fs.file(file).reader();
                    let meta = ArchiveEntry {
                        index: idx,
                        raw_path: Bytes::copy_from_slice(path.as_bytes()),
                        is_utf8_flagged: true,
                        kind: EntryKind::File,
                        uncompressed_size: file.file_len() as u64,
                        compressed_size: 0,
                        mtime_unix_ns: None,
                        ctime_unix_ns: None,
                        unix_mode: Some(u32::from(node.header.permissions)),
                        win_attrs: None,
                        checksum: None,
                        method: CompressionMethod::Zstd,
                        is_encrypted: false,
                        solid_block_id: None,
                        header_offset: 0,
                    };
                    progress.on_entry_start(idx, &path, meta.uncompressed_size);
                    let written = extractor.write_file(&meta, &path, &mut reader, cancel)?;
                    progress.on_bytes_processed(written, 0);
                }
                _ => {}
            }
        }
        extractor.finalize_links()
    }

    fn read_entry_stream(
        &self,
        index: u32,
        writer: &mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError> {
        let cursor = io::BufReader::new(BackendReadSeek::new(Arc::clone(&self.backend)));
        let fs = backhand::FilesystemReader::from_reader_with_offset(cursor, self.offset)
            .map_err(|e| CoreError::CorruptData(format!("SquashFS parse: {e}")))?;
        let node = fs
            .files()
            .nth(index as usize)
            .ok_or_else(|| CoreError::NotFound(format!("SquashFS entry {index}")))?;
        if let backhand::InnerNode::File(file) = &node.inner {
            let mut reader = fs.file(file).reader();
            return copy_limited(&mut reader, writer, max_bytes, cancel);
        }
        Err(CoreError::NotFound(format!("SquashFS file {index}")))
    }
}
