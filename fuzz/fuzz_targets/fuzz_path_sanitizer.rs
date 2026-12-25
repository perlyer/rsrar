#![no_main]

use libfuzzer_sys::fuzz_target;
use rsrar_security::{MAX_PATH_DEPTH, sanitize_archive_path};

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data)
        && let Ok(safe) = sanitize_archive_path(input)
    {
        assert!(safe.components().len() <= MAX_PATH_DEPTH);
        for seg in safe.components() {
            assert!(!seg.is_empty());
            assert_ne!(seg, "..");
            assert_ne!(seg, ".");
            assert!(!seg.contains('/'));
            assert!(!seg.contains('\\'));
            assert!(!seg.contains(':'));
            assert!(!seg.contains('\0'));
        }
    }
});
