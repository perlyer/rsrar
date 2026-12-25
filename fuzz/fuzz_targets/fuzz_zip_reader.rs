#![no_main]
use std::sync::Arc;
use libfuzzer_sys::fuzz_target;
use rsrar_core::{CancelToken, MemoryBackend};
use rsrar_formats::ZipArchiveReader;

fuzz_target!(|data: &[u8]| {
    let backend = Arc::new(MemoryBackend::new(bytes::Bytes::copy_from_slice(data)));
    if let Ok(reader) = ZipArchiveReader::open(backend, None) {
        let _ = reader.scan_entries(&mut |_| Ok(()), &CancelToken::new());
    }
});
