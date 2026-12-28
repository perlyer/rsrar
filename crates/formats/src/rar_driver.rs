//! Hybrid RAR driver: safe `winnow`-style signature inspector + sandboxed `rsrar-worker`
//! bridge (strictly Read-Only inside `rsrar`) + external `rar` command discovery.

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CompressionMethod, CoreError, EntryChecksum, EntryKind, ExtractionReport, OperationPhase,
    ProgressSink, SafeEntrySink,
};
use rsrar_worker_sandbox::{ExternalRarEngines, WorkerClient, WorkerEntryMeta, WorkerResponse};
use winnow::Parser;
use winnow::token::literal;

use crate::stream_drivers::adapters::ResultChannelReader;

/// Detects RAR container family from leading bytes using `winnow`.
#[must_use]
pub fn detect_rar_signature(prefix: &[u8]) -> Option<ArchiveFormatId> {
    let mut input5 = prefix;
    if literal::<_, _, winnow::error::ContextError>(b"Rar!\x1A\x07\x01\x00".as_slice())
        .parse_next(&mut input5)
        .is_ok()
    {
        return Some(ArchiveFormatId::Rar5);
    }
    let mut input4 = prefix;
    if literal::<_, _, winnow::error::ContextError>(b"Rar!\x1A\x07\x00".as_slice())
        .parse_next(&mut input4)
        .is_ok()
    {
        return Some(ArchiveFormatId::Rar4);
    }
    None
}

/// Read-Only RAR archive reader delegating parsing to the zero-privilege `rsrar-worker` sandbox.
#[derive(Debug)]
pub struct SandboxedRarReader {
    path: PathBuf,
    format: ArchiveFormatId,
    password: Option<String>,
}

impl SandboxedRarReader {
    /// Creates a sandboxed read-only RAR reader for `path`.
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] or [`CoreError::CorruptData`] if the signature is invalid.
    pub fn open(path: &Path, password: Option<String>) -> Result<Self, CoreError> {
        use std::io::Read;
        let mut f = std::fs::File::open(path)?;
        let mut head = [0u8; 16];
        let mut n = 0usize;
        while n < head.len() {
            let Some(tail) = head.get_mut(n..) else {
                break;
            };
            let k = f.read(tail)?;
            if k == 0 {
                break;
            }
            n += k;
        }
        let format = detect_rar_signature(head.get(..n).unwrap_or(&[]))
            .ok_or_else(|| CoreError::CorruptData("not a valid RAR4/RAR5/RAR7 file".to_owned()))?;
        Ok(Self {
            path: path.to_path_buf(),
            format,
            password,
        })
    }

    /// Probes host system for external `unrar` / `rar` binaries.
    #[must_use]
    pub fn discover_external_engines() -> ExternalRarEngines {
        ExternalRarEngines::discover()
    }
}

fn worker_meta_to_archive_entry(meta: &WorkerEntryMeta) -> ArchiveEntry {
    let kind = if meta.is_dir {
        EntryKind::Directory
    } else if meta.is_symlink {
        EntryKind::Symlink {
            raw_target: meta
                .link_target
                .as_deref()
                .map_or_else(Bytes::new, |t| Bytes::copy_from_slice(t.as_bytes())),
        }
    } else if meta.is_hardlink || meta.is_file_copy {
        EntryKind::Hardlink { target_index: 0 }
    } else {
        EntryKind::File
    };
    ArchiveEntry {
        index: meta.index,
        raw_path: Bytes::copy_from_slice(&meta.raw_path),
        is_utf8_flagged: true,
        kind,
        uncompressed_size: meta.uncompressed_size,
        compressed_size: meta.compressed_size,
        mtime_unix_ns: meta.mtime_unix_sec.map(|s| i128::from(s) * 1_000_000_000),
        ctime_unix_ns: meta.ctime_unix_sec.map(|s| i128::from(s) * 1_000_000_000),
        unix_mode: meta.unix_mode,
        win_attrs: meta.win_attrs,
        checksum: meta.crc32.map(EntryChecksum::Crc32),
        method: CompressionMethod::Rar,
        is_encrypted: meta.is_encrypted,
        solid_block_id: None,
        header_offset: 0,
    }
}

