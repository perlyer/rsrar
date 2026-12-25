//! Core data models for archive metadata, entries, taint origin, and reports.

use std::io::Read;

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::error::ArchiveWarning;

/// Supported archive and compressed stream format identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveFormatId {
    Zip,
    SevenZ,
    Rar4,
    Rar5,
    Tar,
    Gzip,
    Zstd,
    Xz,
    Lzma,
    Bzip2,
    Lz4,
    Brotli,
    TarGzip,
    TarZstd,
    TarXz,
    TarBzip2,
    TarLz4,
    TarBrotli,
    RsrarVault,
    TarZstdRsrar,
    TarGzipRsrar,
    Iso9660,
    Udf,
    Cab,
    Msi,
    Deb,
    Rpm,
    Wim,
    SquashFs,
    AppImage,
    Dmg,
    Unknown,
}

impl ArchiveFormatId {
    /// Human-readable short display label.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::SevenZ => "7z",
            Self::Rar4 => "RAR4",
            Self::Rar5 => "RAR5/7",
            Self::Tar => "TAR",
            Self::Gzip => "GZIP",
            Self::Zstd => "ZSTD",
            Self::Xz => "XZ",
            Self::Lzma => "LZMA",
            Self::Bzip2 => "BZIP2",
            Self::Lz4 => "LZ4",
            Self::Brotli => "BROTLI",
            Self::TarGzip => "TAR+GZ",
            Self::TarZstd => "TAR+ZSTD",
            Self::TarXz => "TAR+XZ",
            Self::TarBzip2 => "TAR+BZ2",
            Self::TarLz4 => "TAR+LZ4",
            Self::TarBrotli => "TAR+BR",
            Self::RsrarVault => "RSRAR",
            Self::TarZstdRsrar => "TAR+ZSTD+RSRAR",
            Self::TarGzipRsrar => "TAR+GZ+RSRAR",
            Self::Iso9660 => "ISO9660",
            Self::Udf => "UDF",
            Self::Cab => "CAB",
            Self::Msi => "MSI/CFB",
            Self::Deb => "DEB",
            Self::Rpm => "RPM",
            Self::Wim => "WIM",
            Self::SquashFs => "SquashFS",
            Self::AppImage => "AppImage",
            Self::Dmg => "DMG",
            Self::Unknown => "UNKNOWN",
        }
    }

    /// Typical file extension (without leading dot).
    #[must_use]
    pub const fn default_extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZ => "7z",
            Self::Rar4 | Self::Rar5 => "rar",
            Self::Tar => "tar",
            Self::Gzip => "gz",
            Self::Zstd => "zst",
            Self::Xz => "xz",
            Self::Lzma => "lzma",
            Self::Bzip2 => "bz2",
            Self::Lz4 => "lz4",
            Self::Brotli => "br",
            Self::TarGzip => "tar.gz",
            Self::TarZstd => "tar.zst",
            Self::TarXz => "tar.xz",
            Self::TarBzip2 => "tar.bz2",
            Self::TarLz4 => "tar.lz4",
            Self::TarBrotli => "tar.br",
            Self::RsrarVault => "rsrar",
            Self::TarZstdRsrar => "tar.zst.rsrar",
            Self::TarGzipRsrar => "tar.gz.rsrar",
            Self::Iso9660 | Self::Udf => "iso",
            Self::Cab => "cab",
            Self::Msi => "msi",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::Wim => "wim",
            Self::SquashFs => "squashfs",
            Self::AppImage => "AppImage",
            Self::Dmg => "dmg",
            Self::Unknown => "bin",
        }
    }

    /// Whether the format is natively writable in pure Rust by `rsrar`.
    #[must_use]
    pub const fn is_writable(self) -> bool {
        matches!(
            self,
            Self::Zip
                | Self::SevenZ
                | Self::Tar
                | Self::Gzip
                | Self::Zstd
                | Self::Xz
                | Self::Bzip2
                | Self::Lz4
                | Self::Brotli
                | Self::TarGzip
                | Self::TarZstd
                | Self::TarXz
                | Self::TarBzip2
                | Self::TarLz4
                | Self::TarBrotli
                | Self::RsrarVault
                | Self::TarZstdRsrar
                | Self::TarGzipRsrar
        )
    }
}

/// Compression codec descriptor stored per entry.
#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompressionMethod {
    Store = 0,
    Deflate = 1,
    Deflate64 = 2,
    Bzip2 = 3,
    Lzma = 4,
    Lzma2 = 5,
    Zstd = 6,
    Lz4 = 7,
    Brotli = 8,
    Ppmd = 9,
    Lzfse = 10,
    Xpress = 11,
    Lzx = 12,
    Rar = 13,
    Aead = 14,
    Lzms = 15,
    Unknown = 255,
}

