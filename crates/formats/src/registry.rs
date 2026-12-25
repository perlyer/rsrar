//! Magic-byte and composite format chain detection (ADR 0001 & Section C.3).

use std::path::Path;

use rsrar_core::ArchiveFormatId;

/// Detects archive/compression format from a leading byte slice (up to `64 KiB`)
/// and an optional filename/extension hint.
#[must_use]
pub fn detect_format(prefix: &[u8], name_hint: Option<&str>) -> ArchiveFormatId {
    if let Some(ext_fmt) = name_hint.and_then(detect_from_extension) {
        // Trust compound container hints when outer magic matches.
        if prefix.is_empty() || magic_matches_outer(prefix, ext_fmt) {
            return ext_fmt;
        }
    }

    if let Some(magic_fmt) = detect_from_magic(prefix) {
        if matches!(
            magic_fmt,
            ArchiveFormatId::Gzip
                | ArchiveFormatId::Zstd
                | ArchiveFormatId::Xz
                | ArchiveFormatId::Bzip2
                | ArchiveFormatId::Lz4
        ) && let Some(ext) = name_hint.map(str::to_ascii_lowercase)
            && [
                ".tar.gz", ".tgz", ".tar.zst", ".tzst", ".tar.xz", ".txz", ".tar.bz2", ".tbz2",
                ".tar.lz4",
            ]
            .iter()
            .any(|s| ext.ends_with(s))
        {
            return match magic_fmt {
                ArchiveFormatId::Gzip => ArchiveFormatId::TarGzip,
                ArchiveFormatId::Zstd => ArchiveFormatId::TarZstd,
                ArchiveFormatId::Xz => ArchiveFormatId::TarXz,
                ArchiveFormatId::Bzip2 => ArchiveFormatId::TarBzip2,
                ArchiveFormatId::Lz4 => ArchiveFormatId::TarLz4,
                _ => magic_fmt,
            };
        }
        return magic_fmt;
    }

    name_hint
        .and_then(detect_from_extension)
        .unwrap_or(ArchiveFormatId::Unknown)
}

/// Detects format from a file path by reading up to `64 KiB` (plus trailing DMG `koly` if large).
///
/// # Errors
/// Returns [`std::io::Error`] if opening or reading fails.
pub fn detect_file_format(path: &Path) -> std::io::Result<ArchiveFormatId> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let read_len = usize::try_from(len.min(65_536)).unwrap_or(65_536);
    let mut prefix = vec![0u8; read_len];
    let n = file.read(&mut prefix)?;
    prefix.truncate(n);

    // Check DMG 512-byte UDIF "koly" trailer.
    if len >= 512 {
        let _ = file.seek(SeekFrom::End(-512));
        let mut trailer = [0u8; 4];
        if file.read_exact(&mut trailer).is_ok() && &trailer == b"koly" {
            return Ok(ArchiveFormatId::Dmg);
        }
    }

    let hint = path.file_name().and_then(|s| s.to_str());
    Ok(detect_format(&prefix, hint))
}

