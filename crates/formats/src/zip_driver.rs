//! Pure-Rust parallel ZIP reader (with overlapping-extent bomb check + `zlib-rs` SIMD +
//! method-93 Zstd via `mzstd`/`ruzstd`) and compatible ZIP writer (`zip 9.10.1`, WinZip AE-2).

use std::io::{Read, Seek, Write};
use std::sync::Arc;

use bytes::Bytes;
use rayon::prelude::*;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, ArchiveWriter,
    CancelToken, CompressionMethod, CoreError, EntryChecksum, EntryKind, ExtractionReport,
    OperationPhase, ProgressSink, SafeEntrySink, StorageBackend, WriteEntryMeta, WriteSummary,
};
use rsrar_crypto::SecretPassword;
use rsrar_security::ExtentOverlapDetector;
use zip::write::SimpleFileOptions;

use crate::stream_drivers::adapters::SubSliceReadSeek;
use crate::stream_drivers::{BackendReadSeek, open_zstd_decoder};
use crate::tar_driver::copy_limited;

const MAX_SYMLINK_TARGET_BYTES: u64 = 4096;

/// Parallel ZIP archive reader backed by a positional [`StorageBackend`].
pub struct ZipArchiveReader {
    backend: Arc<dyn StorageBackend>,
    password: Option<SecretPassword>,
}

impl std::fmt::Debug for ZipArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZipArchiveReader")
            .field("len", &self.backend.len())
            .field("has_password", &self.password.is_some())
            .finish()
    }
}

impl ZipArchiveReader {
    /// Opens and validates a ZIP archive, running overlapping-extent zip-bomb detection.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`] if overlapping payloads (`zbsm.zip`) are detected,
    /// or [`CoreError::CorruptData`] if the Central Directory is invalid.
    pub fn open(
        backend: Arc<dyn StorageBackend>,
        password: Option<SecretPassword>,
    ) -> Result<Self, CoreError> {
        let cursor = BackendReadSeek::new(Arc::clone(&backend));
        let mut archive = zip::ZipArchive::new(cursor).map_err(map_zip_err)?;
        let mut detector = ExtentOverlapDetector::new();
        for i in 0..archive.len() {
            if let Ok(entry) = archive.by_index_raw(i) {
                let len = entry.compressed_size();
                if !entry.is_dir()
                    && len > 0
                    && let Some(start) = entry.data_start()
                {
                    detector.record(start, len);
                }
            }
        }
        detector.validate()?;
        Ok(Self { backend, password })
    }

    fn open_zip(&self) -> Result<zip::ZipArchive<BackendReadSeek>, CoreError> {
        zip::ZipArchive::new(BackendReadSeek::new(Arc::clone(&self.backend))).map_err(map_zip_err)
    }

