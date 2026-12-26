//! Hybrid RAR driver: safe `winnow`-style signature inspector + sandboxed `rsrar-worker`
//! bridge (strictly Read-Only inside `rsrar`) + external `rar` command discovery.

use std::io::Write;
use std::path::{Path, PathBuf};

use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CompressionMethod, CoreError, EntryChecksum, EntryKind, ExtractionReport, OperationPhase,
    ProgressSink, SafeEntrySink,
};
use rsrar_worker_sandbox::{
    ExternalRarEngines, WorkerClient, WorkerRequest, WorkerResponse, read_frame, write_frame,
};
use winnow::Parser;
use winnow::token::literal;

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
        let n = f.read(&mut head)?;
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
            let kind = if meta.is_dir {
                summary.dir_count = summary.dir_count.saturating_add(1);
                EntryKind::Directory
            } else {
                summary.file_count = summary.file_count.saturating_add(1);
                EntryKind::File
            };
            summary.total_uncompressed = summary
                .total_uncompressed
                .saturating_add(meta.uncompressed_size);
            summary.total_compressed = summary
                .total_compressed
                .saturating_add(meta.compressed_size);
            summary.total_entries = summary.total_entries.saturating_add(1);

            sink(ArchiveEntry {
                index: meta.index,
                raw_path: Bytes::from(meta.raw_path),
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
        let mut worker = WorkerClient::spawn(Some(&self.path))?;
        let mut child_out = std::process::Command::new("true");
        let _ = &mut child_out;

        // Re-use direct worker IPC via helper
        let entries = worker.inspect_rar_file(self.password.clone())?;
        let target_ids: Vec<u32> = entries
            .iter()
            .filter(|e| indices.is_empty() || indices.contains(&e.index))
            .map(|e| e.index)
            .collect();

        for meta in entries {
            if meta.is_dir && (indices.is_empty() || indices.contains(&meta.index)) {
                extractor.create_dir(&meta.path)?;
            }
        }
        drop(worker);

        // Stream file bytes from a sandboxed worker straight through `SafeEntrySink`.
        extract_via_worker_pipe(
            &self.path,
            &target_ids,
            self.password.as_deref(),
            extractor,
            progress,
            cancel,
        )?;
        extractor.finalize_links()
    }

    fn read_entry_stream(
        &self,
        index: u32,
        writer: &mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError> {
        #[cfg(target_os = "windows")]
        use std::os::windows::process::CommandExt;

        let mut written = 0u64;
        let bin = locate_worker_exe()?;
        let mut cmd = std::process::Command::new(bin);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = cmd
            .arg("--archive")
            .arg(&self.path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| CoreError::Worker(format!("spawn rsrar-worker: {e}")))?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| CoreError::Worker("missing stdin".to_owned()))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::Worker("missing stdout".to_owned()))?;

        write_frame(
            &mut stdin,
            &WorkerRequest::ExtractRarBytes {
                archive_bytes: Vec::new(),
                indices: vec![index],
                password: self.password.clone(),
            },
        )?;

        while let Some(frame) = read_frame::<_, WorkerResponse>(&mut stdout)? {
            cancel.check_or_wait()?;
            match frame {
                WorkerResponse::FileChunk { data, .. } => {
                    let take = max_bytes.map_or(data.len(), |limit| {
                        let rem = limit.saturating_sub(written);
                        usize::try_from(rem).unwrap_or(data.len()).min(data.len())
                    });
                    if let Some(slice) = data.get(..take) {
                        writer.write_all(slice)?;
                        written = written.saturating_add(slice.len() as u64);
                    }
                    if max_bytes.is_some_and(|l| written >= l) {
                        break;
                    }
                }
                WorkerResponse::Completed { .. } | WorkerResponse::FileEnd { .. } => break,
                WorkerResponse::Error { message } => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CoreError::CorruptData(message));
                }
                _ => {}
            }
        }
        let _ = write_frame(&mut stdin, &WorkerRequest::Shutdown);
        let _ = child.wait();
        Ok(written)
    }
}

fn extract_via_worker_pipe(
    path: &Path,
    indices: &[u32],
    password: Option<&str>,
    extractor: &dyn SafeEntrySink,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), CoreError> {
    #[cfg(target_os = "windows")]
    use std::os::windows::process::CommandExt;

    let bin = locate_worker_exe()?;
    let mut cmd = std::process::Command::new(bin);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd
        .arg("--archive")
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| CoreError::Worker(format!("spawn rsrar-worker: {e}")))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| CoreError::Worker("missing stdin".to_owned()))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| CoreError::Worker("missing stdout".to_owned()))?;

    write_frame(
        &mut stdin,
        &WorkerRequest::ExtractRarBytes {
            archive_bytes: Vec::new(),
            indices: indices.to_vec(),
            password: password.map(str::to_owned),
        },
    )?;

    let mut current: Option<(u32, String, u64, Vec<u8>)> = None;
    while let Some(frame) = read_frame::<_, WorkerResponse>(&mut stdout)? {
        cancel.check_or_wait()?;
        match frame {
            WorkerResponse::FileBegin {
                index,
                path,
                uncompressed_size,
            } => {
                progress.on_entry_start(index, &path, uncompressed_size);
                current = Some((index, path, uncompressed_size, Vec::new()));
            }
            WorkerResponse::FileChunk { data, .. } => {
                if let Some((_, _, _, ref mut buf)) = current {
                    buf.extend_from_slice(&data);
                }
            }
            WorkerResponse::FileEnd { .. } => {
                if let Some((index, name, uncompressed_size, buf)) = current.take() {
                    let entry = ArchiveEntry {
                        index,
                        raw_path: Bytes::copy_from_slice(name.as_bytes()),
                        is_utf8_flagged: true,
                        kind: EntryKind::File,
                        uncompressed_size,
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
                    };
                    let written = extractor.write_file(&entry, &name, &mut &buf[..], cancel)?;
                    progress.on_bytes_processed(written, 0);
                }
            }
            WorkerResponse::Completed { .. } => break,
            WorkerResponse::Error { message } => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CoreError::CorruptData(message));
            }
            _ => {}
        }
    }
    let _ = write_frame(&mut stdin, &WorkerRequest::Shutdown);
    let _ = child.wait();
    Ok(())
}

fn locate_worker_exe() -> Result<PathBuf, CoreError> {
    let name = if cfg!(windows) {
        "rsrar-worker.exe"
    } else {
        "rsrar-worker"
    };
    if let Ok(cur) = std::env::current_exe()
        && let Some(dir) = cur.parent()
    {
        let sibling = dir.join(name);
        if sibling.is_file() {
            return Ok(sibling);
        }
        if let Some(parent) = dir.parent() {
            let up = parent.join(name);
            if up.is_file() {
                return Ok(up);
            }
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(CoreError::Worker(format!("{name} binary not found")))
}
