//! Apple UDIF `.dmg` (`udif`) read-only archive driver.

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc;

use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CompressionMethod, CoreError, EntryKind, ExtractionReport, OperationPhase, ProgressSink,
    SafeEntrySink,
};

use crate::stream_drivers::adapters::{
    ChannelChunkWriter, LimitedStreamWriter, ResultChannelReader,
};

pub struct DmgArchiveReader {
    path: PathBuf,
}

impl std::fmt::Debug for DmgArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DmgArchiveReader")
            .field("path", &self.path)
            .finish()
    }
}

impl DmgArchiveReader {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl ArchiveReader for DmgArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: ArchiveFormatId::Dmg,
            is_solid: false,
            is_encrypted_headers: false,
            has_encrypted_entries: false,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Lzfse, CompressionMethod::Deflate],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let dmg = udif::DmgArchive::open(&self.path)
            .map_err(|e| CoreError::CorruptData(format!("DMG open: {e}")))?;
        let mut summary = ArchiveSummary::default();
        for (i, part) in dmg.partitions().iter().enumerate() {
            cancel.check_or_wait()?;
            let name = format!("{}_{}.img", part.id, part.name.replace(['/', '\\'], "_"));
            let size = part.size;
            summary.file_count = summary.file_count.saturating_add(1);
            summary.total_uncompressed = summary.total_uncompressed.saturating_add(size);
            summary.total_entries = summary.total_entries.saturating_add(1);
            sink(ArchiveEntry {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                raw_path: Bytes::copy_from_slice(name.as_bytes()),
                is_utf8_flagged: true,
                kind: EntryKind::File,
                uncompressed_size: size,
                compressed_size: 0,
                mtime_unix_ns: None,
                ctime_unix_ns: None,
                unix_mode: Some(0o644),
                win_attrs: None,
                checksum: None,
                method: CompressionMethod::Lzfse,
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
        let mut dmg = udif::DmgArchive::open(&self.path)
            .map_err(|e| CoreError::CorruptData(format!("DMG open: {e}")))?;
        for (i, part) in dmg.partitions().into_iter().enumerate() {
            cancel.check_or_wait()?;
            let idx = u32::try_from(i).unwrap_or(u32::MAX);
            if wanted.as_ref().is_some_and(|s| !s.contains(&idx)) {
                continue;
            }
            let name = format!("{}_{}.img", part.id, part.name.replace(['/', '\\'], "_"));
            let meta = ArchiveEntry {
                index: idx,
                raw_path: Bytes::copy_from_slice(name.as_bytes()),
                is_utf8_flagged: true,
                kind: EntryKind::File,
                uncompressed_size: part.size,
                compressed_size: 0,
                mtime_unix_ns: None,
                ctime_unix_ns: None,
                unix_mode: Some(0o644),
                win_attrs: None,
                checksum: None,
                method: CompressionMethod::Lzfse,
                is_encrypted: false,
                solid_block_id: None,
                header_offset: 0,
            };
            progress.on_entry_start(idx, &name, meta.uncompressed_size);
            let part_id = part.id;
            let written = std::thread::scope(|scope| -> Result<u64, CoreError> {
                let (tx, rx) = mpsc::sync_channel::<Result<Bytes, CoreError>>(8);
                let dmg_ref = &mut dmg;
                let producer = scope.spawn(move || -> Result<(), CoreError> {
                    let mut chunk_w = ChannelChunkWriter::new(tx);
                    let res = dmg_ref.extract_partition_to(part_id, &mut chunk_w);
                    match res {
                        Ok(_) => {
                            let _ = chunk_w.flush();
                            Ok(())
                        }
                        Err(e) => {
                            let msg = format!("DMG extract: {e}");
                            chunk_w.send_error(CoreError::CorruptData(msg.clone()));
                            Err(CoreError::CorruptData(msg))
                        }
                    }
                });
                let mut reader = ResultChannelReader::new(rx);
                let sink_res = extractor.write_file(&meta, &name, &mut reader, cancel);
                drop(reader);
                let prod_res = producer
                    .join()
                    .map_err(|_| CoreError::Internal("DMG streaming thread panicked".to_owned()))?;
                let written = sink_res?;
                prod_res?;
                Ok(written)
            })?;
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
        let mut dmg = udif::DmgArchive::open(&self.path)
            .map_err(|e| CoreError::CorruptData(format!("DMG open: {e}")))?;
        let parts = dmg.partitions();
        let part = parts
            .get(index as usize)
            .ok_or_else(|| CoreError::NotFound(format!("DMG partition {index}")))?;
        let mut limited = LimitedStreamWriter::new(writer, max_bytes, cancel);
        match dmg.extract_partition_to(part.id, &mut limited) {
            Ok(_) => Ok(limited.written()),
            Err(_) if limited.limit_reached() => Ok(limited.written()),
            Err(_) if cancel.is_cancelled() => Err(CoreError::Cancelled),
            Err(e) => Err(CoreError::CorruptData(format!("DMG extract: {e}"))),
        }
    }
}