    fn extract_single_with_archive(
        &self,
        archive: &mut zip::ZipArchive<BackendReadSeek>,
        index: usize,
        extractor: &dyn SafeEntrySink,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), CoreError> {
        cancel.check_or_wait()?;
        let pw_bytes = self.password.as_ref().map(SecretPassword::as_bytes);

        // Read metadata first via raw handle (works for encrypted & method-93 Zstd too).
        let (
            raw_name,
            is_dir,
            is_symlink,
            uncompressed,
            compressed,
            crc,
            mode,
            ext_attrs,
            method_u16,
            encrypted,
            data_start,
            is_utf8,
            mtime_unix_ns,
            ctime_unix_ns,
        ) = {
            let raw = archive.by_index_raw(index).map_err(map_zip_err)?;
            let name = raw.name_raw().to_vec();
            let method = compression_to_u16(raw.compression());
            let utf8 = is_utf8_raw_zip(&raw);
            let (mt, ct) = extract_zip_timestamps(&raw);
            (
                name,
                raw.is_dir(),
                raw.is_symlink(),
                raw.size(),
                raw.compressed_size(),
                raw.crc32(),
                raw.unix_mode(),
                raw.external_attributes(),
                method,
                raw.encrypted(),
                raw.data_start(),
                utf8,
                mt,
                ct,
            )
        };
        let decoded = String::from_utf8_lossy(&raw_name).into_owned();

        if is_dir {
            return extractor.create_dir(&decoded);
        }

        if is_symlink {
            let mut target_buf = Vec::new();
            let mut file = open_zip_entry(archive, index, pw_bytes)?;
            (&mut file)
                .take(MAX_SYMLINK_TARGET_BYTES + 1)
                .read_to_end(&mut target_buf)?;
            if target_buf.len() as u64 > MAX_SYMLINK_TARGET_BYTES {
                return Err(CoreError::CorruptData(
                    "ZIP symlink target exceeds 4096 bytes".to_owned(),
                ));
            }
            let target = String::from_utf8_lossy(&target_buf).into_owned();
            return extractor.queue_symlink(&decoded, &target);
        }

        let entry = ArchiveEntry {
            index: u32::try_from(index).unwrap_or(u32::MAX),
            raw_path: Bytes::from(raw_name),
            is_utf8_flagged: is_utf8,
            kind: EntryKind::File,
            uncompressed_size: uncompressed,
            compressed_size: compressed,
            mtime_unix_ns,
            ctime_unix_ns,
            unix_mode: mode,
            win_attrs: Some(ext_attrs),
            // WinZip AE-2 stores header crc32 = 0 and authenticates via HMAC-SHA1 inside `zip::ZipFile`.
            checksum: (!encrypted || crc != 0).then_some(EntryChecksum::Crc32(crc)),
            method: CompressionMethod::from_u16(method_u16),
            is_encrypted: encrypted,
            solid_block_id: None,
            header_offset: data_start.unwrap_or(0),
        };
        progress.on_entry_start(entry.index, &decoded, uncompressed);

        let written = if method_u16 == CompressionMethod::Zstd as u16 && !encrypted {
            let start = data_start.ok_or_else(|| {
                CoreError::CorruptData("ZIP Zstd entry missing payload offset".to_owned())
            })?;
            let sub = SubSliceReadSeek::new(Arc::clone(&self.backend), start, compressed);
            let mut dec = open_zstd_decoder(sub)?;
            extractor.write_file(&entry, &decoded, &mut dec, cancel)?
        } else {
            let mut file = open_zip_entry(archive, index, pw_bytes)?;
            extractor.write_file(&entry, &decoded, &mut file, cancel)?
        };
        progress.on_bytes_processed(written, compressed);
        Ok(())
    }
}

