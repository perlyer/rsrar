//! Zip-bomb detection, overlapping-extent checks, memory header caps, and write quotas.

use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rsrar_core::{CoreError, SecurityViolation};

/// Default upper bound for any single archive header allocation (`64 MiB`).
pub const DEFAULT_MAX_HEADER_ALLOC: usize = 64 * 1024 * 1024;

/// Default compression ratio threshold (`1000:1`) checked after `64 MiB` unpacked.
pub const DEFAULT_MAX_RATIO: u64 = 1_000;

/// Minimum unpacked bytes before checking the dynamic compression ratio.
const RATIO_WARMUP_BYTES: u64 = 64 * 1024 * 1024;

/// Default reserve kept free on the target filesystem (`512 MiB`).
const DEFAULT_FREE_SPACE_RESERVE: u64 = 512 * 1024 * 1024;

/// Safely reserves vector capacity up to `limit` bytes, preventing OOM DoS from bogus headers.
///
/// # Errors
/// Returns [`CoreError::Security`] if the requested capacity exceeds `limit` or allocation fails.
pub fn try_reserve_header_vec<T>(count: usize, limit_bytes: usize) -> Result<Vec<T>, CoreError> {
    let item_size = std::mem::size_of::<T>().max(1);
    let requested =
        count
            .checked_mul(item_size)
            .ok_or(SecurityViolation::HeaderAllocationLimit {
                requested: u64::MAX,
                limit: limit_bytes as u64,
            })?;
    if requested > limit_bytes {
        return Err(SecurityViolation::HeaderAllocationLimit {
            requested: requested as u64,
            limit: limit_bytes as u64,
        }
        .into());
    }
    let mut vec = Vec::new();
    vec.try_reserve_exact(count)
        .map_err(|_| SecurityViolation::HeaderAllocationLimit {
            requested: requested as u64,
            limit: limit_bytes as u64,
        })?;
    Ok(vec)
}

/// Detects non-overlapping-illusion / overlapping-extent zip bombs (such as `zbsm.zip`).
#[derive(Debug, Default)]
pub struct ExtentOverlapDetector {
    intervals: Vec<(u64, u64)>,
}

impl ExtentOverlapDetector {
    /// Creates an empty detector.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            intervals: Vec::new(),
        }
    }

    /// Registers a compressed byte range `[start, end)`.
    pub fn record(&mut self, start: u64, len: u64) {
        if len == 0 {
            return;
        }
        let end = start.saturating_add(len);
        self.intervals.push((start, end));
    }

    /// Sorts intervals and rejects archives where distinct entries share overlapping payloads.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`] with [`SecurityViolation::OverlappingExtentsZipBomb`].
    pub fn validate(&mut self) -> Result<(), CoreError> {
        if self.intervals.len() < 2 {
            return Ok(());
        }
        self.intervals
            .sort_unstable_by_key(|&(start, end)| (start, end));
        let mut max_end = 0u64;
        let mut overlaps = 0usize;
        for (i, &(start, end)) in self.intervals.iter().enumerate() {
            if i > 0 && start < max_end {
                overlaps += 1;
            }
            if end > max_end {
                max_end = end;
            }
        }
        if overlaps > 0 {
            return Err(SecurityViolation::OverlappingExtentsZipBomb {
                overlap_count: overlaps,
            }
            .into());
        }
        Ok(())
    }
}

/// Shared extraction quota configuration.
#[derive(Debug, Clone)]
pub struct QuotaConfig {
    pub max_total_bytes: Option<u64>,
    pub max_ratio: u64,
    pub free_space_reserve: u64,
    pub ratio_warmup_bytes: u64,
}

impl Default for QuotaConfig {
    fn default() -> Self {
        Self {
            max_total_bytes: None,
            max_ratio: DEFAULT_MAX_RATIO,
            free_space_reserve: DEFAULT_FREE_SPACE_RESERVE,
            ratio_warmup_bytes: RATIO_WARMUP_BYTES,
        }
    }
}

/// Shared atomic counters tracking total unpacked bytes across parallel workers.
#[derive(Debug, Default)]
pub struct QuotaCounters {
    total_written: AtomicU64,
    total_compressed_hint: AtomicU64,
}

