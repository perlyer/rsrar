//! Core domain types, traits, cancellation tokens, and error model for `rsrar`.
//!
//! This crate has zero dependencies on Tauri, Tokio, or concrete archive codecs.

#![forbid(unsafe_code)]

pub mod cancel;
pub mod error;
pub mod model;
pub mod plan;
pub mod traits;

pub use cancel::{CancelToken, ExecState};
pub use error::{ArchiveWarning, CoreError, ExitCode, SecurityViolation};
pub use model::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveSummary, CompressionMethod,
    EntryChecksum, EntryKind, ExtractionReport, TaintOrigin, WriteEntryMeta, WriteSummary,
};
pub use plan::{
    CompressOpts, ExtractOpts, IoPriority, OperationKind, OperationPlan, OverwritePolicy,
    SandboxMode, SecretSource, ShellDialect, SmartExtractMode,
};
pub use traits::{
    ArchiveReader, ArchiveWriter, LocalFileBackend, MemoryBackend, NullProgressSink,
    OperationPhase, ProgressSink, SafeEntrySink, StorageBackend,
};
