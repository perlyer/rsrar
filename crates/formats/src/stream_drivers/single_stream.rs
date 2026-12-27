//! Single-file compressed stream reader and writer (`.gz`, `.zst`, `.xz`, `.bz2`, `.lz4`, `.br`, `.rsrar`).

use std::io::{Read, Write};
use std::sync::Arc;

use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, ArchiveWriter,
    CancelToken, CoreError, EntryKind, ExtractionReport, OperationPhase, ProgressSink,
    SafeEntrySink, StorageBackend, WriteEntryMeta, WriteSummary,
};
use rsrar_crypto::{
    Argon2Params, CipherId, ContainerMetadata, KeyfileDigest, RsrarEncryptWriter, SecretPassword,
};

use super::codecs::{brotli_quality, format_outer_codec, open_stream_decoder};
use crate::tar_driver::copy_limited;

pub struct SingleStreamReader {
    backend: Arc<dyn StorageBackend>,
    format: ArchiveFormatId,
    inner_name: String,
    password: Option<SecretPassword>,
    keyfile: Option<KeyfileDigest>,
}

impl std::fmt::Debug for SingleStreamReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SingleStreamReader")
            .field("format", &self.format)
            .field("inner_name", &self.inner_name)
            .finish_non_exhaustive()
    }
}

