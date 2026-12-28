//! Microsoft Cabinet (`cab`) and Compound File Binary / MSI (`cfb`) drivers.

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use crate::stream_drivers::BackendReadSeek;
use crate::tar_driver::copy_limited;
use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CompressionMethod, CoreError, EntryKind, ExtractionReport, OperationPhase, ProgressSink,
    SafeEntrySink, StorageBackend,
};

pub struct CabArchiveReader {
    backend: Arc<dyn StorageBackend>,
}

impl std::fmt::Debug for CabArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CabArchiveReader")
            .field("len", &self.backend.len())
            .finish()
    }
}

impl CabArchiveReader {
    pub fn new(backend: Arc<dyn StorageBackend>) -> Self {
        Self { backend }
    }
}

impl ArchiveReader for CabArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: ArchiveFormatId::Cab,
            is_solid: false,
            is_encrypted_headers: false,
            has_encrypted_entries: false,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Lzx],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let cab = cab::Cabinet::new(BackendReadSeek::new(Arc::clone(&self.backend)))?;
        let mut summary = ArchiveSummary::default();
        let mut idx = 0u32;
        for folder in cab.folder_entries() {
            for file in folder.file_entries() {
                cancel.check_or_wait()?;
                let size = u64::from(file.uncompressed_size());
                summary.file_count = summary.file_count.saturating_add(1);
                summary.total_uncompressed = summary.total_uncompressed.saturating_add(size);
                summary.total_entries = summary.total_entries.saturating_add(1);
                sink(ArchiveEntry {
                    index: idx,
                    raw_path: Bytes::copy_from_slice(file.name().as_bytes()),
                    is_utf8_flagged: true,
                    kind: EntryKind::File,
                    uncompressed_size: size,
                    compressed_size: 0,
                    mtime_unix_ns: None,
                    ctime_unix_ns: None,
                    unix_mode: None,
                    win_attrs: None,
                    checksum: None,
                    method: CompressionMethod::Lzx,
                    is_encrypted: false,
                    solid_block_id: None,
                    header_offset: 0,
                })?;
                idx = idx.saturating_add(1);
            }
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
        let mut cab = cab::Cabinet::new(BackendReadSeek::new(Arc::clone(&self.backend)))?;
        let names: Vec<(u32, String, u64)> = cab
            .folder_entries()
            .flat_map(cab::FolderEntry::file_entries)
            .enumerate()
            .map(|(i, f)| {
                (
                    u32::try_from(i).unwrap_or(u32::MAX),
                    f.name().to_owned(),
                    u64::from(f.uncompressed_size()),
                )
            })
            .collect();
        let wanted: Option<HashSet<u32>> =
            (!indices.is_empty()).then(|| indices.iter().copied().collect());
        for (idx, name, size) in names {
            cancel.check_or_wait()?;
            if wanted.as_ref().is_some_and(|s| !s.contains(&idx)) {
                continue;
            }
            let mut reader = cab.read_file(&name)?;
            let meta = ArchiveEntry {
                index: idx,
                raw_path: Bytes::copy_from_slice(name.as_bytes()),
                is_utf8_flagged: true,
                kind: EntryKind::File,
                uncompressed_size: size,
                compressed_size: 0,
                mtime_unix_ns: None,
                ctime_unix_ns: None,
                unix_mode: None,
                win_attrs: None,
                checksum: None,
                method: CompressionMethod::Lzx,
                is_encrypted: false,
                solid_block_id: None,
                header_offset: 0,
            };
            progress.on_entry_start(idx, &name, size);
            let written = extractor.write_file(&meta, &name, &mut reader, cancel)?;
            progress.on_bytes_processed(written, 0);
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
        let mut cab = cab::Cabinet::new(BackendReadSeek::new(Arc::clone(&self.backend)))?;
        let target = cab
            .folder_entries()
            .flat_map(cab::FolderEntry::file_entries)
            .nth(index as usize)
            .map(|f| f.name().to_owned())
            .ok_or_else(|| CoreError::NotFound(format!("CAB entry {index}")))?;
        let mut reader = cab.read_file(&target)?;
        copy_limited(&mut reader, writer, max_bytes, cancel)
    }
}

// ---------------------------------------------------------------------------
// MSI / OLE Compound File Binary (`cfb`)
// ---------------------------------------------------------------------------