impl QuotaCounters {
    /// Creates zeroed counters.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            total_written: AtomicU64::new(0),
            total_compressed_hint: AtomicU64::new(0),
        }
    }

    /// Adds the archive's total compressed size hint (used for ratio checking).
    pub fn set_compressed_hint(&self, bytes: u64) {
        self.total_compressed_hint.store(bytes, Ordering::Relaxed);
    }

    /// Returns total bytes written so far.
    #[must_use]
    pub fn total_written(&self) -> u64 {
        self.total_written.load(Ordering::Relaxed)
    }

    /// Records `delta` written bytes and verifies quotas.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`] if total write or compression ratio limit is exceeded.
    pub fn charge(&self, delta: u64, cfg: &QuotaConfig) -> Result<(), CoreError> {
        let written = self
            .total_written
            .fetch_add(delta, Ordering::Relaxed)
            .saturating_add(delta);
        if let Some(limit) = cfg.max_total_bytes
            && written > limit
        {
            return Err(SecurityViolation::WriteQuotaExceeded { written, limit }.into());
        }
        let packed = self.total_compressed_hint.load(Ordering::Relaxed);
        if packed > 0 && written >= cfg.ratio_warmup_bytes {
            let ratio = written as f64 / packed as f64;
            if ratio > cfg.max_ratio as f64 {
                return Err(SecurityViolation::CompressionRatioExceeded {
                    ratio,
                    limit: cfg.max_ratio,
                }
                .into());
            }
        }
        Ok(())
    }
}

/// Streaming writer enforcing extraction byte and compression-ratio quotas.
pub struct QuotaGuardWriter<W: Write> {
    inner: W,
    counters: Arc<QuotaCounters>,
    config: QuotaConfig,
}

impl<W: Write> std::fmt::Debug for QuotaGuardWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuotaGuardWriter")
            .field("written", &self.counters.total_written())
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl<W: Write> QuotaGuardWriter<W> {
    /// Wraps `inner` with shared quota accounting.
    #[must_use]
    pub fn new(inner: W, counters: Arc<QuotaCounters>, config: QuotaConfig) -> Self {
        Self {
            inner,
            counters,
            config,
        }
    }

    /// Consumes the guard and returns the underlying writer.
    #[must_use]
    pub fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> Write for QuotaGuardWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.counters
            .charge(n as u64, &self.config)
            .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e))?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Best-effort query for available bytes on the filesystem containing `dir`.
#[must_use]
pub fn available_disk_space(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(dir.as_os_str().as_bytes()).ok()?;
        #[allow(unsafe_code)]
        // SAFETY: `statvfs` is a plain C struct where all-zero bytes is a valid initial state.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        #[allow(unsafe_code)]
        // SAFETY: `c_path` is a valid NUL-terminated path and `stat` is a writable `statvfs` struct.
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &raw mut stat) };
        if rc == 0 {
            let frsize = if stat.f_frsize > 0 {
                stat.f_frsize
            } else {
                stat.f_bsize
            };
            #[allow(clippy::useless_conversion)]
            let avail_blocks = u64::from(stat.f_bavail);
            #[allow(clippy::useless_conversion)]
            let block_bytes = u64::from(frsize);
            Some(avail_blocks.saturating_mul(block_bytes))
        } else {
            None
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        #[allow(unsafe_code)]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                directory: *const u16,
                free_bytes_available: *mut u64,
                total_bytes: *mut u64,
                total_free_bytes: *mut u64,
            ) -> i32;
        }
        let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
        wide.push(0);
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        #[allow(unsafe_code)]
        // SAFETY: `wide` is NUL-terminated UTF-16 and output pointers reference valid stack `u64`s.
        let rc = unsafe {
            GetDiskFreeSpaceExW(wide.as_ptr(), &raw mut avail, &raw mut total, &raw mut free)
        };
        (rc != 0).then_some(avail)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = dir;
        None
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn overlap_detector_blocks_zbsm_pattern() {
        let mut det = ExtentOverlapDetector::new();
        det.record(100, 500);
        det.record(600, 200);
        assert!(det.validate().is_ok());

        det.record(250, 100);
        assert!(matches!(
            det.validate(),
            Err(CoreError::Security(
                SecurityViolation::OverlappingExtentsZipBomb { overlap_count: 1 }
            ))
        ));
    }

    #[test]
    fn ratio_guard_triggers_above_limit() {
        let counters = Arc::new(QuotaCounters::new());
        counters.set_compressed_hint(1_000);
        let cfg = QuotaConfig {
            max_total_bytes: None,
            max_ratio: 100,
            free_space_reserve: 0,
            ratio_warmup_bytes: 10_000,
        };
        assert!(counters.charge(50_000, &cfg).is_ok());
        assert!(matches!(
            counters.charge(60_000, &cfg),
            Err(CoreError::Security(
                SecurityViolation::CompressionRatioExceeded { .. }
            ))
        ));
    }

    #[test]
    fn header_reserve_caps_allocation() {
        let err = try_reserve_header_vec::<u64>(100_000_000, DEFAULT_MAX_HEADER_ALLOC).unwrap_err();
        assert!(matches!(
            err,
            CoreError::Security(SecurityViolation::HeaderAllocationLimit { .. })
        ));
    }
}