/// Inspects magic bytes only (handles Zstd skippable frames, SFX ZIP, and AppImage).
#[must_use]
pub fn detect_from_magic(prefix: &[u8]) -> Option<ArchiveFormatId> {
    if prefix.starts_with(b"RSRAR\x01\x00\x00") {
        return Some(ArchiveFormatId::RsrarVault);
    }
    if prefix.starts_with(b"PK\x03\x04")
        || prefix.starts_with(b"PK\x05\x06")
        || prefix.starts_with(b"PK\x07\x08")
    {
        return Some(ArchiveFormatId::Zip);
    }
    if prefix.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return Some(ArchiveFormatId::SevenZ);
    }
    if prefix.starts_with(b"Rar!\x1A\x07\x01\x00") {
        return Some(ArchiveFormatId::Rar5);
    }
    if prefix.starts_with(b"Rar!\x1A\x07\x00") {
        return Some(ArchiveFormatId::Rar4);
    }
    if prefix.starts_with(b"\x1F\x8B") {
        return Some(ArchiveFormatId::Gzip);
    }
    if is_zstd_or_skippable(prefix) {
        return Some(ArchiveFormatId::Zstd);
    }
    if prefix.starts_with(b"\xFD7zXZ\x00") {
        return Some(ArchiveFormatId::Xz);
    }
    if prefix.starts_with(b"BZh") {
        return Some(ArchiveFormatId::Bzip2);
    }
    if prefix.starts_with(b"\x04\x22\x4D\x18") {
        return Some(ArchiveFormatId::Lz4);
    }
    if prefix.starts_with(b"MSCF") {
        return Some(ArchiveFormatId::Cab);
    }
    if prefix.starts_with(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") {
        return Some(ArchiveFormatId::Msi);
    }
    if prefix.starts_with(b"!<arch>\n") {
        return Some(ArchiveFormatId::Deb);
    }
    if prefix.starts_with(b"\xED\xAB\xEE\xDB") {
        return Some(ArchiveFormatId::Rpm);
    }
    if prefix.starts_with(b"MSWIM\x00\x00\x00") {
        return Some(ArchiveFormatId::Wim);
    }
    if prefix.starts_with(b"hsqs") {
        return Some(ArchiveFormatId::SquashFs);
    }
    // AppImage Type 2: ELF magic with embedded SquashFS header or "AI\x02" at offset 8.
    if prefix.starts_with(b"\x7FELF")
        && (prefix.get(8..11) == Some(b"AI\x02") || find_subslice(prefix, b"hsqs").is_some())
    {
        return Some(ArchiveFormatId::AppImage);
    }
    // TAR "ustar" signature at offset 257.
    if prefix.get(257..262) == Some(b"ustar") {
        return Some(ArchiveFormatId::Tar);
    }
    // ISO 9660 primary volume descriptor ("CD001" at 0x8001, 0x8801, or 0x9001).
    if prefix.get(0x8001..0x8006) == Some(b"CD001")
        || prefix.get(0x8801..0x8806) == Some(b"CD001")
        || prefix.get(0x9001..0x9006) == Some(b"CD001")
    {
        return Some(ArchiveFormatId::Iso9660);
    }
    // UDF volume recognition sequence ("BEA01" / "NSR02" / "NSR03" at sector 16+).
    if prefix.get(0x8001..0x8006) == Some(b"BEA01") {
        return Some(ArchiveFormatId::Udf);
    }
    // SFX ZIP: embedded local header inside executable prefix.
    if (prefix.starts_with(b"MZ") || prefix.starts_with(b"\x7FELF"))
        && find_subslice(prefix, b"PK\x03\x04").is_some()
    {
        return Some(ArchiveFormatId::Zip);
    }
    None
}

/// Checks for Zstandard frame magic (`0xFD2FB528`) or skippable frames (`0x184D2A50..=5F`).
#[must_use]
pub fn is_zstd_or_skippable(prefix: &[u8]) -> bool {
    let Some(bytes) = prefix.get(0..4).and_then(|s| <[u8; 4]>::try_from(s).ok()) else {
        return false;
    };
    let magic = u32::from_le_bytes(bytes);
    magic == 0xFD2F_B528 || (0x184D_2A50..=0x184D_2A5F).contains(&magic)
}

/// Infers format from compound or single file extension.
#[must_use]
pub fn detect_from_extension(name: &str) -> Option<ArchiveFormatId> {
    let lower = name.to_ascii_lowercase();
    for (suffix, fmt) in [
        (".tar.zst.rsrar", ArchiveFormatId::TarZstdRsrar),
        (".tar.gz.rsrar", ArchiveFormatId::TarGzipRsrar),
        (".tar.zst", ArchiveFormatId::TarZstd),
        (".tzst", ArchiveFormatId::TarZstd),
        (".tar.gz", ArchiveFormatId::TarGzip),
        (".tgz", ArchiveFormatId::TarGzip),
        (".tar.xz", ArchiveFormatId::TarXz),
        (".txz", ArchiveFormatId::TarXz),
        (".tar.bz2", ArchiveFormatId::TarBzip2),
        (".tbz2", ArchiveFormatId::TarBzip2),
        (".tbz", ArchiveFormatId::TarBzip2),
        (".tar.lz4", ArchiveFormatId::TarLz4),
        (".tar.br", ArchiveFormatId::TarBrotli),
        (".rsrar", ArchiveFormatId::RsrarVault),
        (".zip", ArchiveFormatId::Zip),
        (".cbz", ArchiveFormatId::Zip),
        (".jar", ArchiveFormatId::Zip),
        (".apk", ArchiveFormatId::Zip),
        (".epub", ArchiveFormatId::Zip),
        (".7z", ArchiveFormatId::SevenZ),
        (".rar", ArchiveFormatId::Rar5),
        (".cbr", ArchiveFormatId::Rar5),
        (".tar", ArchiveFormatId::Tar),
        (".zst", ArchiveFormatId::Zstd),
        (".zstd", ArchiveFormatId::Zstd),
        (".gz", ArchiveFormatId::Gzip),
        (".xz", ArchiveFormatId::Xz),
        (".lzma", ArchiveFormatId::Lzma),
        (".bz2", ArchiveFormatId::Bzip2),
        (".lz4", ArchiveFormatId::Lz4),
        (".br", ArchiveFormatId::Brotli),
        (".iso", ArchiveFormatId::Iso9660),
        (".udf", ArchiveFormatId::Udf),
        (".cab", ArchiveFormatId::Cab),
        (".msi", ArchiveFormatId::Msi),
        (".deb", ArchiveFormatId::Deb),
        (".rpm", ArchiveFormatId::Rpm),
        (".wim", ArchiveFormatId::Wim),
        (".esd", ArchiveFormatId::Wim),
        (".squashfs", ArchiveFormatId::SquashFs),
        (".appimage", ArchiveFormatId::AppImage),
        (".dmg", ArchiveFormatId::Dmg),
    ] {
        if lower.ends_with(suffix) {
            return Some(fmt);
        }
    }
    None
}

