//! Pure-Rust 7z reader/writer built on `sevenz-rust2` + `lzma-rust2` (AES-256 + EncryptHeaders).

use std::io::{self, Read, Seek, Write};
use std::sync::Arc;

use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, ArchiveWriter,
    CancelToken, CompressionMethod, CoreError, EntryChecksum, EntryKind, ExtractionReport,
    OperationPhase, ProgressSink, SafeEntrySink, StorageBackend, WriteEntryMeta, WriteSummary,
};
use rsrar_crypto::SecretPassword;
use sevenz_rust2::encoder_options::{AesEncoderOptions, EncoderOptions, Lzma2Options};
use sevenz_rust2::{
    ArchiveEntry as SevenZEntry, ArchiveReader as SevenZReader, ArchiveWriter as SevenZWriter,
    EncoderConfiguration, EncoderMethod, Password,
};

use crate::stream_drivers::BackendReadSeek;
use crate::tar_driver::copy_limited;

const MAX_7Z_SYMLINK_TARGET_BYTES: u64 = 4096;

const fn extract_sevenz_unix_mode(entry: &SevenZEntry) -> Option<u32> {
    if !entry.has_windows_attributes {
        return None;
    }
    let a = entry.windows_attributes;
    if (a & 0x8000) != 0 || (a >> 16) != 0 {
        Some((a >> 16) & 0xFFFF)
    } else {
        None
    }
}

fn is_sevenz_unix_symlink(entry: &SevenZEntry) -> bool {
    if entry.is_directory() {
        return false;
    }
    match extract_sevenz_unix_mode(entry) {
        Some(mode) => (mode & 0o170_000) == 0o120_000,
        None => false,
    }
}

/// Pure-Rust 7z reader backed by a positional [`StorageBackend`].
pub struct SevenZArchiveReader {
    backend: Arc<dyn StorageBackend>,
    password: Option<SecretPassword>,
}

impl std::fmt::Debug for SevenZArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SevenZArchiveReader")
            .field("len", &self.backend.len())
            .field("has_password", &self.password.is_some())
            .finish()
    }
}

impl SevenZArchiveReader {
    /// Opens a 7z archive using optional password.
    pub fn open(
        backend: Arc<dyn StorageBackend>,
        password: Option<SecretPassword>,
    ) -> Result<Self, CoreError> {
        // Validate header immediately so wrong password / corrupt header fails fast.
        let cursor = BackendReadSeek::new(Arc::clone(&backend));
        let pw = to_sevenz_pw(password.as_ref())?;
        let _ = SevenZReader::new(cursor, pw).map_err(|e| map_7z_err(&e))?;
        Ok(Self { backend, password })
    }

    fn open_inner(&self) -> Result<SevenZReader<BackendReadSeek>, CoreError> {
        let cursor = BackendReadSeek::new(Arc::clone(&self.backend));
        let pw = to_sevenz_pw(self.password.as_ref())?;
        SevenZReader::new(cursor, pw).map_err(|e| map_7z_err(&e))
    }
}

