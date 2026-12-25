//! Smart Compression codec router: magic-byte media detector + Shannon entropy estimator.

/// Routing decision computed before compressing a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionAdvice {
    /// Already compressed or high-entropy random/encrypted payload -> store with level 0.
    Store,
    /// Executable binary (`PE`/`ELF`/`Mach-O`) -> enable BCJ/ARM64 filter when supported.
    CompressWithBcjFilter,
    /// Normal compressible data (text, source, structured logs).
    CompressNormal,
}

/// Computes Shannon entropy $H(X)$ in bits per byte (`0.0 ..= 8.0`).
pub fn shannon_entropy(sample: &[u8]) -> f64 {
    if sample.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in sample {
        if let Some(slot) = counts.get_mut(b as usize) {
            *slot = slot.saturating_add(1);
        }
    }
    let len = sample.len() as f64;
    let mut entropy = 0.0f64;
    for c in counts {
        if c == 0 {
            continue;
        }
        let p = f64::from(c) / len;
        entropy -= p * p.log2();
    }
    entropy
}

/// Classifies a file from its leading bytes (up to `8 KiB`) and optional midpoint sample.
pub fn analyze_for_compression(head: &[u8], mid: Option<&[u8]>) -> CompressionAdvice {
    if head.len() < 64 {
        return CompressionAdvice::CompressNormal;
    }
    if is_precompressed_magic(head) {
        return CompressionAdvice::Store;
    }
    if is_executable_magic(head) {
        return CompressionAdvice::CompressWithBcjFilter;
    }
    let h_head = shannon_entropy(head);
    if h_head > 7.92 {
        return match mid {
            Some(m) if !m.is_empty() => {
                if shannon_entropy(m) > 7.92 {
                    CompressionAdvice::Store
                } else {
                    CompressionAdvice::CompressNormal
                }
            }
            Some(_) | None => CompressionAdvice::Store,
        };
    }
    CompressionAdvice::CompressNormal
}

fn is_precompressed_magic(b: &[u8]) -> bool {
    b.starts_with(b"\xFF\xD8\xFF") // JPEG
        || b.starts_with(b"\x89PNG\r\n\x1A\n") // PNG
        || b.starts_with(b"GIF87a")
        || b.starts_with(b"GIF89a")
        || (b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP")) // WebP
        || b.starts_with(b"fLaC") // FLAC
        || b.starts_with(b"OggS") // Ogg / Opus / Vorbis
        || b.starts_with(b"ID3") // MP3
        || b.starts_with(b"\xFF\xFB")
        || b.starts_with(b"\x1A\x45\xDF\xA3") // MKV / WebM
        || (b.get(4..8) == Some(b"ftyp")) // MP4 / MOV / AVIF / HEIC
        || b.starts_with(b"PK\x03\x04") // ZIP / DOCX / XLSX / JAR / APK
        || b.starts_with(b"7z\xBC\xAF\x27\x1C") // 7z
        || b.starts_with(b"Rar!\x1A\x07") // RAR
        || b.starts_with(b"\x28\xB5\x2F\xFD") // Zstd
        || b.starts_with(b"\x1F\x8B") // Gzip
        || b.starts_with(b"\xFD7zXZ\x00") // XZ
        || b.starts_with(b"BZh") // BZip2
        || b.starts_with(b"wOF2") // WOFF2
        || b.starts_with(b"RSRAR\x01\x00\x00") // .rsrar encrypted vault
}

fn is_executable_magic(b: &[u8]) -> bool {
    b.starts_with(b"\x7FELF")
        || b.starts_with(b"MZ")
        || b.starts_with(b"\xCF\xFA\xED\xFE") // Mach-O 64 LE
        || b.starts_with(b"\xFE\xED\xFA\xCF") // Mach-O 64 BE
        || b.starts_with(b"\xCA\xFE\xBA\xBE") // Universal Mach-O
}