pub struct CfbArchiveReader {
    backend: Arc<dyn StorageBackend>,
}

impl std::fmt::Debug for CfbArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CfbArchiveReader")
            .field("len", &self.backend.len())
            .finish()
    }
}

impl CfbArchiveReader {
    pub fn new(backend: Arc<dyn StorageBackend>) -> Self {
        Self { backend }
    }
}

impl ArchiveReader for CfbArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: ArchiveFormatId::Msi,
            is_solid: false,
            is_encrypted_headers: false,
            has_encrypted_entries: false,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Store],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let cf = cfb::CompoundFile::open(BackendReadSeek::new(Arc::clone(&self.backend)))?;
        let mut summary = ArchiveSummary::default();
        let mut idx = 0u32;
        for entry in cf.walk() {
            cancel.check_or_wait()?;
            let raw = entry.path().to_string_lossy().into_owned();
            let clean = raw.trim_start_matches('/').to_owned();
            if clean.is_empty() {
                continue;
            }
            let kind = if entry.is_storage() {
                summary.dir_count = summary.dir_count.saturating_add(1);
                EntryKind::Directory
            } else {
                summary.file_count = summary.file_count.saturating_add(1);
                EntryKind::File
            };
            let size = entry.len();
            summary.total_uncompressed = summary.total_uncompressed.saturating_add(size);
            summary.total_entries = summary.total_entries.saturating_add(1);
            sink(ArchiveEntry {
                index: idx,
                raw_path: Bytes::copy_from_slice(clean.as_bytes()),
                is_utf8_flagged: true,
                kind,
                uncompressed_size: size,
                compressed_size: size,
                mtime_unix_ns: None,
                ctime_unix_ns: None,
                unix_mode: None,
                win_attrs: None,
                checksum: None,
                method: CompressionMethod::Store,
                is_encrypted: false,
                solid_block_id: None,
                header_offset: 0,
            })?;
            idx = idx.saturating_add(1);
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
        let mut cf = cfb::CompoundFile::open(BackendReadSeek::new(Arc::clone(&self.backend)))?;
        let entries: Vec<(u32, PathBuf, bool, u64)> = cf
            .walk()
            .filter(|e| {
                !e.path()
                    .to_string_lossy()
                    .trim_start_matches('/')
                    .is_empty()
            })
            .enumerate()
            .map(|(i, e)| {
                (
                    u32::try_from(i).unwrap_or(u32::MAX),
                    e.path().to_path_buf(),
                    e.is_storage(),
                    e.len(),
                )
            })
            .collect();
        let wanted: Option<HashSet<u32>> =
            (!indices.is_empty()).then(|| indices.iter().copied().collect());
        for (idx, path, is_dir, size) in entries {
            cancel.check_or_wait()?;
            if wanted.as_ref().is_some_and(|s| !s.contains(&idx)) {
                continue;
            }
            let clean = path.to_string_lossy().trim_start_matches('/').to_owned();
            if is_dir {
                extractor.create_dir(&clean)?;
            } else {
                let mut stream = cf.open_stream(&path)?;
                let meta = ArchiveEntry {
                    index: idx,
                    raw_path: Bytes::copy_from_slice(clean.as_bytes()),
                    is_utf8_flagged: true,
                    kind: EntryKind::File,
                    uncompressed_size: size,
                    compressed_size: size,
                    mtime_unix_ns: None,
                    ctime_unix_ns: None,
                    unix_mode: None,
                    win_attrs: None,
                    checksum: None,
                    method: CompressionMethod::Store,
                    is_encrypted: false,
                    solid_block_id: None,
                    header_offset: 0,
                };
                progress.on_entry_start(idx, &clean, size);
                let written = extractor.write_file(&meta, &clean, &mut stream, cancel)?;
                progress.on_bytes_processed(written, written);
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
        let mut cf = cfb::CompoundFile::open(BackendReadSeek::new(Arc::clone(&self.backend)))?;
        let target = cf
            .walk()
            .filter(|e| {
                !e.path()
                    .to_string_lossy()
                    .trim_start_matches('/')
                    .is_empty()
            })
            .nth(index as usize)
            .map(|e| e.path().to_path_buf())
            .ok_or_else(|| CoreError::NotFound(format!("CFB stream {index}")))?;
        let mut stream = cf.open_stream(&target)?;
        copy_limited(&mut stream, writer, max_bytes, cancel)
    }
}
