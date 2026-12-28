//! Pure-Rust archive format registry and R/W drivers (`ZIP`, `7z`, `TAR`, `Gzip`, `Zstd`,
//! `XZ`/`LZMA`, `BZip2`, `LZ4`, `Brotli`, `.rsrar` chains, read-only `RAR` sandbox bridge,
//! `ISO`/`UDF`, `CAB`, `MSI`/`CFB`, `DEB`, `RPM`, `SquashFS`/`AppImage`, `DMG`, `WIM`).

#![forbid(unsafe_code)]

pub mod image_drivers;
pub mod multivolume;
pub mod rar_driver;
pub mod registry;
pub mod repack;
pub mod sevenz_driver;
pub mod stream_drivers;
pub mod tar_driver;
pub mod wim_driver;
pub mod zip_driver;

use std::io::{Seek, Write};
use std::path::Path;
use std::sync::Arc;

use rsrar_core::{
    ArchiveFormatId, ArchiveReader, ArchiveWriter, CompressionMethod, CoreError, StorageBackend,
};
use rsrar_crypto::{Argon2Params, KeyfileDigest, SecretPassword};

pub use image_drivers::{
    CabArchiveReader, CfbArchiveReader, CpioEntry, DebArchiveReader, DmgArchiveReader,
    IsoArchiveReader, RpmArchiveReader, SquashFsArchiveReader, parse_cpio_newc,
};
pub use multivolume::{
    MultiVolumeBackend, SplitVolumeCommitHandle, SplitVolumeWriter, try_open_multivolume,
    volume_part_path,
};
pub use rar_driver::{SandboxedRarReader, detect_rar_signature};
pub use registry::{detect_format, detect_from_extension, detect_from_magic, is_zstd_or_skippable};
pub use repack::repack_archive_with_updates;
pub use sevenz_driver::{SevenZArchiveReader, SevenZArchiveWriter};
pub use stream_drivers::{
    BackendReadSeek, SingleStreamReader, SingleStreamWriter, TarChainReader,
    create_tar_chain_writer, format_outer_codec, open_stream_decoder, open_zstd_decoder,
};
pub use tar_driver::{TarStreamWriter, copy_limited, extract_tar_stream, scan_tar_stream};
pub use wim_driver::{
    RES_FLAG_COMPRESSED, WIM_FLAG_COMPRESSION, WIM_FLAG_LZMS, WIM_FLAG_LZX, WIM_FLAG_XPRESS,
    WimArchiveReader, WimHeaderInfo, WimResHdrShort, decompress_lzx_chunk, decompress_xpress_chunk,
    encode_xpress_chunk_simple, parse_wim_header, read_wim_resource,
};
pub use zip_driver::{ZipArchiveReader, ZipArchiveWriter};

/// Converts a Windows FILETIME (100 ns intervals since 1601-01-01 UTC) to Unix nanoseconds.
pub(crate) fn windows_filetime_to_unix_ns(ft: u64) -> Option<i128> {
    const NT_UNIX_EPOCH_100NS: i128 = 116_444_736_000_000_000;
    if ft == 0 {
        return None;
    }
    Some((i128::from(ft) - NT_UNIX_EPOCH_100NS) * 100)
}

