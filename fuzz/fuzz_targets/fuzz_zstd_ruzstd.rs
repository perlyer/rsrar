#![no_main]
use std::io::Read;
use libfuzzer_sys::fuzz_target;
use rsrar_formats::open_zstd_decoder;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut r) = open_zstd_decoder(std::io::Cursor::new(data.to_vec())) {
        let mut buf = [0u8; 4096];
        let _ = r.read(&mut buf);
    }
});