impl CompressionMethod {
    /// Short display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Store => "Store",
            Self::Deflate => "Deflate",
            Self::Deflate64 => "Deflate64",
            Self::Bzip2 => "BZip2",
            Self::Lzma => "LZMA",
            Self::Lzma2 => "LZMA2",
            Self::Zstd => "Zstd",
            Self::Lz4 => "LZ4",
            Self::Brotli => "Brotli",
            Self::Ppmd => "PPMd",
            Self::Lzfse => "LZFSE",
            Self::Xpress => "XPRESS",
            Self::Lzx => "LZX",
            Self::Rar => "RAR",
            Self::Aead => "AEAD",
            Self::Lzms => "LZMS",
            Self::Unknown => "Unknown",
        }
    }

    /// Convert from compact `u16` wire code.
    #[must_use]
    pub const fn from_u16(code: u16) -> Self {
        match code {
            0 => Self::Store,
            1 => Self::Deflate,
            2 => Self::Deflate64,
            3 => Self::Bzip2,
            4 => Self::Lzma,
            5 => Self::Lzma2,
            6 => Self::Zstd,
            7 => Self::Lz4,
            8 => Self::Brotli,
            9 => Self::Ppmd,
            10 => Self::Lzfse,
            11 => Self::Xpress,
            12 => Self::Lzx,
            13 => Self::Rar,
            14 => Self::Aead,
            15 => Self::Lzms,
            _ => Self::Unknown,
        }
    }
}

/// Kind of archive entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink { raw_target: Bytes },
    Hardlink { target_index: u32 },
}

/// Integrity digest stored in an archive header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryChecksum {
    Crc32(u32),
    Crc64(u64),
    Blake2sp([u8; 32]),
    Blake3([u8; 32]),
}

impl EntryChecksum {
    /// Returns the compact 32-bit digest if available (for viewport table rendering).
    #[must_use]
    pub const fn crc32_or_prefix(self) -> u32 {
        match self {
            Self::Crc32(v) => v,
            Self::Crc64(v) => (v & 0xFFFF_FFFF) as u32,
            Self::Blake2sp(b) | Self::Blake3(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        }
    }
}

/// Normalized raw archive entry preserving original undecoded path bytes.
#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    pub index: u32,
    pub raw_path: Bytes,
    pub is_utf8_flagged: bool,
    pub kind: EntryKind,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub mtime_unix_ns: Option<i128>,
    pub ctime_unix_ns: Option<i128>,
    pub unix_mode: Option<u32>,
    pub win_attrs: Option<u32>,
    pub checksum: Option<EntryChecksum>,
    pub method: CompressionMethod,
    pub is_encrypted: bool,
    pub solid_block_id: Option<u32>,
    pub header_offset: u64,
}

/// Container-level metadata returned by a reader.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveFormatInfo {
    pub format: ArchiveFormatId,
    pub is_solid: bool,
    pub is_encrypted_headers: bool,
    pub has_encrypted_entries: bool,
    pub is_multivolume: bool,
    pub dictionary_size: Option<u64>,
    pub comment: Option<String>,
    pub volume_count: u32,
    pub codecs: Vec<CompressionMethod>,
}

/// Aggregate summary computed while scanning an archive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchiveSummary {
    pub total_entries: u32,
    pub file_count: u32,
    pub dir_count: u32,
    pub total_uncompressed: u64,
    pub total_compressed: u64,
    pub solid_block_count: u32,
    pub warnings: Vec<ArchiveWarning>,
}

/// Outcome report returned by extraction.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtractionReport {
    pub files_extracted: u32,
    pub dirs_created: u32,
    pub links_created: u32,
    pub entries_skipped: u32,
    pub bytes_written: u64,
    pub warnings: Vec<ArchiveWarning>,
}

/// Metadata passed to [`crate::traits::ArchiveWriter::add_entry`].
#[derive(Debug, Clone)]
pub struct WriteEntryMeta {
    pub archive_path: String,
    pub is_dir: bool,
    pub size_hint: Option<u64>,
    pub mtime_unix_sec: Option<i64>,
    pub unix_mode: Option<u32>,
    pub symlink_target: Option<String>,
    pub force_store: bool,
}

/// Helper wrapping a readable source with optional entry metadata.
pub struct WriteEntryInput<'a> {
    pub meta: WriteEntryMeta,
    pub reader: &'a mut dyn Read,
}

impl std::fmt::Debug for WriteEntryInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteEntryInput")
            .field("meta", &self.meta)
            .finish_non_exhaustive()
    }
}

/// Aggregate outcome of creating or updating an archive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WriteSummary {
    pub files_written: u32,
    pub dirs_written: u32,
    pub bytes_input: u64,
    pub bytes_output: u64,
    pub stored_by_smart_compress: u32,
    pub warnings: Vec<ArchiveWarning>,
}

/// Cross-platform Mark-of-the-Web / Quarantine origin inherited across extractions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaintOrigin {
    /// Windows `ZoneId` (3 = Internet, 4 = Restricted Sites).
    pub zone_id: u8,
    pub host_url: Option<String>,
    pub referrer_url: Option<String>,
    /// Raw macOS `com.apple.quarantine` attribute if present.
    pub macos_quarantine: Option<String>,
}

impl TaintOrigin {
    /// Synthesizes a taint origin for archives opened directly from HTTP/HTTPS/S3.
    #[must_use]
    pub fn from_remote_url(url: &str) -> Self {
        Self {
            zone_id: 3,
            host_url: Some(url.to_owned()),
            referrer_url: None,
            macos_quarantine: Some("0081;00000000;rsrar;".to_owned()),
        }
    }
}