impl ArchiveReader for ZipArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        let Ok(mut archive) = self.open_zip() else {
            return ArchiveFormatInfo {
                format: ArchiveFormatId::Zip,
                is_solid: false,
                is_encrypted_headers: false,
                has_encrypted_entries: false,
                is_multivolume: false,
                dictionary_size: None,
                comment: None,
                volume_count: 1,
                codecs: vec![CompressionMethod::Deflate],
            };
        };
        let comment = {
            let c = archive.comment();
            if c.is_empty() {
                None
            } else {
                Some(String::from_utf8_lossy(c).into_owned())
            }
        };
        let mut has_encrypted = false;
        let mut codecs = Vec::new();
        for i in 0..archive.len() {
            if let Ok(entry) = archive.by_index_raw(i) {
                has_encrypted |= entry.encrypted();
                let m = CompressionMethod::from_u16(compression_to_u16(entry.compression()));
                if !codecs.contains(&m) {
                    codecs.push(m);
                }
            }
        }
        ArchiveFormatInfo {
            format: ArchiveFormatId::Zip,
            is_solid: false,
            is_encrypted_headers: false,
            has_encrypted_entries: has_encrypted,
            is_multivolume: false,
            dictionary_size: None,
            comment,
            volume_count: 1,
            codecs,
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let mut archive = self.open_zip()?;
        let mut summary = ArchiveSummary::default();
        for i in 0..archive.len() {
            cancel.check_or_wait()?;
            let entry = archive.by_index_raw(i).map_err(map_zip_err)?;
            let raw_path = entry.name_raw().to_vec();
            let is_dir = entry.is_dir();
            let is_symlink = entry.is_symlink();
            let uncompressed = entry.size();
            let compressed = entry.compressed_size();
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
            let (mtime_unix_ns, ctime_unix_ns) = extract_zip_timestamps(&entry);

            summary.total_uncompressed = summary.total_uncompressed.saturating_add(uncompressed);
            summary.total_compressed = summary.total_compressed.saturating_add(compressed);
            summary.total_entries = summary.total_entries.saturating_add(1);

            sink(ArchiveEntry {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                raw_path: Bytes::from(raw_path),
                is_utf8_flagged: is_utf8_raw_zip(&entry),
                kind,
                uncompressed_size: uncompressed,
                compressed_size: compressed,
                mtime_unix_ns,
                ctime_unix_ns,
                unix_mode: entry.unix_mode(),
                win_attrs: Some(entry.external_attributes()),
                checksum: Some(EntryChecksum::Crc32(entry.crc32())),
                method: CompressionMethod::from_u16(compression_to_u16(entry.compression())),
                is_encrypted: entry.encrypted(),
                solid_block_id: None,
                header_offset: entry.data_start().unwrap_or(0),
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
        let mut archive = self.open_zip()?;
        let mut jobs: Vec<(u64, usize, bool)> = Vec::new();
        for i in 0..archive.len() {
            let idx_u32 = u32::try_from(i).unwrap_or(u32::MAX);
            if !wanted.is_empty() && !wanted.contains(&idx_u32) {
                continue;
            }
            let raw = archive.by_index_raw(i).map_err(map_zip_err)?;
            jobs.push((raw.data_start().unwrap_or(0), i, raw.is_dir()));
        }

        // Sort physically by data offset to avoid random disk thrashing.
        jobs.sort_unstable_by_key(|&(off, _, _)| off);

        // Create directories sequentially first, reusing the open `ZipArchive`.
        let mut files = Vec::new();
        for (_, idx, is_dir) in jobs {
            if is_dir {
                self.extract_single_with_archive(&mut archive, idx, extractor, progress, cancel)?;
            } else {
                files.push(idx);
            }
        }
        drop(archive);

        // Extract regular files in parallel, opening Central Directory once per Rayon chunk.
        let chunk_size = (files.len() / rayon::current_num_threads().max(1)).max(64);
        files.par_chunks(chunk_size).try_for_each(|chunk| {
            let mut worker_archive = self.open_zip()?;
            for &idx in chunk {
                self.extract_single_with_archive(
                    &mut worker_archive,
                    idx,
                    extractor,
                    progress,
                    cancel,
                )?;
            }
            Ok::<(), CoreError>(())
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
        let mut archive = self.open_zip()?;
        let idx = index as usize;
        let pw_bytes = self.password.as_ref().map(SecretPassword::as_bytes);
        let (method_u16, encrypted, data_start, compressed) = {
            let raw = archive.by_index_raw(idx).map_err(map_zip_err)?;
            (
                compression_to_u16(raw.compression()),
                raw.encrypted(),
                raw.data_start(),
                raw.compressed_size(),
            )
        };
        if method_u16 == CompressionMethod::Zstd as u16 && !encrypted {
            let start = data_start.ok_or_else(|| {
                CoreError::CorruptData("ZIP Zstd entry missing payload offset".to_owned())
            })?;
            let sub = SubSliceReadSeek::new(Arc::clone(&self.backend), start, compressed);
            let mut dec = open_zstd_decoder(sub)?;
            copy_limited(&mut dec, writer, max_bytes, cancel)
        } else {
            let mut file = open_zip_entry(&mut archive, idx, pw_bytes)?;
            copy_limited(&mut file, writer, max_bytes, cancel)
        }
    }
}

/// ZIP writer supporting Store, Deflate, BZip2, XZ, and WinZip AE-2 AES-256 encryption.
pub struct ZipArchiveWriter<W: Write + Seek + Send> {
    writer: zip::ZipWriter<W>,
    default_method: zip::CompressionMethod,
    level: Option<i64>,
    password: Option<SecretPassword>,
    summary: WriteSummary,
}

impl<W: Write + Seek + Send> std::fmt::Debug for ZipArchiveWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZipArchiveWriter")
            .field("method", &self.default_method)
            .field("summary", &self.summary)
            .finish_non_exhaustive()
    }
}

impl<W: Write + Seek + Send> ZipArchiveWriter<W> {
    /// Creates a new ZIP writer.
    pub fn new(
        inner: W,
        method: Option<CompressionMethod>,
        level: Option<u8>,
        password: Option<SecretPassword>,
    ) -> Self {
        let zip_method = match method.unwrap_or(CompressionMethod::Deflate) {
            CompressionMethod::Store => zip::CompressionMethod::Stored,
            CompressionMethod::Bzip2 => zip::CompressionMethod::Bzip2,
            CompressionMethod::Lzma | CompressionMethod::Lzma2 => zip::CompressionMethod::Xz,
            _ => zip::CompressionMethod::Deflated,
        };
        Self {
            writer: zip::ZipWriter::new(inner),
            default_method: zip_method,
            level: level.map(i64::from),
            password,
            summary: WriteSummary::default(),
        }
    }
}

impl<W: Write + Seek + Send + 'static> ArchiveWriter for ZipArchiveWriter<W> {
    fn add_entry(
        &mut self,
        meta: WriteEntryMeta,
        source: &mut dyn Read,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), CoreError> {
        cancel.check_or_wait()?;
        let clean = meta.archive_path.trim_start_matches(['/', '\\']);
        let method = if meta.force_store {
            self.summary.stored_by_smart_compress =
                self.summary.stored_by_smart_compress.saturating_add(1);
            zip::CompressionMethod::Stored
        } else {
            self.default_method
        };

        let mut opts = SimpleFileOptions::default()
            .compression_method(method)
            .large_file(meta.size_hint.unwrap_or(0) >= 0xFFFF_FFFF);
        if !meta.force_store
            && let Some(lv) = self.level
        {
            opts = opts.compression_level(Some(lv));
        }
        if let Some(mode) = meta.unix_mode {
            opts = opts.unix_permissions(mode);
        }
        if let Some(mtime_sec) = meta.mtime_unix_sec
            && let Some(dt) = unix_sec_to_zip_datetime(mtime_sec)
        {
            opts = opts.last_modified_time(dt);
        }
        let pw_string = self
            .password
            .as_ref()
            .map(|pw| String::from_utf8_lossy(pw.as_bytes()).into_owned());
        if let Some(pw) = pw_string.as_deref() {
            opts = opts.with_aes_encryption(zip::AesMode::Aes256, pw);
        }

        if meta.is_dir {
            let dir_name = if clean.ends_with('/') {
                clean.to_owned()
            } else {
                format!("{clean}/")
            };
            self.writer
                .add_directory(dir_name, opts)
                .map_err(map_zip_err)?;
            self.summary.dirs_written = self.summary.dirs_written.saturating_add(1);
        } else if let Some(target) = &meta.symlink_target {
            self.writer
                .add_symlink(clean, target, opts)
                .map_err(map_zip_err)?;
        } else {
            progress.on_entry_start(
                self.summary.files_written,
                clean,
                meta.size_hint.unwrap_or(0),
            );
            self.writer.start_file(clean, opts).map_err(map_zip_err)?;
            let copied = copy_limited(source, &mut self.writer, None, cancel)?;
            progress.on_bytes_processed(copied, copied);
            self.summary.files_written = self.summary.files_written.saturating_add(1);
            self.summary.bytes_input = self.summary.bytes_input.saturating_add(copied);
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>, cancel: &CancelToken) -> Result<WriteSummary, CoreError> {
        cancel.check_or_wait()?;
        let mut inner = self.writer.finish().map_err(map_zip_err)?;
        self.summary.bytes_output = inner.stream_position().unwrap_or(0);
        inner.flush()?;
        Ok(self.summary)
    }
}

fn open_zip_entry<'a, R: Read + Seek>(
    archive: &'a mut zip::ZipArchive<R>,
    index: usize,
    password: Option<&[u8]>,
) -> Result<zip::read::ZipFile<'a, R>, CoreError> {
    if let Some(pw) = password {
        archive.by_index_decrypt(index, pw).map_err(map_zip_err)
    } else {
        archive.by_index(index).map_err(map_zip_err)
    }
}

