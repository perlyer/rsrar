#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use bytes::Bytes;
use rsrar_core::{ArchiveFormatId, ArchiveReader, CancelToken, MemoryBackend};
use rsrar_crypto::{RsrarDecryptReader, SecretPassword};
use rsrar_formats::{
    CabArchiveReader, DebArchiveReader, IsoArchiveReader, RpmArchiveReader, SevenZArchiveReader,
    ZipArchiveReader, parse_cpio_newc, parse_wim_header, scan_tar_stream,
};

#[test]
fn all_parsers_survive_arbitrary_malformed_inputs_without_panic() {
    let samples: [&[u8]; 6] = [
        b"",
        b"PK\x03\x04\xFF\xFF",
        b"7z\xBC\xAF\x27\x1C\x00\x04",
        b"RSRAR\x01\x00\x00\x01\x00",
        b"070701FFFFFFFF",
        b"MSWIM\x00\x00\x00\x00\x00\x00\x00",
    ];
    let cancel = CancelToken::new();
    let pw = SecretPassword::from_bytes(b"pw".to_vec());
    for raw in samples {
        let backend: Arc<dyn rsrar_core::StorageBackend> =
            Arc::new(MemoryBackend::new(Bytes::copy_from_slice(raw)));
        let _ = ZipArchiveReader::open(Arc::clone(&backend), None);
        let _ = SevenZArchiveReader::open(Arc::clone(&backend), None);
        let _ = scan_tar_stream(raw, &mut |_| Ok(()), &cancel);
        let _ = IsoArchiveReader::new(
            Arc::clone(&backend),
            Some("a.iso"),
            ArchiveFormatId::Iso9660,
        )
        .scan_entries(&mut |_| Ok(()), &cancel);
        let _ = CabArchiveReader::new(Arc::clone(&backend)).scan_entries(&mut |_| Ok(()), &cancel);
        let _ = DebArchiveReader::new(Arc::clone(&backend)).scan_entries(&mut |_| Ok(()), &cancel);
        let _ = RpmArchiveReader::new(backend).scan_entries(&mut |_| Ok(()), &cancel);
        let _ = parse_cpio_newc(raw);
        let _ = parse_wim_header(raw);
        let _ = RsrarDecryptReader::open(raw, &pw, None);
    }
}