impl ArchiveReader for SevenZArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        let Ok(reader) = self.open_inner() else {
            return ArchiveFormatInfo {
                format: ArchiveFormatId::SevenZ,
                is_solid: false,
                is_encrypted_headers: self.password.is_some(),
                has_encrypted_entries: self.password.is_some(),
                is_multivolume: false,
                dictionary_size: None,
                comment: None,
                volume_count: 1,
                codecs: vec![CompressionMethod::Lzma2],
            };
        };
        let archive = reader.archive();
        let has_aes = archive_has_aes_coder(archive);
        ArchiveFormatInfo {
            format: ArchiveFormatId::SevenZ,
            is_solid: archive.is_solid,
            is_encrypted_headers: self.password.is_some(),
            has_encrypted_entries: self.password.is_some() || has_aes,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Lzma2],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let reader = self.open_inner()?;
        let has_aes = archive_has_aes_coder(reader.archive());
        let mut summary = ArchiveSummary::default();
        for (i, entry) in reader.archive().files.iter().enumerate() {
            cancel.check_or_wait()?;
            let is_dir = entry.is_directory();
            let unix_mode = extract_sevenz_unix_mode(entry);
            let is_symlink = is_sevenz_unix_symlink(entry);
            let kind = if is_dir {
                summary.dir_count = summary.dir_count.saturating_add(1);
                EntryKind::Directory
            } else if is_symlink {
                EntryKind::Symlink {
                    raw_target: Bytes::new(),
                }
            } else {
                summary.file_count = summary.file_count.saturating_add(1);
                EntryKind::File
            };
            let size = entry.size();
            let compressed = entry.compressed_size;
            let crc = entry
                .has_crc
                .then_some(EntryChecksum::Crc32(u32::try_from(entry.crc).unwrap_or(0)));
            summary.total_uncompressed = summary.total_uncompressed.saturating_add(size);
            summary.total_compressed = summary.total_compressed.saturating_add(compressed);
            summary.total_entries = summary.total_entries.saturating_add(1);

            let mtime_unix_ns = entry
                .has_last_modified_date
                .then(|| nt_time_to_unix_ns(entry.last_modified_date()))
                .flatten();
            let ctime_unix_ns = entry
                .has_creation_date
                .then(|| nt_time_to_unix_ns(entry.creation_date()))
                .flatten();

            sink(ArchiveEntry {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                raw_path: Bytes::copy_from_slice(entry.name().as_bytes()),
                is_utf8_flagged: true,
                kind,
                uncompressed_size: size,
                compressed_size: compressed,
                mtime_unix_ns,
                ctime_unix_ns,
                unix_mode,
                win_attrs: entry
                    .has_windows_attributes
                    .then_some(entry.windows_attributes),
                checksum: crc,
                method: CompressionMethod::Lzma2,
                is_encrypted: self.password.is_some() || has_aes,
                solid_block_id: if reader.archive().is_solid {
                    Some(0)
                } else {
                    None
                },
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
        let wanted: std::collections::HashSet<u32> = indices.iter().copied().collect();
        let mut reader = self.open_inner()?;
        let mut next_idx = 0u32;

        let mut err_slot: Option<CoreError> = None;
        let res = reader.for_each_entries(|entry, data_reader| {
            if let Err(e) = cancel.check_or_wait() {
                err_slot = Some(e);
                return Ok(false);
            }
            let idx = next_idx;
            next_idx = next_idx.saturating_add(1);
            if !wanted.is_empty() && !wanted.contains(&idx) {
                return Ok(true);
            }
            if entry.is_directory() {
                if let Err(e) = extractor.create_dir(entry.name()) {
                    err_slot = Some(e);
                    return Ok(false);
                }
                return Ok(true);
            }
            let unix_mode = extract_sevenz_unix_mode(entry);
            if is_sevenz_unix_symlink(entry) {
                let mut target_buf = Vec::new();
                if let Err(e) = data_reader
                    .take(MAX_7Z_SYMLINK_TARGET_BYTES + 1)
                    .read_to_end(&mut target_buf)
                {
                    err_slot = Some(if cancel.is_cancelled() {
                        CoreError::Cancelled
                    } else {
                        CoreError::Io(e)
                    });
                    return Ok(false);
                }
                if target_buf.len() as u64 > MAX_7Z_SYMLINK_TARGET_BYTES {
                    err_slot = Some(CoreError::CorruptData(
                        "7z symlink target exceeds 4096 bytes".to_owned(),
                    ));
                    return Ok(false);
                }
                let target = String::from_utf8_lossy(&target_buf).into_owned();
                if let Err(e) = extractor.queue_symlink(entry.name(), &target) {
                    err_slot = Some(e);
                    return Ok(false);
                }
                return Ok(true);
            }
            let mtime_unix_ns = entry
                .has_last_modified_date
                .then(|| nt_time_to_unix_ns(entry.last_modified_date()))
                .flatten();
            let ctime_unix_ns = entry
                .has_creation_date
                .then(|| nt_time_to_unix_ns(entry.creation_date()))
                .flatten();
            let meta = ArchiveEntry {
                index: idx,
                raw_path: Bytes::copy_from_slice(entry.name().as_bytes()),
                is_utf8_flagged: true,
                kind: EntryKind::File,
                uncompressed_size: entry.size(),
                compressed_size: entry.compressed_size,
                mtime_unix_ns,
                ctime_unix_ns,
                unix_mode,
                win_attrs: entry
                    .has_windows_attributes
                    .then_some(entry.windows_attributes),
                checksum: entry
                    .has_crc
                    .then_some(EntryChecksum::Crc32(u32::try_from(entry.crc).unwrap_or(0))),
                method: CompressionMethod::Lzma2,
                is_encrypted: self.password.is_some(),
                solid_block_id: None,
                header_offset: 0,
            };
            progress.on_entry_start(idx, entry.name(), entry.size());
            match extractor.write_file(&meta, entry.name(), data_reader, cancel) {
                Ok(written) => {
                    progress.on_bytes_processed(written, entry.compressed_size);
                    Ok(true)
                }
                Err(e) => {
                    err_slot = Some(e);
                    Ok(false)
                }
            }
        });
        if let Some(e) = err_slot {
            return Err(e);
        }
        res.map_err(|e| {
            if cancel.is_cancelled() {
                CoreError::Cancelled
            } else {
                map_7z_err(&e)
            }
        })?;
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
        let mut reader = self.open_inner()?;
        if (index as usize) >= reader.archive().files.len() {
            return Err(CoreError::NotFound(format!("7z entry {index}")));
        }

        let mut next_idx = 0u32;
        let mut copied = 0u64;
        let mut err_slot: Option<CoreError> = None;
        let res = reader.for_each_entries(|_entry, data_reader| {
            let idx = next_idx;
            next_idx = next_idx.saturating_add(1);
            if idx == index {
                match copy_limited(data_reader, writer, max_bytes, cancel) {
                    Ok(n) => {
                        copied = n;
                        Ok(false)
                    }
                    Err(e) => {
                        err_slot = Some(e);
                        Ok(false)
                    }
                }
            } else {
                Ok(true)
            }
        });
        if let Some(e) = err_slot {
            return Err(e);
        }
        res.map_err(|e| {
            if cancel.is_cancelled() {
                CoreError::Cancelled
            } else {
                map_7z_err(&e)
            }
        })?;
        Ok(copied)
    }
}

fn build_sevenz_content_methods(
    level: u32,
    force_store: bool,
    password: Option<&SecretPassword>,
) -> Result<Vec<EncoderConfiguration>, CoreError> {
    let mut methods = Vec::new();
    if let Some(pw) = password {
        let pw_str = std::str::from_utf8(pw.as_bytes())
            .map_err(|_| CoreError::InvalidArgument("password must be UTF-8".to_owned()))?;
        let aes_opts = AesEncoderOptions::new(Password::from(pw_str));
        methods.push(
            EncoderConfiguration::new(EncoderMethod::AES256_SHA256)
                .with_options(EncoderOptions::Aes(aes_opts)),
        );
    }
    if force_store || level == 0 {
        methods.push(EncoderConfiguration::new(EncoderMethod::COPY));
    } else {
        let opts = Lzma2Options::from_level(level);
        methods.push(
            EncoderConfiguration::new(EncoderMethod::LZMA2)
                .with_options(EncoderOptions::Lzma2(opts)),
        );
    }
    Ok(methods)
}

/// Pure-Rust 7z archive writer (`LZMA2`, `Copy`, `BZip2`, `Deflate`, `LZ4`, optional `AES-256`).
pub struct SevenZArchiveWriter<W: Write + Seek + Send> {
    writer: SevenZWriter<W>,
    summary: WriteSummary,
    level: u32,
    password: Option<SecretPassword>,
    current_store_mode: bool,
}

impl<W: Write + Seek + Send> std::fmt::Debug for SevenZArchiveWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SevenZArchiveWriter")
            .field("summary", &self.summary)
            .finish_non_exhaustive()
    }
}