impl SingleStreamReader {
    /// Creates a single-stream reader deriving the inner output name by stripping the extension.
    pub fn new(
        backend: Arc<dyn StorageBackend>,
        format: ArchiveFormatId,
        file_name_hint: Option<&str>,
        password: Option<SecretPassword>,
        keyfile: Option<KeyfileDigest>,
    ) -> Self {
        let raw_name = file_name_hint.unwrap_or("output.bin");
        let ext = format!(".{}", format.default_extension());
        let stripped = strip_suffix_ignore_ascii_case(raw_name, &ext)
            .or_else(|| {
                if matches!(format, ArchiveFormatId::Zstd) {
                    strip_suffix_ignore_ascii_case(raw_name, ".zstd")
                } else {
                    None
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or(raw_name);
        Self {
            backend,
            format,
            inner_name: stripped.to_owned(),
            password,
            keyfile,
        }
    }

    fn entry_meta(&self) -> ArchiveEntry {
        ArchiveEntry {
            index: 0,
            raw_path: Bytes::copy_from_slice(self.inner_name.as_bytes()),
            is_utf8_flagged: true,
            kind: EntryKind::File,
            uncompressed_size: 0,
            compressed_size: self.backend.len(),
            mtime_unix_ns: None,
            ctime_unix_ns: None,
            unix_mode: Some(0o644),
            win_attrs: None,
            checksum: None,
            method: format_outer_codec(self.format),
            is_encrypted: matches!(self.format, ArchiveFormatId::RsrarVault),
            solid_block_id: None,
            header_offset: 0,
        }
    }
}

impl ArchiveReader for SingleStreamReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        let encrypted = matches!(self.format, ArchiveFormatId::RsrarVault);
        ArchiveFormatInfo {
            format: self.format,
            is_solid: false,
            is_encrypted_headers: encrypted,
            has_encrypted_entries: encrypted,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![format_outer_codec(self.format)],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        cancel.check_or_wait()?;
        if matches!(self.format, ArchiveFormatId::RsrarVault) {
            if self.password.is_none() {
                return Err(CoreError::PasswordRequired);
            }
            let _ = open_stream_decoder(
                self.format,
                Arc::clone(&self.backend),
                self.password.as_ref(),
                self.keyfile.as_ref(),
            )?;
        }
        let entry = self.entry_meta();
        sink(entry)?;
        Ok(ArchiveSummary {
            total_entries: 1,
            file_count: 1,
            dir_count: 0,
            total_uncompressed: 0,
            total_compressed: self.backend.len(),
            warnings: Vec::new(),
        })
    }

    fn extract_entries(
        &self,
        indices: &[u32],
        extractor: &dyn SafeEntrySink,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<ExtractionReport, CoreError> {
        if !indices.is_empty() && !indices.contains(&0) {
            return Ok(ExtractionReport::default());
        }
        progress.on_phase_change(OperationPhase::Extracting);
        let mut dec = open_stream_decoder(
            self.format,
            Arc::clone(&self.backend),
            self.password.as_ref(),
            self.keyfile.as_ref(),
        )?;
        let entry = self.entry_meta();
        progress.on_entry_start(0, &self.inner_name, 0);
        let written = extractor.write_file(&entry, &self.inner_name, &mut dec, cancel)?;
        progress.on_bytes_processed(written, self.backend.len());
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
        if index != 0 {
            return Err(CoreError::NotFound(format!("stream entry {index}")));
        }
        let mut dec = open_stream_decoder(
            self.format,
            Arc::clone(&self.backend),
            self.password.as_ref(),
            self.keyfile.as_ref(),
        )?;
        copy_limited(&mut dec, writer, max_bytes, cancel)
    }
}

/// Standalone single-stream writer (`.gz`, `.zst`, `.xz`, `.bz2`, `.lz4`, `.br`, `.rsrar`).
pub struct SingleStreamWriter<W: Write + Send + 'static> {
    sink: Option<W>,
    format: ArchiveFormatId,
    level: Option<u8>,
    password: Option<SecretPassword>,
    keyfile: Option<KeyfileDigest>,
    argon2: Argon2Params,
    summary: WriteSummary,
    wrote_one: bool,
}

impl<W: Write + Send + 'static> std::fmt::Debug for SingleStreamWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SingleStreamWriter")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl<W: Write + Send + 'static> SingleStreamWriter<W> {
    /// Creates a writer for a single compressed stream.
    pub fn new(
        sink: W,
        format: ArchiveFormatId,
        level: Option<u8>,
        password: Option<SecretPassword>,
        keyfile: Option<KeyfileDigest>,
        argon2: Argon2Params,
    ) -> Self {
        Self {
            sink: Some(sink),
            format,
            level,
            password,
            keyfile,
            argon2,
            summary: WriteSummary::default(),
            wrote_one: false,
        }
    }
}

impl<W: Write + Send + 'static> ArchiveWriter for SingleStreamWriter<W> {
    fn add_entry(
        &mut self,
        meta: WriteEntryMeta,
        source: &mut dyn Read,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), CoreError> {
        cancel.check_or_wait()?;
        if meta.is_dir {
            return Ok(());
        }
        if self.wrote_one {
            return Err(CoreError::InvalidArgument(format!(
                "{} can only hold a single stream; use tar.{} for multiple files",
                self.format.display_name(),
                self.format.default_extension()
            )));
        }
        let mut sink = self
            .sink
            .take()
            .ok_or_else(|| CoreError::Internal("stream sink consumed".to_owned()))?;
        progress.on_entry_start(0, &meta.archive_path, meta.size_hint.unwrap_or(0));

        let copied = match self.format {
            ArchiveFormatId::Gzip => {
                let mut enc = flate2::write::GzEncoder::new(
                    sink,
                    flate2::Compression::new(u32::from(self.level.unwrap_or(6).min(9))),
                );
                let n = copy_limited(source, &mut enc, None, cancel)?;
                sink = enc.finish()?;
                n
            }
            ArchiveFormatId::Bzip2 => {
                let mut enc = bzip2::write::BzEncoder::new(
                    sink,
                    bzip2::Compression::new(u32::from(self.level.unwrap_or(6).clamp(1, 9))),
                );
                let n = copy_limited(source, &mut enc, None, cancel)?;
                sink = enc.finish()?;
                n
            }
            ArchiveFormatId::Xz => {
                let opts =
                    lzma_rust2::XzOptions::with_preset(u32::from(self.level.unwrap_or(6).min(9)));
                let mut enc = lzma_rust2::XzWriter::new(sink, opts)
                    .map_err(|e| CoreError::Internal(format!("XZ init: {e}")))?;
                let n = copy_limited(source, &mut enc, None, cancel)?;
                sink = enc
                    .finish()
                    .map_err(|e| CoreError::Internal(format!("XZ finish: {e}")))?;
                n
            }
            ArchiveFormatId::Lz4 => {
                let mut enc = lz4_flex::frame::FrameEncoder::new(sink);
                let n = copy_limited(source, &mut enc, None, cancel)?;
                sink = enc
                    .finish()
                    .map_err(|e| CoreError::Internal(format!("LZ4 finish: {e}")))?;
                n
            }
            ArchiveFormatId::Zstd => {
                let lv = i32::from(self.level.unwrap_or(3).clamp(1, 22));
                let level_val = mzstd::Level::try_from(lv).unwrap_or_default();
                let cfg = mzstd::EncoderConfig::default().with_level(level_val);
                let mut comp = mzstd::Compressor::new(cfg)
                    .map_err(|e| CoreError::Internal(format!("mzstd init: {e}")))?;
                let mut w = comp.writer(sink, mzstd::StreamConfig::default());
                let n = copy_limited(source, &mut w, None, cancel)?;
                sink = w.finish().map_err(|e| {
                    CoreError::Internal(format!("mzstd finish: {}", e.into_error()))
                })?;
                n
            }
            ArchiveFormatId::Brotli => {
                let cfg =
                    mbrotli::EncoderConfig::default().with_quality(brotli_quality(self.level));
                let mut comp = mbrotli::Compressor::new(cfg)
                    .map_err(|e| CoreError::Internal(format!("mbrotli init: {e}")))?;
                let mut w = comp
                    .writer(sink, mbrotli::StreamConfig::default())
                    .map_err(|e| CoreError::Internal(format!("mbrotli writer: {e}")))?;
                let n = copy_limited(source, &mut w, None, cancel)?;
                sink = w.finish().map_err(|e| {
                    CoreError::Internal(format!("mbrotli finish: {}", e.into_error()))
                })?;
                n
            }
            ArchiveFormatId::RsrarVault => {
                let pw = self.password.as_ref().ok_or(CoreError::PasswordRequired)?;
                let cmeta = ContainerMetadata {
                    inner_format: "raw".to_owned(),
                    original_name: Some(meta.archive_path.clone()),
                    created_unix_sec: meta.mtime_unix_sec,
                    uncompressed_hint: meta.size_hint,
                };
                let mut enc = RsrarEncryptWriter::create(
                    sink,
                    CipherId::ChaCha20Poly1305,
                    0,
                    self.argon2,
                    rsrar_crypto::DEFAULT_CHUNK_SIZE,
                    pw,
                    self.keyfile.as_ref(),
                    &cmeta,
                )?;
                let n = copy_limited(source, &mut enc, None, cancel)?;
                sink = enc.finish()?;
                n
            }
            other => {
                return Err(CoreError::Unsupported(format!(
                    "single stream write unsupported for {}",
                    other.display_name()
                )));
            }
        };

        sink.flush()?;
        self.sink = Some(sink);
        self.wrote_one = true;
        self.summary.files_written = 1;
        self.summary.bytes_input = copied;
        progress.on_bytes_processed(copied, copied);
        Ok(())
    }

    fn finish(self: Box<Self>, cancel: &CancelToken) -> Result<WriteSummary, CoreError> {
        cancel.check_or_wait()?;
        Ok(self.summary)
    }
}

fn strip_suffix_ignore_ascii_case<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let start = s.len().checked_sub(suffix.len())?;
    let tail = s.get(start..)?;
    tail.eq_ignore_ascii_case(suffix).then(|| s.get(..start))?
}
