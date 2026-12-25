//! Tauri v2 IPC command surface split by feature domain:
//! `session`, `vfs`, `tasks`, `preview`, `drag_live`, `tools`, and `dialogs`.

// `#[tauri::command]` macro generates handlers taking owned deserialized args and `State<'_, T>`.
#![allow(clippy::needless_pass_by_value)]

pub mod dialogs;
pub mod drag_live;
pub mod preview;
pub mod queue;
pub mod session;
pub mod settings;
pub mod tasks;
pub mod tools;
pub mod vfs;

use serde::{Deserialize, Serialize};

use crate::state::ArchiveSession;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMetaDto {
    pub session_id: u32,
    pub source: String,
    pub format: String,
    pub entry_count: usize,
    pub is_solid: bool,
    pub is_encrypted: bool,
    pub has_taint: bool,
    pub active_encoding: String,
    pub comment: Option<String>,
    pub is_remote: bool,
    pub bytes_transferred: u64,
    pub total_archive_bytes: u64,
    pub traffic_saved_pct: f64,
}

#[derive(Debug, Serialize)]
pub struct DiffReportDto {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliCompressPayload {
    pub inputs: Vec<String>,
    pub output: String,
    pub format: String,
    pub level: u8,
    pub smart_compress: bool,
    pub encrypt: bool,
    pub encrypt_headers: bool,
    pub respect_gitignore: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliExtractPayload {
    pub archive: String,
    pub output_dir: String,
    pub smart_extract: String,
    pub overwrite: String,
    pub preserve_motw: bool,
    pub trash_source: bool,
    #[serde(default)]
    pub inner_paths: Vec<String>,
}

/// Conflict comparison record shown side-by-side before overwriting existing files.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictItemDto {
    pub archive_path: String,
    pub src_size: u64,
    pub dst_size: u64,
    pub src_mtime: i64,
    pub dst_mtime: i64,
    pub identical_blake3: bool,
}

pub(crate) fn session_to_dto(session_id: u32, sess: &ArchiveSession) -> SessionMetaDto {
    let total_bytes = sess.backend.len();
    let transferred = sess.backend.bytes_transferred();
    let saved_pct = if total_bytes > 0 && sess.backend.is_remote() {
        (total_bytes.saturating_sub(transferred) as f64 / total_bytes as f64) * 100.0
    } else {
        0.0
    };
    SessionMetaDto {
        session_id,
        source: sess.source.clone(),
        format: sess.format_name.clone(),
        entry_count: sess.index.node_count().saturating_sub(1),
        is_solid: sess.is_solid,
        is_encrypted: sess.is_encrypted,
        has_taint: sess.taint.is_some(),
        active_encoding: sess.index.active_encoding.code().to_owned(),
        comment: sess.comment.clone(),
        is_remote: sess.backend.is_remote(),
        bytes_transferred: transferred,
        total_archive_bytes: total_bytes,
        traffic_saved_pct: saved_pct,
    }
}
