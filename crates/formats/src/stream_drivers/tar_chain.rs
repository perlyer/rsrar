//! Single-pass chained `.tar.*` and `.tar.*.rsrar` reader and writer pipelines.

use std::io::{self, Read, Write};
use std::sync::Arc;

use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, ArchiveWriter,
    CancelToken, CompressionMethod, CoreError, ExtractionReport, ProgressSink, SafeEntrySink,
    StorageBackend,
};
use rsrar_crypto::{
    Argon2Params, CipherId, ContainerMetadata, FLAG_INNER_ZSTD_TAR, KeyfileDigest,
    RsrarEncryptWriter, SecretPassword,
};

use super::adapters::ChannelPipeWriter;
use super::codecs::{format_outer_codec, open_stream_decoder};
use crate::tar_driver::{
    TarStreamWriter, extract_tar_stream, read_tar_entry_stream, scan_tar_stream, tar_format_info,
};

/// Reader for `.tar` and chained `.tar.*` / `.tar.*.rsrar` archives.
pub struct TarChainReader {
    backend: Arc<dyn StorageBackend>,
    format: ArchiveFormatId,
    password: Option<SecretPassword>,
    keyfile: Option<KeyfileDigest>,
}

impl std::fmt::Debug for TarChainReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TarChainReader")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl TarChainReader {
    /// Creates a new TAR / chained-TAR reader.
    pub fn new(
        backend: Arc<dyn StorageBackend>,
        format: ArchiveFormatId,
        password: Option<SecretPassword>,
        keyfile: Option<KeyfileDigest>,
    ) -> Self {
        Self {
            backend,
            format,
            password,
            keyfile,
        }
    }

    fn open_decoded(&self) -> Result<Box<dyn Read + Send>, CoreError> {
        open_stream_decoder(
            self.format,
            Arc::clone(&self.backend),
            self.password.as_ref(),
            self.keyfile.as_ref(),
        )
    }
}