fn is_utf8_raw_zip(entry: &zip::read::ZipFile<'_, BackendReadSeek>) -> bool {
    std::str::from_utf8(entry.name_raw()).is_ok()
}

fn unix_sec_to_zip_datetime(secs: i64) -> Option<zip::DateTime> {
    if secs < 315_532_800 {
        // Clamp pre-1980 timestamps to DOS epoch floor.
        return zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).ok();
    }
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = u8::try_from(sod / 3600).ok()?;
    let min = u8::try_from((sod % 3600) / 60).ok()?;
    let sec = u8::try_from(sod % 60).ok()?;
    let (year, month, day) = civil_from_days(days);
    let y = u16::try_from(year.clamp(1980, 2107)).ok()?;
    zip::DateTime::from_date_and_time(y, month, day, hour, min, sec).ok()
}

/// Howard Hinnant's days-since-1970-01-01 to civil `(year, month, day)` conversion.
fn civil_from_days(z: i64) -> (i64, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097).cast_unsigned();
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe.cast_signed() + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        y + i64::from(m <= 2),
        u8::try_from(m).unwrap_or(1),
        u8::try_from(d).unwrap_or(1),
    )
}

fn compression_to_u16(m: zip::CompressionMethod) -> u16 {
    match m {
        zip::CompressionMethod::Stored => CompressionMethod::Store as u16,
        zip::CompressionMethod::Deflated => CompressionMethod::Deflate as u16,
        zip::CompressionMethod::Deflate64 => CompressionMethod::Deflate64 as u16,
        zip::CompressionMethod::Bzip2 => CompressionMethod::Bzip2 as u16,
        zip::CompressionMethod::Lzma => CompressionMethod::Lzma as u16,
        zip::CompressionMethod::Xz => CompressionMethod::Lzma2 as u16,
        zip::CompressionMethod::Ppmd => CompressionMethod::Ppmd as u16,
        zip::CompressionMethod::ZSTD => CompressionMethod::Zstd as u16,
        _ => CompressionMethod::Unknown as u16,
    }
}