fn magic_matches_outer(prefix: &[u8], fmt: ArchiveFormatId) -> bool {
    match fmt {
        ArchiveFormatId::RsrarVault
        | ArchiveFormatId::TarZstdRsrar
        | ArchiveFormatId::TarGzipRsrar => prefix.starts_with(b"RSRAR\x01\x00\x00"),
        ArchiveFormatId::TarGzip | ArchiveFormatId::Gzip => prefix.starts_with(b"\x1F\x8B"),
        ArchiveFormatId::TarZstd | ArchiveFormatId::Zstd => is_zstd_or_skippable(prefix),
        ArchiveFormatId::TarXz | ArchiveFormatId::Xz => prefix.starts_with(b"\xFD7zXZ\x00"),
        ArchiveFormatId::TarBzip2 | ArchiveFormatId::Bzip2 => prefix.starts_with(b"BZh"),
        ArchiveFormatId::TarLz4 | ArchiveFormatId::Lz4 => prefix.starts_with(b"\x04\x22\x4D\x18"),
        ArchiveFormatId::TarBrotli
        | ArchiveFormatId::Brotli
        | ArchiveFormatId::Dmg
        | ArchiveFormatId::Lzma
        | ArchiveFormatId::Unknown => true,
        ArchiveFormatId::Zip => {
            prefix.starts_with(b"PK\x03\x04")
                || prefix.starts_with(b"PK\x05\x06")
                || find_subslice(prefix, b"PK\x03\x04").is_some()
        }
        ArchiveFormatId::SevenZ => prefix.starts_with(b"7z\xBC\xAF\x27\x1C"),
        ArchiveFormatId::Rar4 | ArchiveFormatId::Rar5 => prefix.starts_with(b"Rar!\x1A\x07"),
        ArchiveFormatId::Tar => prefix.get(257..262) == Some(b"ustar"),
        ArchiveFormatId::Iso9660 | ArchiveFormatId::Udf => {
            prefix.len() < 0x8006
                || prefix.get(0x8001..0x8006) == Some(b"CD001")
                || prefix.get(0x8001..0x8006) == Some(b"BEA01")
        }
        ArchiveFormatId::Cab => prefix.starts_with(b"MSCF"),
        ArchiveFormatId::Msi => prefix.starts_with(b"\xD0\xCF\x11\xE0"),
        ArchiveFormatId::Deb => prefix.starts_with(b"!<arch>\n"),
        ArchiveFormatId::Rpm => prefix.starts_with(b"\xED\xAB\xEE\xDB"),
        ArchiveFormatId::Wim => prefix.starts_with(b"MSWIM\x00\x00\x00"),
        ArchiveFormatId::SquashFs => prefix.starts_with(b"hsqs"),
        ArchiveFormatId::AppImage => prefix.starts_with(b"\x7FELF"),
    }
}

/// Finds the first offset of `needle` inside `haystack`.
#[must_use]
pub fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn detects_magic_and_compound_formats() {
        assert_eq!(
            detect_format(b"RSRAR\x01\x00\x00xx", Some("vault.tar.zst.rsrar")),
            ArchiveFormatId::TarZstdRsrar
        );
        assert_eq!(
            detect_format(b"\x50\x2A\x4D\x18xxxx", Some("data.tar.zst")),
            ArchiveFormatId::TarZstd
        );
        assert_eq!(
            detect_format(b"PK\x03\x04\x14\x00", Some("wrong.txt")),
            ArchiveFormatId::Zip
        );
        assert_eq!(
            detect_format(b"Rar!\x1A\x07\x01\x00", None),
            ArchiveFormatId::Rar5
        );
        assert_eq!(
            detect_format(b"Rar!\x1A\x07\x00", None),
            ArchiveFormatId::Rar4
        );
        assert_eq!(
            detect_format(b"7z\xBC\xAF\x27\x1C", None),
            ArchiveFormatId::SevenZ
        );
    }
}
