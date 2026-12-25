//! Streaming codec decoders (`zlib-rs`, `mzstd`/`ruzstd`, `lzma-rust2`, `bzip2`, `lz4_flex`, `mbrotli`).

use std::io::{self, Read};
use std::sync::Arc;
use std::sync::mpsc;

use rsrar_core::{ArchiveFormatId, CompressionMethod, CoreError, StorageBackend};
use rsrar_crypto::{KeyfileDigest, RsrarDecryptReader, SecretPassword};

use super::adapters::{BackendReadSeek, ResultChannelReader};

pub fn open_zstd_decoder<R: Read + Send + 'static>(
    reader: R,
) -> Result<Box<dyn Read + Send>, CoreError> {
    // Try `mzstd` via a small buffered channel or direct owned wrapper by reading first frame header.
    let mut rdr = reader;
    let mut prefix = Vec::with_capacity(8);
    let mut buf = [0u8; 8];
    let n = rdr.read(&mut buf)?;
    if let Some(s) = buf.get(..n) {
        prefix.extend_from_slice(s);
    }
    let chained = io::Cursor::new(prefix).chain(rdr);

    // Check legacy v0.x magic (0xFD2FB522..=27) -> use ruzstd; otherwise mzstd (with ruzstd fallback).
    let use_ruzstd = if n >= 4 {
        let m = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        (0xFD2F_B522..=0xFD2F_B527).contains(&m)
    } else {
        false
    };

    if use_ruzstd {
        let dec = ruzstd::decoding::StreamingDecoder::new(chained)
            .map_err(|e| CoreError::CorruptData(format!("ruzstd init failed: {e}")))?;
        return Ok(Box::new(dec));
    }

    // Wrap `mzstd::Decompressor` in a background pipe so we return `'static` owned `Read`.
    let (tx, rx) = mpsc::sync_channel::<Result<Vec<u8>, String>>(4);
    std::thread::spawn(move || {
        let mut dec = mzstd::Decompressor::default();
        let mut r = dec.reader(chained);
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            match r.read(&mut chunk) {
                Ok(0) => break,
                Ok(k) => {
                    if let Some(s) = chunk.get(..k)
                        && tx.send(Ok(s.to_vec())).is_err()
                    {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    break;
                }
            }
        }
    });
    Ok(Box::new(ResultChannelReader {
        rx,
        cur: Vec::new(),
        pos: 0,
    }))
}

/// Pure-Rust Brotli decoding reader wrapping `mbrotli`.
pub fn open_brotli_decoder<R: Read + Send + 'static>(reader: R) -> Box<dyn Read + Send> {
    let (tx, rx) = mpsc::sync_channel::<Result<Vec<u8>, String>>(4);
    std::thread::spawn(move || {
        let Ok(mut dec) = mbrotli::Decompressor::new(mbrotli::DecoderConfig::default()) else {
            let _ = tx.send(Err("mbrotli init failed".to_owned()));
            return;
        };
        let mut r = match dec.reader(reader, mbrotli::DecodeStreamConfig::default()) {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
                return;
            }
        };
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            match r.read(&mut chunk) {
                Ok(0) => break,
                Ok(k) => {
                    if let Some(s) = chunk.get(..k)
                        && tx.send(Ok(s.to_vec())).is_err()
                    {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    break;
                }
            }
        }
    });
    Box::new(ResultChannelReader {
        rx,
        cur: Vec::new(),
        pos: 0,
    })
}

/// Opens a pure-Rust decompression stream for the given compressed format.
pub fn open_stream_decoder(
    format: ArchiveFormatId,
    backend: Arc<dyn StorageBackend>,
    password: Option<&SecretPassword>,
    keyfile: Option<&KeyfileDigest>,
) -> Result<Box<dyn Read + Send>, CoreError> {
    let base = BackendReadSeek::new(backend);
    match format {
        ArchiveFormatId::Tar => Ok(Box::new(base)),
        ArchiveFormatId::Gzip | ArchiveFormatId::TarGzip => {
            Ok(Box::new(flate2::read::MultiGzDecoder::new(base)))
        }
        ArchiveFormatId::Zstd | ArchiveFormatId::TarZstd => open_zstd_decoder(base),
        ArchiveFormatId::Xz | ArchiveFormatId::TarXz => {
            Ok(Box::new(lzma_rust2::XzReader::new(base, true)))
        }
        ArchiveFormatId::Lzma => {
            let r = lzma_rust2::LzmaReader::new_mem_limit(base, u32::MAX, None)
                .map_err(|e| CoreError::CorruptData(format!("LZMA init: {e}")))?;
            Ok(Box::new(r))
        }
        ArchiveFormatId::Bzip2 | ArchiveFormatId::TarBzip2 => {
            Ok(Box::new(bzip2::read::MultiBzDecoder::new(base)))
        }
        ArchiveFormatId::Lz4 | ArchiveFormatId::TarLz4 => {
            Ok(Box::new(lz4_flex::frame::FrameDecoder::new(base)))
        }
        ArchiveFormatId::Brotli | ArchiveFormatId::TarBrotli => Ok(open_brotli_decoder(base)),
        ArchiveFormatId::RsrarVault => {
            let pw = password.ok_or(CoreError::PasswordRequired)?;
            let dec = RsrarDecryptReader::open(base, pw, keyfile)?;
            Ok(Box::new(dec))
        }
        ArchiveFormatId::TarZstdRsrar => {
            let pw = password.ok_or(CoreError::PasswordRequired)?;
            let dec = RsrarDecryptReader::open(base, pw, keyfile)?;
            open_zstd_decoder(dec)
        }
        ArchiveFormatId::TarGzipRsrar => {
            let pw = password.ok_or(CoreError::PasswordRequired)?;
            let dec = RsrarDecryptReader::open(base, pw, keyfile)?;
            Ok(Box::new(flate2::read::MultiGzDecoder::new(dec)))
        }
        other => Err(CoreError::Unsupported(format!(
            "format {} is not a streaming container",
            other.display_name()
        ))),
    }
}

/// Maps a format to its primary compression method label.
pub const fn format_outer_codec(format: ArchiveFormatId) -> CompressionMethod {
    match format {
        ArchiveFormatId::Gzip | ArchiveFormatId::TarGzip | ArchiveFormatId::TarGzipRsrar => {
            CompressionMethod::Deflate
        }
        ArchiveFormatId::Zstd | ArchiveFormatId::TarZstd | ArchiveFormatId::TarZstdRsrar => {
            CompressionMethod::Zstd
        }
        ArchiveFormatId::Xz | ArchiveFormatId::TarXz => CompressionMethod::Lzma2,
        ArchiveFormatId::Lzma => CompressionMethod::Lzma,
        ArchiveFormatId::Bzip2 | ArchiveFormatId::TarBzip2 => CompressionMethod::Bzip2,
        ArchiveFormatId::Lz4 | ArchiveFormatId::TarLz4 => CompressionMethod::Lz4,
        ArchiveFormatId::Brotli | ArchiveFormatId::TarBrotli => CompressionMethod::Brotli,
        ArchiveFormatId::RsrarVault => CompressionMethod::Aead,
        _ => CompressionMethod::Store,
    }
}
