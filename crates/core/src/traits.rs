//! Core traits for storage backends, progress reporting, safe extraction, and archive drivers.

use std::fs::File;
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::error::{ArchiveWarning, CoreError};
use crate::model::{
    ArchiveEntry, ArchiveFormatInfo, ArchiveSummary, ExtractionReport, WriteEntryMeta, WriteSummary,
};

/// Current lifecycle phase reported to progress sinks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationPhase {
    Preparing,
    Scanning,
    Extracting,
    Compressing,
    Verifying,
    FinalizingLinks,
    Committing,
    Completed,
}

/// Thread-safe positional storage abstraction (`pread`, `mmap`, HTTP Range, S3).
pub trait StorageBackend: Send + Sync + 'static {
    /// Total byte length of the archive resource.
    fn len(&self) -> u64;

    /// Returns `true` if the backend has length zero.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns `true` for HTTP/HTTPS/S3 backends.
    fn is_remote(&self) -> bool;

    /// Positional read without mutating a shared cursor.
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] or [`CoreError::Network`] on read failure.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, CoreError>;

    /// Reads exactly `buf.len()` bytes starting at `offset`.
    ///
    /// # Errors
    /// Returns [`CoreError::CorruptData`] on unexpected EOF.
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), CoreError> {
        let mut filled = 0usize;
        while filled < buf.len() {
            let off = offset
                .checked_add(filled as u64)
                .ok_or_else(|| CoreError::CorruptData("read offset overflow".to_owned()))?;
            let Some(tail) = buf.get_mut(filled..) else {
                break;
            };
            let n = self.read_at(off, tail)?;
            if n == 0 {
                return Err(CoreError::CorruptData(format!(
                    "unexpected EOF at offset {off} (need {} more bytes)",
                    tail.len()
                )));
            }
            filled += n;
        }
        Ok(())
    }

    /// Hint to prefetch byte ranges (used by HTTP/S3 coalescing backends).
    ///
    /// # Errors
    /// Returns an error if prefetching fails critically.
    fn prefetch_ranges(&self, _ranges: &[(u64, u64)]) -> Result<(), CoreError> {
        Ok(())
    }

    /// Total physical bytes transferred from disk or network so far.
    fn bytes_transferred(&self) -> u64;

    /// Optional number of remote range requests performed.
    fn remote_requests(&self) -> u64 {
        0
    }
}

/// Positional local file backend using `pread` on Unix and `seek_read` on Windows.
#[derive(Debug)]
pub struct LocalFileBackend {
    file: Arc<File>,
    len: u64,
    transferred: AtomicU64,
}

impl LocalFileBackend {
    /// Opens a file read-only as a positional [`StorageBackend`].
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] if opening or stating the file fails.
    pub fn open(path: &std::path::Path) -> Result<Self, CoreError> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            file: Arc::new(file),
            len,
            transferred: AtomicU64::new(0),
        })
    }

    /// Wraps an already open read-only [`File`].
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] if reading file metadata fails.
    pub fn from_file(file: File) -> Result<Self, CoreError> {
        let len = file.metadata()?.len();
        Ok(Self {
            file: Arc::new(file),
            len,
            transferred: AtomicU64::new(0),
        })
    }
}

impl StorageBackend for LocalFileBackend {
    fn len(&self) -> u64 {
        self.len
    }

    fn is_remote(&self) -> bool {
        false
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, CoreError> {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(&*self.file, buf, offset)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(&*self.file, buf, offset)?;
        self.transferred.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }

    fn bytes_transferred(&self) -> u64 {
        self.transferred.load(Ordering::Relaxed)
    }
}

/// In-memory positional storage backend (useful for nested archives and tests).
#[derive(Debug)]
pub struct MemoryBackend {
    data: Bytes,
    transferred: AtomicU64,
}

impl MemoryBackend {
    /// Wraps a [`Bytes`] buffer.
    #[must_use]
    pub const fn new(data: Bytes) -> Self {
        Self {
            data,
            transferred: AtomicU64::new(0),
        }
    }
}

impl StorageBackend for MemoryBackend {
    fn len(&self) -> u64 {
        self.data.len() as u64
    }

