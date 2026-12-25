//! Zero-trust security engine for `rsrar`: canonical path sanitization, capability-scoped
//! extraction (`cap-std`), deferred link commits, zip-bomb/quota guards, and MOTW propagation.

#![deny(unsafe_code)]

pub mod path;
pub mod quota;
pub mod sink;
pub mod taint;

pub use path::{MAX_PATH_DEPTH, SafeRelativePath, is_os_junk_path, sanitize_archive_path};
pub use quota::{
    DEFAULT_MAX_HEADER_ALLOC, DEFAULT_MAX_RATIO, ExtentOverlapDetector, QuotaConfig,
    QuotaGuardWriter, try_reserve_header_vec,
};
pub use sink::{CapStdExtractionSink, ExtractionOptions};
pub use taint::{read_taint_origin, stamp_taint_on_file};
