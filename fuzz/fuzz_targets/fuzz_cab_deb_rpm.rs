#![no_main]
use std::sync::Arc;
use libfuzzer_sys::fuzz_target;
use rsrar_core::{ArchiveReader, CancelToken, MemoryBackend};
use rsrar_formats::{CabArchiveReader, DebArchiveReader, RpmArchiveReader};

fuzz_target!(|data: &[u8]| {
    let backend = Arc::new(MemoryBackend::new(bytes::Bytes::copy_from_slice(data)));
    let _ = CabArchiveReader::new(Arc::clone(&backend)).scan_entries(&mut |_| Ok(()), &CancelToken::new());
    let _ = DebArchiveReader::new(Arc::clone(&backend)).scan_entries(&mut |_| Ok(()), &CancelToken::new());
    let _ = RpmArchiveReader::new(backend).scan_entries(&mut |_| Ok(()), &CancelToken::new());
});
