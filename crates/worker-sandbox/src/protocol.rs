//! Length-prefixed `postcard` RPC protocol between host and zero-privilege `rsrar-worker`.

use std::io::{self, Read, Write};

use rsrar_core::{ArchiveWarning, CoreError};
use serde::{Deserialize, Serialize};

/// Maximum single RPC frame size (`64 MiB`).
pub const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// Metadata for a RAR entry returned by `rsrar-worker`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerEntryMeta {
    pub index: u32,
    pub path: String,
    pub raw_path: Vec<u8>,
    pub is_dir: bool,
    pub is_encrypted: bool,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub crc32: Option<u32>,
    pub mtime_unix_sec: Option<i64>,
    pub ctime_unix_sec: Option<i64>,
    pub unix_mode: Option<u32>,
    pub win_attrs: Option<u32>,
}

/// Request sent from host process to `rsrar-worker`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WorkerRequest {
    /// Health check and sandbox status probe.
    Ping,
    /// Inspect RAR entries from an inline byte buffer (or inherited RO stdin/file).
    InspectRarBytes {
        archive_bytes: Vec<u8>,
        password: Option<String>,
    },
    /// Extract selected entry indices from inline RAR bytes, streaming data chunks back.
    ExtractRarBytes {
        archive_bytes: Vec<u8>,
        indices: Vec<u32>,
        password: Option<String>,
    },
    /// Security self-test: attempts an unauthorized file write and TCP socket inside the jail.
    TestSandboxViolation { forbidden_write_path: String },
    /// Cleanly terminate the worker loop.
    Shutdown,
}

/// Structured error category returned by `rsrar-worker` over `postcard` IPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WorkerErrorKind {
    #[default]
    Worker,
    AuthFailed,
    NotFound,
    Corrupt,
}

/// Response frame emitted by `rsrar-worker` to host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WorkerResponse {
    Pong {
        sandbox_active: bool,
        platform: String,
    },
    Entry(WorkerEntryMeta),
    FileBegin {
        index: u32,
        path: String,
        uncompressed_size: u64,
    },
    FileChunk {
        index: u32,
        data: Vec<u8>,
    },
    FileEnd {
        index: u32,
    },
    Warning(ArchiveWarning),
    SandboxTestResult {
        write_blocked: bool,
        write_error: Option<String>,
        network_blocked: bool,
        network_error: Option<String>,
    },
    Completed {
        entries: u32,
        bytes_streamed: u64,
    },
    Error {
        kind: WorkerErrorKind,
        message: String,
    },
}

/// Writes a length-prefixed `postcard` message.
///
/// # Errors
/// Returns [`CoreError`] on serialization overflow or I/O failure.
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, msg: &T) -> Result<(), CoreError> {
    let encoded = postcard::to_stdvec(msg)
        .map_err(|e| CoreError::Worker(format!("postcard encode error: {e}")))?;
    if encoded.len() > MAX_FRAME_BYTES {
        return Err(CoreError::Worker(format!(
            "RPC frame too large: {} bytes",
            encoded.len()
        )));
    }
    let len = u32::try_from(encoded.len())
        .map_err(|_| CoreError::Worker("RPC frame length overflow".to_owned()))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&encoded)?;
    writer.flush()?;
    Ok(())
}

/// Reads a length-prefixed `postcard` message. Returns `Ok(None)` on clean EOF.
///
/// # Errors
/// Returns [`CoreError::Worker`] or [`CoreError::Io`] on truncation or corrupt frame.
pub fn read_frame<R: Read, T: for<'de> Deserialize<'de>>(
    reader: &mut R,
) -> Result<Option<T>, CoreError> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(CoreError::Io(e)),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(CoreError::Worker(format!(
            "incoming RPC frame exceeds cap: {len} bytes"
        )));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload).map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            CoreError::Worker("truncated RPC frame payload".to_owned())
        } else {
            CoreError::Io(e)
        }
    })?;
    let msg = postcard::from_bytes(&payload)
        .map_err(|e| CoreError::Worker(format!("postcard decode error: {e}")))?;
    Ok(Some(msg))
}
