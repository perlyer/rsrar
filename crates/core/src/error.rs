//! Error types, security violations, warnings, and standardized CLI exit codes.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Standardized CLI exit codes matching the `rsrar` specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ExitCode {
    Ok = 0,
    PartialWarn = 1,
    UsageErr = 2,
    CorruptData = 3,
    AuthFailed = 4,
    SecurityBlock = 5,
    IoError = 6,
    Unsupported = 7,
    Cancelled = 130,
}

impl ExitCode {
    /// Returns the numeric process exit code.
    #[must_use]
    pub const fn code(self) -> i32 {
        self as i32
    }
}

/// Specific security violation raised by `rsrar-security` or format guards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Error)]
pub enum SecurityViolation {
    #[error("path traversal blocked: {path}")]
    PathTraversal { path: String },
    #[error("control or NUL character in path: {path}")]
    ControlCharInPath { path: String },
    #[error("Unicode BiDi override character blocked in path: {path}")]
    BidiSpoofing { path: String },
    #[error("absolute, drive, or UNC prefix blocked: {path}")]
    ForbiddenPrefix { path: String },
    #[error("NTFS alternate data stream blocked: {path}")]
    AlternateDataStream { path: String },
    #[error("reserved DOS device name blocked: {name}")]
    ReservedDeviceName { name: String },
    #[error("symlink/hardlink escape blocked: {link_path} -> {target}")]
    SymlinkEscape { link_path: String, target: String },
    #[error("overlapping extents zip bomb detected ({overlap_count} overlaps)")]
    OverlappingExtentsZipBomb { overlap_count: usize },
    #[error("compression ratio limit exceeded ({ratio:.1}:1 > {limit}:1)")]
    CompressionRatioExceeded { ratio: f64, limit: u64 },
    #[error("header allocation limit exceeded ({requested} bytes > {limit} bytes)")]
    HeaderAllocationLimit { requested: u64, limit: u64 },
    #[error("extraction write quota exceeded ({written} bytes > {limit} bytes)")]
    WriteQuotaExceeded { written: u64, limit: u64 },
    #[error("insufficient disk space ({available} bytes < {required} bytes)")]
    InsufficientDiskSpace { available: u64, required: u64 },
    #[error("path nesting depth exceeded ({depth} > {limit})")]
    PathDepthExceeded { depth: usize, limit: usize },
    #[error("sandbox violation in worker: {detail}")]
    SandboxViolation { detail: String },
    #[error("insecure CLI flag rejected: {flag}")]
    InsecureFlag { flag: String },
}

/// Non-fatal warnings surfaced during scan or extraction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveWarning {
    pub code: String,
    pub entry: Option<String>,
    pub message: String,
}

impl ArchiveWarning {
    /// Constructs a new structured warning.
    #[must_use]
    pub fn new(code: impl Into<String>, entry: Option<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            entry,
            message: message.into(),
        }
    }
}

/// Unified error type across all `rsrar` crates.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("operation cancelled by user")]
    Cancelled,
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("corrupt archive data: {0}")]
    CorruptData(String),
    #[error("checksum mismatch for {entry}: expected {expected}, actual {actual}")]
    ChecksumMismatch {
        entry: String,
        expected: String,
        actual: String,
    },
    #[error("authentication failed: {0}")]
    AuthFailed(String),
    #[error("password required for encrypted archive")]
    PasswordRequired,
    #[error("security policy blocked operation: {0}")]
    Security(#[from] SecurityViolation),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("remote resource mutated (ETag mismatch): {0}")]
    RemoteResourceMutated(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("unsupported format or feature: {0}")]
    Unsupported(String),
    #[error("entry not found: {0}")]
    NotFound(String),
    #[error("external engine unavailable: {0}")]
    ExternalEngineMissing(String),
    #[error("worker sandbox error: {0}")]
    Worker(String),
    #[error("destination already exists: {0}")]
    AlreadyExists(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl CoreError {
    /// Maps this error to its standardized CLI [`ExitCode`].
    #[must_use]
    pub const fn exit_code(&self) -> ExitCode {
        match self {
            Self::Cancelled => ExitCode::Cancelled,
            Self::InvalidArgument(_) => ExitCode::UsageErr,
            Self::CorruptData(_) | Self::ChecksumMismatch { .. } => ExitCode::CorruptData,
            Self::AuthFailed(_) | Self::PasswordRequired => ExitCode::AuthFailed,
            Self::Security(_) => ExitCode::SecurityBlock,
            Self::Io(_)
            | Self::RemoteResourceMutated(_)
            | Self::Network(_)
            | Self::NotFound(_)
            | Self::AlreadyExists(_)
            | Self::Worker(_)
            | Self::Internal(_) => ExitCode::IoError,
            Self::Unsupported(_) | Self::ExternalEngineMissing(_) => ExitCode::Unsupported,
        }
    }
}