impl<W: Write + Seek + Send> SevenZArchiveWriter<W> {
    /// Creates a new 7z archive writer with optional AES-256 encryption and encrypted headers.
    pub fn new(
        inner: W,
        level: Option<u8>,
        password: Option<&SecretPassword>,
        encrypt_headers: bool,
    ) -> Result<Self, CoreError> {
        let mut writer = SevenZWriter::new(inner).map_err(|e| map_7z_err(&e))?;
        let lv = u32::from(level.unwrap_or(6).min(9));
        let store_mode = lv == 0;
        let methods = build_sevenz_content_methods(lv, store_mode, password)?;
        if password.is_some() {
            writer.set_encrypt_header(encrypt_headers);
        }
        writer.set_content_methods(methods);
        Ok(Self {
            writer,
            summary: WriteSummary::default(),
            level: lv,
            password: password.cloned(),
            current_store_mode: store_mode,
        })
    }

    fn apply_store_mode(&mut self, want_store: bool) -> Result<(), CoreError> {
        let effective = want_store || self.level == 0;
        if effective != self.current_store_mode {
            let methods =
                build_sevenz_content_methods(self.level, effective, self.password.as_ref())?;
            self.writer.set_content_methods(methods);
            self.current_store_mode = effective;
        }
        Ok(())
    }
}