    fn is_remote(&self) -> bool {
        false
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, CoreError> {
        let Ok(start) = usize::try_from(offset) else {
            return Ok(0);
        };
        if start >= self.data.len() {
            return Ok(0);
        }
        let available = self.data.len() - start;
        let to_copy = available.min(buf.len());
        if let (Some(src), Some(dst)) = (
            self.data.get(start..start + to_copy),
            buf.get_mut(..to_copy),
        ) {
            dst.copy_from_slice(src);
            self.transferred
                .fetch_add(to_copy as u64, Ordering::Relaxed);
            Ok(to_copy)
        } else {
            Ok(0)
        }
    }

    fn bytes_transferred(&self) -> u64 {
        self.transferred.load(Ordering::Relaxed)
    }
}

/// Non-blocking progress sink implemented by CLI indicators and GUI channels.
pub trait ProgressSink: Send + Sync {
    fn on_phase_change(&self, phase: OperationPhase);
    fn on_entry_start(&self, index: u32, display_path: &str, total_bytes: u64);
    fn on_bytes_processed(&self, unpacked_delta: u64, packed_delta: u64);
    fn on_warning(&self, index: Option<u32>, warning: ArchiveWarning);
}

/// No-op progress sink.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullProgressSink;

impl ProgressSink for NullProgressSink {
    fn on_phase_change(&self, _phase: OperationPhase) {}
    fn on_entry_start(&self, _index: u32, _display_path: &str, _total_bytes: u64) {}
    fn on_bytes_processed(&self, _unpacked_delta: u64, _packed_delta: u64) {}
    fn on_warning(&self, _index: Option<u32>, _warning: ArchiveWarning) {}
}

/// Capability-safe destination sink implemented by `rsrar-security::CapStdExtractionSink`.
///
/// Format drivers MUST write extracted entries exclusively through this trait.
pub trait SafeEntrySink: Send + Sync {
    /// Creates a sanitized subdirectory inside the extraction root.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`] on unsafe paths or [`CoreError::Io`] on disk errors.
    fn create_dir(&self, decoded_path: &str) -> Result<(), CoreError>;

    /// Extracts a regular file from `reader` through quota checks, taint stamping, and atomic commit.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`], [`CoreError::ChecksumMismatch`], [`CoreError::Cancelled`], or [`CoreError::Io`].
    fn write_file(
        &self,
        entry: &ArchiveEntry,
        decoded_path: &str,
        reader: &mut dyn Read,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError>;

    /// Queues a symlink for phase-2 deferred validation and creation.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`] if the link path itself is invalid.
    fn queue_symlink(&self, decoded_path: &str, target: &str) -> Result<(), CoreError>;

    /// Queues a hardlink for phase-2 deferred validation and creation.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`] if either path is invalid.
    fn queue_hardlink(&self, decoded_path: &str, target_path: &str) -> Result<(), CoreError>;

    /// Validates and commits queued symlinks/hardlinks after all regular files are written.
    ///
    /// # Errors
    /// Returns [`CoreError::Security`] on symlink escape unless explicitly permitted.
    fn finalize_links(&self) -> Result<ExtractionReport, CoreError>;

    /// Rolls back created temporary and extracted files after cancellation.
    fn rollback(&self);
}

/// Unified reader trait for all archive formats.
pub trait ArchiveReader: Send + Sync {
    /// Returns container-level metadata.
    fn format_info(&self) -> ArchiveFormatInfo;

    /// Streams raw entries into `sink` without holding all entries twice in memory.
    ///
    /// # Errors
    /// Returns format, auth, security, or I/O errors.
    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError>;

    /// Extracts a subset of entry indices through `extractor`.
    ///
    /// # Errors
    /// Returns format, auth, security, cancellation, or I/O errors.
    fn extract_entries(
        &self,
        indices: &[u32],
        extractor: &dyn SafeEntrySink,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<ExtractionReport, CoreError>;

    /// Streams a single entry's uncompressed bytes into `writer` (for Quick Look and `rsrar cat`).
    ///
    /// # Errors
    /// Returns format, auth, not-found, cancellation, or I/O errors.
    fn read_entry_stream(
        &self,
        index: u32,
        writer: &mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError>;
}

/// Unified writer trait for archive creation and transactional updates.
pub trait ArchiveWriter: Send {
    /// Adds a single entry from `source`.
    ///
    /// # Errors
    /// Returns format, cancellation, or I/O errors.
    fn add_entry(
        &mut self,
        meta: WriteEntryMeta,
        source: &mut dyn Read,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), CoreError>;

    /// Sets an archive-level comment if supported.
    ///
    /// # Errors
    /// Returns [`CoreError::Unsupported`] if the format does not support comments.
    fn set_comment(&mut self, comment: &str) -> Result<(), CoreError>;

    /// Finalizes headers, trailers, and central directories.
    ///
    /// # Errors
    /// Returns format, cancellation, or I/O errors.
    fn finish(self: Box<Self>, cancel: &CancelToken) -> Result<WriteSummary, CoreError>;
}
