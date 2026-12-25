#![no_main]
use std::io::Read;
use libfuzzer_sys::fuzz_target;
use rsrar_crypto::{RsrarDecryptReader, SecretPassword};

fuzz_target!(|data: &[u8]| {
    let pw = SecretPassword::from_bytes(b"fuzz".to_vec());
    if let Ok(mut dec) = RsrarDecryptReader::open(data, &pw, None) {
        let mut out = Vec::new();
        let _ = dec.read_to_end(&mut out);
    }
});
