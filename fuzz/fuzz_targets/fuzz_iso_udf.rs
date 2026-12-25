#![no_main]
use std::sync::Arc;
use libfuzzer_sys::fuzz_target;
use rsrar_core::{ArchiveFormatId, ArchiveReader, CancelToken, MemoryBackend};
use rsrar_formats::IsoArchiveReader;

fuzz_target!(|data: &[u8]| {
    let backend = Arc::new(MemoryBackend::new(bytes::Bytes::copy_from_slice(data)));
    let reader = IsoArchiveReader::new(backend, Some("fuzz.iso"), ArchiveFormatId::Iso9660);
    let _ = reader.scan_entries(&mut |_| Ok(()), &CancelToken::new());
});