impl<W: Write + Seek + Send + 'static> ArchiveWriter for SevenZArchiveWriter<W> {
    fn add_entry(
        &mut self,
        meta: WriteEntryMeta,
        source: &mut dyn Read,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), CoreError> {
        cancel.check_or_wait()?;
        let clean = meta.archive_path.trim_start_matches(['/', '\\']).to_owned();
        if meta.is_dir {
            let mut dir_entry = SevenZEntry::new_directory(&clean);
            if let Some(sec) = meta.mtime_unix_sec
                && let Some(ft) = unix_secs_to_nt_time(sec)
            {
                dir_entry.last_modified_date = ft;
                dir_entry.has_last_modified_date = true;
                dir_entry.creation_date = ft;
                dir_entry.has_creation_date = true;
            }
            self.writer
                .push_archive_entry(dir_entry, None::<io::Empty>)
                .map_err(|e| {
                    if cancel.is_cancelled() {
                        CoreError::Cancelled
                    } else {
                        map_7z_err(&e)
                    }
                })?;
            self.summary.dirs_written = self.summary.dirs_written.saturating_add(1);
        } else if let Some(target) = &meta.symlink_target {
            self.apply_store_mode(meta.force_store)?;
            let mut link_entry = SevenZEntry::new_file(&clean);
            if let Some(sec) = meta.mtime_unix_sec
                && let Some(ft) = unix_secs_to_nt_time(sec)
            {
                link_entry.last_modified_date = ft;
                link_entry.has_last_modified_date = true;
                link_entry.creation_date = ft;
                link_entry.has_creation_date = true;
            }
            link_entry.has_windows_attributes = true;
            link_entry.windows_attributes = 0x400 | 0x8000 | (0o120_777u32 << 16);
            let mut cursor = io::Cursor::new(target.as_bytes());
            self.writer
                .push_archive_entry(link_entry, Some(&mut cursor))
                .map_err(|e| {
                    if cancel.is_cancelled() {
                        CoreError::Cancelled
                    } else {
                        map_7z_err(&e)
                    }
                })?;
        } else {
            self.apply_store_mode(meta.force_store)?;
            let mut file_entry = SevenZEntry::new_file(&clean);
            if let Some(sec) = meta.mtime_unix_sec
                && let Some(ft) = unix_secs_to_nt_time(sec)
            {
                file_entry.last_modified_date = ft;
                file_entry.has_last_modified_date = true;
                file_entry.creation_date = ft;
                file_entry.has_creation_date = true;
            }
            if let Some(mode) = meta.unix_mode {
                file_entry.has_windows_attributes = true;
                file_entry.windows_attributes = 0x20 | 0x8000 | ((mode & 0xFFFF) << 16);
            }
            progress.on_entry_start(
                self.summary.files_written,
                &clean,
                meta.size_hint.unwrap_or(0),
            );
            let mut counted = CountingRead {
                inner: source,
                bytes: 0,
                cancel,
            };
            self.writer
                .push_archive_entry(file_entry, Some(&mut counted))
                .map_err(|e| {
                    if cancel.is_cancelled() {
                        CoreError::Cancelled
                    } else {
                        map_7z_err(&e)
                    }
                })?;
            progress.on_bytes_processed(counted.bytes, counted.bytes);
            self.summary.files_written = self.summary.files_written.saturating_add(1);
            self.summary.bytes_input = self.summary.bytes_input.saturating_add(counted.bytes);
        }
        Ok(())
    }

    fn finish(self: Box<Self>, cancel: &CancelToken) -> Result<WriteSummary, CoreError> {
        cancel.check_or_wait()?;
        let mut inner = self.writer.finish()?;
        let mut out = self.summary;
        out.bytes_output = inner.stream_position().unwrap_or(0);
        inner.flush()?;
        Ok(out)
    }
}

