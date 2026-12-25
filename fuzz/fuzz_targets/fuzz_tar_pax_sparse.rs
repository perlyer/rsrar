#![no_main]
use libfuzzer_sys::fuzz_target;
use rsrar_core::CancelToken;
use rsrar_formats::scan_tar_stream;

fuzz_target!(|data: &[u8]| {
    let _ = scan_tar_stream(data, &mut |_| Ok(()), &CancelToken::new());
});