impl ArchiveReader for SandboxedRarReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: self.format,
            is_solid: false,
            is_encrypted_headers: self.password.is_some(),
            has_encrypted_entries: self.password.is_some(),
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Rar],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        cancel.check_or_wait()?;
        let mut worker = WorkerClient::spawn(Some(&self.path))?;
        let entries = worker.inspect_rar_file(self.password.clone())?;
        worker.shutdown();

        let mut summary = ArchiveSummary::default();
        for meta in entries {
            cancel.check_or_wait()?;
            if meta.is_dir {
                summary.dir_count = summary.dir_count.saturating_add(1);
            } else if !meta.is_symlink && !meta.is_hardlink && !meta.is_file_copy {
                summary.file_count = summary.file_count.saturating_add(1);
            }
            summary.total_uncompressed = summary
                .total_uncompressed
                .saturating_add(meta.uncompressed_size);
            summary.total_compressed = summary
                .total_compressed
                .saturating_add(meta.compressed_size);
            summary.total_entries = summary.total_entries.saturating_add(1);
            sink(worker_meta_to_archive_entry(&meta))?;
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
        let mut worker = WorkerClient::spawn(Some(&self.path))?;
        let entries = worker.inspect_rar_file(self.password.clone())?;
        let mut meta_map: HashMap<u32, WorkerEntryMeta> = HashMap::new();
        let mut target_ids: Vec<u32> = Vec::new();
        let wanted: Option<HashSet<u32>> =
            (!indices.is_empty()).then(|| indices.iter().copied().collect());

        for meta in entries {
            let selected = wanted.as_ref().is_none_or(|s| s.contains(&meta.index));
            if !selected {
                continue;
            }
            if meta.is_dir {
                extractor.create_dir(&meta.path)?;
            } else if meta.is_symlink {
                if let Some(target) = &meta.link_target {
                    extractor.queue_symlink(&meta.path, target)?;
                }
            } else if meta.is_hardlink || meta.is_file_copy {
                if let Some(target) = &meta.link_target {
                    extractor.queue_hardlink(&meta.path, target)?;
                }
            } else {
                target_ids.push(meta.index);
                meta_map.insert(meta.index, meta);
            }
        }

        // Reuse the same jailed worker process for bounded-memory streaming extraction.
        if target_ids.is_empty() {
            worker.shutdown();
        } else {
            struct StartedRarEntry {
                index: u32,
                path: String,
                uncompressed_size: u64,
                chunk_rx: mpsc::Receiver<Result<Bytes, CoreError>>,
            }

            let password = self.password.clone();
            let stream_res: Result<(), CoreError> = std::thread::scope(|scope| {
                let (entry_tx, entry_rx) =
                    mpsc::sync_channel::<Result<StartedRarEntry, CoreError>>(1);
                let producer = scope.spawn(move || -> Result<(), CoreError> {
                    let mut active: Option<(u32, mpsc::SyncSender<Result<Bytes, CoreError>>)> =
                        None;
                    let res = worker.extract_rar_stream(
                        target_ids,
                        password,
                        |frame| -> Result<(), CoreError> {
                            cancel.check_or_wait()?;
                            match frame {
                                WorkerResponse::FileBegin {
                                    index,
                                    path,
                                    uncompressed_size,
                                } => {
                                    active = None;
                                    let (chunk_tx, chunk_rx) =
                                        mpsc::sync_channel::<Result<Bytes, CoreError>>(8);
                                    if entry_tx
                                        .send(Ok(StartedRarEntry {
                                            index,
                                            path,
                                            uncompressed_size,
                                            chunk_rx,
                                        }))
                                        .is_err()
                                    {
                                        return Err(CoreError::Cancelled);
                                    }
                                    active = Some((index, chunk_tx));
                                }
                                WorkerResponse::FileChunk { index, data } => {
                                    let Some((active_idx, chunk_tx)) = active.as_ref() else {
                                        return Err(CoreError::CorruptData(format!(
                                            "unexpected RAR FileChunk for index {index} with no active FileBegin"
                                        )));
                                    };
                                    if *active_idx != index {
                                        let msg = format!(
                                            "RAR FileChunk index mismatch: expected {active_idx}, got {index}"
                                        );
                                        let _ = chunk_tx.send(Err(CoreError::CorruptData(
                                            msg.clone(),
                                        )));
                                        active = None;
                                        return Err(CoreError::CorruptData(msg));
                                    }
                                    if chunk_tx.send(Ok(Bytes::from(data))).is_err() {
                                        active = None;
                                        return Err(CoreError::Cancelled);
                                    }
                                }
                                WorkerResponse::FileEnd { index } => {
                                    if let Some((active_idx, chunk_tx)) = active.take()
                                        && active_idx != index
                                    {
                                        let msg = format!(
                                            "RAR FileEnd index mismatch: expected {active_idx}, got {index}"
                                        );
                                        let _ = chunk_tx.send(Err(CoreError::CorruptData(
                                            msg.clone(),
                                        )));
                                        return Err(CoreError::CorruptData(msg));
                                    }
                                }
                                _ => {}
                            }
                            Ok(())
                        },
                    );
                    if let Err(ref err) = res
                        && let Some((_, chunk_tx)) = active.take()
                    {
                        let _ = chunk_tx.send(Err(CoreError::Worker(err.to_string())));
                    }
                    drop(active);
                    drop(entry_tx);
                    if res.is_ok() {
                        worker.shutdown();
                    } else {
                        drop(worker);
                    }
                    res
                });

                let mut consumer_res: Result<(), CoreError> = Ok(());
                for item in entry_rx {
                    let started = match item {
                        Ok(s) => s,
                        Err(e) => {
                            consumer_res = Err(e);
                            break;
                        }
                    };
                    progress.on_entry_start(
                        started.index,
                        &started.path,
                        started.uncompressed_size,
                    );
                    let entry = meta_map.get(&started.index).map_or_else(
                        || ArchiveEntry {
                            index: started.index,
                            raw_path: Bytes::copy_from_slice(started.path.as_bytes()),
                            is_utf8_flagged: true,
                            kind: EntryKind::File,
                            uncompressed_size: started.uncompressed_size,
                            compressed_size: 0,
                            mtime_unix_ns: None,
                            ctime_unix_ns: None,
                            unix_mode: None,
                            win_attrs: None,
                            checksum: None,
                            method: CompressionMethod::Rar,
                            is_encrypted: false,
                            solid_block_id: None,
                            header_offset: 0,
                        },
                        worker_meta_to_archive_entry,
                    );
                    let mut reader = ResultChannelReader::new(started.chunk_rx);
                    match extractor.write_file(&entry, &started.path, &mut reader, cancel) {
                        Ok(written) => {
                            progress.on_bytes_processed(written, entry.compressed_size);
                        }
                        Err(e) => {
                            consumer_res = Err(e);
                            break;
                        }
                    }
                }
                let producer_res = producer.join().map_err(|_| {
                    CoreError::Internal("RAR worker streaming thread panicked".to_owned())
                })?;
                consumer_res?;
                producer_res
            });
            stream_res?;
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
        let mut written = 0u64;
        let mut worker = WorkerClient::spawn(Some(&self.path))?;
        let res = worker.extract_rar_stream(vec![index], self.password.clone(), |frame| {
            cancel.check_or_wait()?;
            if let WorkerResponse::FileChunk { data, .. } = frame {
                let take = max_bytes.map_or(data.len(), |limit| {
                    let rem = limit.saturating_sub(written);
                    usize::try_from(rem).unwrap_or(data.len()).min(data.len())
                });
                if let Some(slice) = data.get(..take) {
                    writer
                        .write_all(slice)
                        .map_err(|e| CoreError::Io(io::Error::other(e)))?;
                    written = written.saturating_add(slice.len() as u64);
                }
                if max_bytes.is_some_and(|l| written >= l) {
                    return Err(CoreError::Cancelled);
                }
            }
            Ok(())
        });
        drop(worker);
        match res {
            Ok(()) => Ok(written),
            Err(CoreError::Cancelled) if max_bytes.is_some_and(|l| written >= l) => Ok(written),
            Err(e) => Err(e),
        }
    }
}