/// Reads up to `len` leading bytes from `backend`, looping past short reads until EOF or full.
pub(crate) fn read_prefix(backend: &dyn StorageBackend, len: usize) -> Result<Vec<u8>, CoreError> {
    let want = usize::try_from(backend.len().min(len as u64)).unwrap_or(len);
    let mut out = vec![0u8; want];
    let mut filled = 0usize;
    while filled < want {
        let Some(tail) = out.get_mut(filled..) else {
            break;
        };
        let n = backend.read_at(filled as u64, tail)?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    out.truncate(filled);
    Ok(out)
}

/// Detects format from a [`StorageBackend`] and opens the matching [`ArchiveReader`].
pub fn open_archive(
    backend: Arc<dyn StorageBackend>,
    path_hint: Option<&Path>,
    password: Option<SecretPassword>,
    keyfile: Option<KeyfileDigest>,
) -> Result<Box<dyn ArchiveReader>, CoreError> {
    let prefix = read_prefix(&*backend, 65_536)?;

    // Check DMG 512-byte UDIF "koly" trailer.
    let mut fmt = {
        let name_hint = path_hint
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str());
        detect_format(&prefix, name_hint)
    };
    if backend.len() >= 512 {
        let mut trailer = [0u8; 4];
        if backend
            .read_exact_at(backend.len() - 512, &mut trailer)
            .is_ok()
            && &trailer == b"koly"
        {
            fmt = ArchiveFormatId::Dmg;
        }
    }

    let name_str = path_hint
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str());

    match fmt {
        ArchiveFormatId::Zip => Ok(Box::new(ZipArchiveReader::open(backend, password)?)),
        ArchiveFormatId::SevenZ => Ok(Box::new(SevenZArchiveReader::open(backend, password)?)),
        ArchiveFormatId::Rar4 | ArchiveFormatId::Rar5 => {
            let path = path_hint.ok_or_else(|| {
                CoreError::Unsupported(
                    "RAR sandbox extraction requires a local file path".to_owned(),
                )
            })?;
            let pw = password
                .as_ref()
                .map(|p| String::from_utf8_lossy(p.as_bytes()).into_owned());
            Ok(Box::new(SandboxedRarReader::open(path, pw)?))
        }
        ArchiveFormatId::Tar
        | ArchiveFormatId::TarGzip
        | ArchiveFormatId::TarZstd
        | ArchiveFormatId::TarXz
        | ArchiveFormatId::TarBzip2
        | ArchiveFormatId::TarLz4
        | ArchiveFormatId::TarBrotli
        | ArchiveFormatId::TarZstdRsrar
        | ArchiveFormatId::TarGzipRsrar => Ok(Box::new(TarChainReader::new(
            backend, fmt, password, keyfile,
        ))),
        ArchiveFormatId::Gzip
        | ArchiveFormatId::Zstd
        | ArchiveFormatId::Xz
        | ArchiveFormatId::Lzma
        | ArchiveFormatId::Bzip2
        | ArchiveFormatId::Lz4
        | ArchiveFormatId::Brotli
        | ArchiveFormatId::RsrarVault => Ok(Box::new(SingleStreamReader::new(
            backend, fmt, name_str, password, keyfile,
        ))),
        ArchiveFormatId::Iso9660 | ArchiveFormatId::Udf => {
            Ok(Box::new(IsoArchiveReader::new(backend, name_str, fmt)))
        }
        ArchiveFormatId::Cab => Ok(Box::new(CabArchiveReader::new(backend))),
        ArchiveFormatId::Msi => Ok(Box::new(CfbArchiveReader::new(backend))),
        ArchiveFormatId::Deb => Ok(Box::new(DebArchiveReader::new(backend))),
        ArchiveFormatId::Rpm => Ok(Box::new(RpmArchiveReader::new(backend))),
        ArchiveFormatId::SquashFs | ArchiveFormatId::AppImage => {
            Ok(Box::new(SquashFsArchiveReader::open(backend, fmt)?))
        }
        ArchiveFormatId::Dmg => {
            let path = path_hint.ok_or_else(|| {
                CoreError::Unsupported("DMG reader requires a local file path".to_owned())
            })?;
            Ok(Box::new(DmgArchiveReader::new(path.to_path_buf())))
        }
        ArchiveFormatId::Wim => Ok(Box::new(WimArchiveReader::open(backend)?)),
        ArchiveFormatId::Unknown => Err(CoreError::Unsupported(format!(
            "unrecognized archive format{}",
            name_str.map_or_else(String::new, |s| format!(" for {s}"))
        ))),
    }
}

/// Parameters controlling archive creation inside [`create_archive`].
pub struct CreateArchiveParams<'a> {
    pub format: ArchiveFormatId,
    pub method: Option<CompressionMethod>,
    pub level: Option<u8>,
    pub password: Option<&'a SecretPassword>,
    pub keyfile: Option<&'a KeyfileDigest>,
    pub encrypt_headers: bool,
    pub argon2: Argon2Params,
}

impl std::fmt::Debug for CreateArchiveParams<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateArchiveParams")
            .field("format", &self.format)
            .field("method", &self.method)
            .field("level", &self.level)
            .field("has_password", &self.password.is_some())
            .field("encrypt_headers", &self.encrypt_headers)
            .finish()
    }
}

/// Creates a pure-Rust [`ArchiveWriter`] for any writable format.
pub fn create_archive<W: Write + Seek + Send + 'static>(
    sink: W,
    params: &CreateArchiveParams<'_>,
) -> Result<Box<dyn ArchiveWriter>, CoreError> {
    match params.format {
        ArchiveFormatId::Zip => Ok(Box::new(ZipArchiveWriter::new(
            sink,
            params.method,
            params.level,
            params.password.cloned(),
        ))),
        ArchiveFormatId::SevenZ => Ok(Box::new(SevenZArchiveWriter::new(
            sink,
            params.level,
            params.password,
            params.encrypt_headers,
        )?)),
        ArchiveFormatId::Tar
        | ArchiveFormatId::TarGzip
        | ArchiveFormatId::TarZstd
        | ArchiveFormatId::TarXz
        | ArchiveFormatId::TarBzip2
        | ArchiveFormatId::TarLz4
        | ArchiveFormatId::TarBrotli
        | ArchiveFormatId::TarZstdRsrar
        | ArchiveFormatId::TarGzipRsrar => create_tar_chain_writer(
            params.format,
            sink,
            params.level,
            params.password,
            params.keyfile,
            params.argon2,
        ),
        ArchiveFormatId::Gzip
        | ArchiveFormatId::Zstd
        | ArchiveFormatId::Xz
        | ArchiveFormatId::Bzip2
        | ArchiveFormatId::Lz4
        | ArchiveFormatId::Brotli
        | ArchiveFormatId::RsrarVault => Ok(Box::new(SingleStreamWriter::new(
            sink,
            params.format,
            params.level,
            params.password.cloned(),
            params.keyfile.cloned(),
            params.argon2,
        ))),
        ArchiveFormatId::Rar4 | ArchiveFormatId::Rar5 => Err(CoreError::ExternalEngineMissing(
            "RAR creation requires an externally installed `rar` binary".to_owned(),
        )),
        other => Err(CoreError::Unsupported(format!(
            "format {} is read-only or unsupported for creation",
            other.display_name()
        ))),
    }
}