struct CountingRead<'a> {
    inner: &'a mut dyn Read,
    bytes: u64,
    cancel: &'a CancelToken,
}

impl Read for CountingRead<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.cancel
            .check_or_wait()
            .map_err(|e| io::Error::new(io::ErrorKind::Interrupted, e))?;
        let n = self.inner.read(buf)?;
        self.bytes = self.bytes.saturating_add(n as u64);
        Ok(n)
    }
}

fn archive_has_aes_coder(archive: &sevenz_rust2::Archive) -> bool {
    archive.blocks.iter().any(|block| {
        block
            .coders
            .iter()
            .any(|coder| coder.encoder_method_id() == EncoderMethod::ID_AES256_SHA256)
    })
}

fn to_sevenz_pw(pw: Option<&SecretPassword>) -> Result<Password, CoreError> {
    match pw {
        Some(p) if !p.as_bytes().is_empty() => {
            let s = std::str::from_utf8(p.as_bytes())
                .map_err(|_| CoreError::InvalidArgument("password must be UTF-8".to_owned()))?;
            Ok(Password::from(s))
        }
        _ => Ok(Password::empty()),
    }
}

fn nt_time_to_unix_ns(nt: sevenz_rust2::NtTime) -> Option<i128> {
    crate::windows_filetime_to_unix_ns(u64::from(nt))
}

const NT_UNIX_EPOCH_100NS: u64 = 116_444_736_000_000_000;

fn unix_secs_to_nt_time(secs: i64) -> Option<sevenz_rust2::NtTime> {
    let ft_i128 = i128::from(secs)
        .checked_mul(10_000_000)?
        .checked_add(i128::from(NT_UNIX_EPOCH_100NS))?;
    let ft = u64::try_from(ft_i128).ok()?;
    Some(sevenz_rust2::NtTime::new(ft))
}

fn map_7z_err(err: &sevenz_rust2::Error) -> CoreError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("decrypt") || lower.contains("encrypted") {
        CoreError::AuthFailed(msg)
    } else if lower.contains("io") {
        CoreError::Io(io::Error::other(msg))
    } else {
        CoreError::CorruptData(msg)
    }
}