impl ArchiveReader for TarChainReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        let mut info = tar_format_info(self.format, format_outer_codec(self.format));
        if matches!(
            self.format,
            ArchiveFormatId::TarZstdRsrar | ArchiveFormatId::TarGzipRsrar
        ) {
            info.is_encrypted_headers = true;
            info.has_encrypted_entries = true;
            info.codecs.push(CompressionMethod::Aead);
        }
        info
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let decoded = self.open_decoded()?;
        scan_tar_stream(decoded, sink, cancel)
    }

    fn extract_entries(
        &self,
        indices: &[u32],
        extractor: &dyn SafeEntrySink,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<ExtractionReport, CoreError> {
        let decoded = self.open_decoded()?;
        extract_tar_stream(decoded, indices, extractor, progress, cancel)
    }

    fn read_entry_stream(
        &self,
        index: u32,
        writer: &mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError> {
        let decoded = self.open_decoded()?;
        read_tar_entry_stream(decoded, index, writer, max_bytes, cancel)
    }
}

pub fn create_tar_chain_writer<W: Write + Send + 'static>(
    format: ArchiveFormatId,
    sink: W,
    level: Option<u8>,
    password: Option<&SecretPassword>,
    keyfile: Option<&KeyfileDigest>,
    argon2: Argon2Params,
) -> Result<Box<dyn ArchiveWriter>, CoreError> {
    match format {
        ArchiveFormatId::Tar => Ok(Box::new(TarStreamWriter::new(sink))),
        ArchiveFormatId::TarGzip => {
            let lv = flate2::Compression::new(u32::from(level.unwrap_or(6).min(9)));
            let enc = flate2::write::GzEncoder::new(sink, lv);
            Ok(Box::new(TarStreamWriter::with_finalizer(enc, |e| {
                let mut w = e.finish()?;
                w.flush()?;
                Ok(())
            })))
        }
        ArchiveFormatId::TarBzip2 => {
            let lv = bzip2::Compression::new(u32::from(level.unwrap_or(6).clamp(1, 9)));
            let enc = bzip2::write::BzEncoder::new(sink, lv);
            Ok(Box::new(TarStreamWriter::with_finalizer(enc, |e| {
                let mut w = e.finish()?;
                w.flush()?;
                Ok(())
            })))
        }
        ArchiveFormatId::TarXz => {
            let opts = lzma_rust2::XzOptions::with_preset(u32::from(level.unwrap_or(6).min(9)));
            let enc = lzma_rust2::XzWriter::new(sink, opts)
                .map_err(|e| CoreError::Internal(format!("XZ encoder init: {e}")))?;
            Ok(Box::new(TarStreamWriter::with_finalizer(enc, |e| {
                let mut w = e
                    .finish()
                    .map_err(|err| CoreError::Internal(format!("XZ finish: {err}")))?;
                w.flush()?;
                Ok(())
            })))
        }
        ArchiveFormatId::TarLz4 => {
            let enc = lz4_flex::frame::FrameEncoder::new(sink);
            Ok(Box::new(TarStreamWriter::with_finalizer(enc, |e| {
                let mut w = e
                    .finish()
                    .map_err(|err| CoreError::Internal(format!("LZ4 finish: {err}")))?;
                w.flush()?;
                Ok(())
            })))
        }
        ArchiveFormatId::TarZstd => {
            let lv = i32::from(level.unwrap_or(3).clamp(1, 22));
            let pipe = ChannelPipeWriter::spawn(move |reader| {
                let level_val = mzstd::Level::try_from(lv).unwrap_or_default();
                let cfg = mzstd::EncoderConfig::default().with_level(level_val);
                let mut comp = mzstd::Compressor::new(cfg)
                    .map_err(|e| CoreError::Internal(format!("mzstd init: {e}")))?;
                let mut w = comp.writer(sink, mzstd::StreamConfig::default());
                io::copy(reader, &mut w)?;
                let mut out = w.finish().map_err(|e| {
                    CoreError::Internal(format!("mzstd finish: {}", e.into_error()))
                })?;
                out.flush()?;
                Ok(())
            });
            Ok(Box::new(TarStreamWriter::with_finalizer(
                pipe,
                ChannelPipeWriter::finish,
            )))
        }
        ArchiveFormatId::TarBrotli => {
            let q = match level.unwrap_or(5) {
                0 => mbrotli::Quality::Q0,
                1 => mbrotli::Quality::Q1,
                2 => mbrotli::Quality::Q2,
                3 => mbrotli::Quality::Q3,
                4 => mbrotli::Quality::Q4,
                5 => mbrotli::Quality::Q5,
                6 => mbrotli::Quality::Q6,
                7 => mbrotli::Quality::Q7,
                8 => mbrotli::Quality::Q8,
                _ => mbrotli::Quality::Q9,
            };
            let pipe = ChannelPipeWriter::spawn(move |reader| {
                let cfg = mbrotli::EncoderConfig::default().with_quality(q);
                let mut comp = mbrotli::Compressor::new(cfg)
                    .map_err(|e| CoreError::Internal(format!("mbrotli init: {e}")))?;
                let mut w = comp
                    .writer(sink, mbrotli::StreamConfig::default())
                    .map_err(|e| CoreError::Internal(format!("mbrotli writer: {e}")))?;
                io::copy(reader, &mut w)?;
                let mut out = w.finish().map_err(|e| {
                    CoreError::Internal(format!("mbrotli finish: {}", e.into_error()))
                })?;
                out.flush()?;
                Ok(())
            });
            Ok(Box::new(TarStreamWriter::with_finalizer(
                pipe,
                ChannelPipeWriter::finish,
            )))
        }
        ArchiveFormatId::TarZstdRsrar => {
            let pw = password.ok_or(CoreError::PasswordRequired)?.clone();
            let kf = keyfile.cloned();
            let lv = i32::from(level.unwrap_or(3).clamp(1, 22));
            let meta = ContainerMetadata {
                inner_format: "tar.zst".to_owned(),
                original_name: None,
                created_unix_sec: None,
                uncompressed_hint: None,
            };
            let enc = RsrarEncryptWriter::create(
                sink,
                CipherId::ChaCha20Poly1305,
                FLAG_INNER_ZSTD_TAR,
                argon2,
                rsrar_crypto::DEFAULT_CHUNK_SIZE,
                &pw,
                kf.as_ref(),
                &meta,
            )?;
            let pipe = ChannelPipeWriter::spawn(move |reader| {
                let level_val = mzstd::Level::try_from(lv).unwrap_or_default();
                let cfg = mzstd::EncoderConfig::default().with_level(level_val);
                let mut comp = mzstd::Compressor::new(cfg)
                    .map_err(|e| CoreError::Internal(format!("mzstd init: {e}")))?;
                let mut w = comp.writer(enc, mzstd::StreamConfig::default());
                io::copy(reader, &mut w)?;
                let enc_out = w.finish().map_err(|e| {
                    CoreError::Internal(format!("mzstd finish: {}", e.into_error()))
                })?;
                let mut raw = enc_out.finish()?;
                raw.flush()?;
                Ok(())
            });
            Ok(Box::new(TarStreamWriter::with_finalizer(
                pipe,
                ChannelPipeWriter::finish,
            )))
        }
        ArchiveFormatId::TarGzipRsrar => {
            let pw = password.ok_or(CoreError::PasswordRequired)?.clone();
            let kf = keyfile.cloned();
            let lv = flate2::Compression::new(u32::from(level.unwrap_or(6).min(9)));
            let meta = ContainerMetadata {
                inner_format: "tar.gz".to_owned(),
                original_name: None,
                created_unix_sec: None,
                uncompressed_hint: None,
            };
            let enc = RsrarEncryptWriter::create(
                sink,
                CipherId::ChaCha20Poly1305,
                0,
                argon2,
                rsrar_crypto::DEFAULT_CHUNK_SIZE,
                &pw,
                kf.as_ref(),
                &meta,
            )?;
            let gz = flate2::write::GzEncoder::new(enc, lv);
            Ok(Box::new(TarStreamWriter::with_finalizer(gz, |g| {
                let enc_out = g.finish()?;
                let mut raw = enc_out.finish()?;
                raw.flush()?;
                Ok(())
            })))
        }
        other => Err(CoreError::Unsupported(format!(
            "cannot create TAR chain for {}",
            other.display_name()
        ))),
    }
}