fn map_zip_err(err: zip::result::ZipError) -> CoreError {
    match err {
        zip::result::ZipError::Io(e) => CoreError::Io(e),
        zip::result::ZipError::InvalidPassword => {
            CoreError::AuthFailed("invalid ZIP password".to_owned())
        }
        zip::result::ZipError::UnsupportedArchive(msg) => {
            if msg.to_ascii_lowercase().contains("password") {
                CoreError::PasswordRequired
            } else {
                CoreError::Unsupported(msg.to_owned())
            }
        }
        zip::result::ZipError::FileNotFound => {
            CoreError::NotFound("ZIP entry not found".to_owned())
        }
        other => CoreError::CorruptData(other.to_string()),
    }
}

fn extract_zip_timestamps(
    entry: &zip::read::ZipFile<'_, BackendReadSeek>,
) -> (Option<i128>, Option<i128>) {
    let mut mtime_ns = None;
    let mut ctime_ns = None;
    for field in entry.extra_data_fields() {
        match field {
            zip::extra_fields::ExtraField::Ntfs(ntfs) => {
                if mtime_ns.is_none() && ntfs.mtime() > 0 {
                    mtime_ns = crate::windows_filetime_to_unix_ns(ntfs.mtime());
                }
                if ctime_ns.is_none() && ntfs.ctime() > 0 {
                    ctime_ns = crate::windows_filetime_to_unix_ns(ntfs.ctime());
                }
            }
            zip::extra_fields::ExtraField::ExtendedTimestamp(ext) => {
                if mtime_ns.is_none()
                    && let Some(s) = ext.mod_time()
                {
                    mtime_ns = Some(i128::from(s) * 1_000_000_000);
                }
                if ctime_ns.is_none()
                    && let Some(s) = ext.cr_time()
                {
                    ctime_ns = Some(i128::from(s) * 1_000_000_000);
                }
            }
            _ => {}
        }
    }
    if mtime_ns.is_none() {
        mtime_ns = entry.last_modified().map(|dt| {
            let year = i64::from(dt.year());
            let month = i64::from(dt.month());
            let day = i64::from(dt.day());
            let hour = i64::from(dt.hour());
            let min = i64::from(dt.minute());
            let sec = i64::from(dt.second());
            let secs = days_from_civil(year, month, day) * 86_400 + hour * 3600 + min * 60 + sec;
            i128::from(secs) * 1_000_000_000
        });
    }
    (mtime_ns, ctime_ns)
}

/// Howard Hinnant's civil-to-days conversion (returns days since 1970-01-01).
const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rsrar_core::{LocalFileBackend, NullProgressSink};
    use rsrar_security::{CapStdExtractionSink, ExtractionOptions};

    #[test]
    fn extracts_winzip_ae2_small_encrypted_file_without_crc_mismatch() {
        let td = tempfile::tempdir().unwrap();
        let zip_path = td.path().join("ae2.zip");
        let out_dir = td.path().join("out");
        let pw = SecretPassword::from_string("s3cr3t!".to_owned());
        let payload = b"tiny10byte";

        let file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = Box::new(ZipArchiveWriter::new(
            file,
            Some(CompressionMethod::Deflate),
            Some(6),
            Some(pw.clone()),
        ));
        let cancel = CancelToken::new();
        writer
            .add_entry(
                WriteEntryMeta {
                    archive_path: "secret.txt".to_owned(),
                    is_dir: false,
                    size_hint: Some(payload.len() as u64),
                    mtime_unix_sec: None,
                    unix_mode: Some(0o644),
                    symlink_target: None,
                    force_store: false,
                },
                &mut &payload[..],
                &NullProgressSink,
                &cancel,
            )
            .unwrap();
        writer.finish(&cancel).unwrap();

        let backend = Arc::new(LocalFileBackend::open(&zip_path).unwrap());
        let reader = ZipArchiveReader::open(backend, Some(pw)).unwrap();
        let sink = CapStdExtractionSink::new(&out_dir, ExtractionOptions::default()).unwrap();
        let report = reader
            .extract_entries(&[], &sink, &NullProgressSink, &cancel)
            .unwrap();
        assert_eq!(report.files_extracted, 1);
        assert_eq!(std::fs::read(out_dir.join("secret.txt")).unwrap(), payload);
    }
}
