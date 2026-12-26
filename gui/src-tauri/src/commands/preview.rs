//! Quick Look preview helpers (`syntect`, EXIF/IHDR, binary headers) and content search.

#![allow(clippy::needless_pass_by_value)]

use std::sync::Arc;

use rsrar_core::{ArchiveReader, CancelToken};
use rsrar_vfs::{ContentSearchHit, ContentSearchQuery, search_archive_contents};

use crate::preview_protocol::{BinaryHeaderInfo, inspect_binary_header};
use crate::state::AppState;
use crate::syntax::{ExifTagDto, HighlightedCodeDto, highlight_code, inspect_image_metadata};

fn lookup_entry_reader(
    state: &tauri::State<'_, AppState>,
    session_id: u32,
    node_id: u32,
) -> Result<(Arc<dyn ArchiveReader>, u32, String), String> {
    let guard = state.sessions.lock();
    let sess = guard
        .get(&session_id)
        .ok_or_else(|| "session not found".to_owned())?;
    let entry_idx = sess
        .index
        .entry_indices
        .get(node_id as usize)
        .copied()
        .ok_or_else(|| "node not found".to_owned())?;
    if entry_idx == u32::MAX {
        return Err("entry has no backing stream".to_owned());
    }
    let name = sess.index.decoded_name(node_id);
    Ok((Arc::clone(&sess.reader), entry_idx, name))
}

#[tauri::command]
pub async fn search_inside_contents(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    pattern: String,
) -> Result<Vec<ContentSearchHit>, String> {
    let (reader, targets) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let targets: Vec<(u32, String)> = (1..sess.index.node_count())
            .filter_map(|i| {
                let nid = u32::try_from(i).ok()?;
                let eidx = sess.index.entry_indices.get(i).copied()?;
                if eidx == u32::MAX {
                    return None;
                }
                Some((eidx, sess.index.full_path(nid)))
            })
            .collect();
        (Arc::clone(&sess.reader), targets)
    };
    tauri::async_runtime::spawn_blocking(move || {
        search_archive_contents(
            &*reader,
            &targets,
            &ContentSearchQuery {
                pattern,
                ..Default::default()
            },
            &CancelToken::new(),
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn preview_inspect_header(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_id: u32,
) -> Result<BinaryHeaderInfo, String> {
    let (reader, entry_idx, _name) = lookup_entry_reader(&state, session_id, node_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut head = Vec::new();
        let _ = reader
            .read_entry_stream(entry_idx, &mut head, Some(64), &CancelToken::new())
            .map_err(|e| e.to_string())?;
        Ok(inspect_binary_header(&head))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Highlights source code server-side using pure-Rust `syntect 5.3.0`.
#[tauri::command]
pub async fn preview_highlight_code(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_id: u32,
    dark_mode: bool,
    max_bytes: Option<u32>,
) -> Result<HighlightedCodeDto, String> {
    let (reader, entry_idx, name) = lookup_entry_reader(&state, session_id, node_id)?;
    let cap = u64::from(max_bytes.unwrap_or(262_144).clamp(4096, 262_144));
    tauri::async_runtime::spawn_blocking(move || {
        let mut buf = Vec::new();
        let _ = reader
            .read_entry_stream(entry_idx, &mut buf, Some(cap), &CancelToken::new())
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&buf);
        Ok(highlight_code(&name, &text, dark_mode))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Parses safe image dimensions and JPEG EXIF / PNG IHDR metadata.
#[tauri::command]
pub async fn preview_inspect_exif(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_id: u32,
) -> Result<Vec<ExifTagDto>, String> {
    let (reader, entry_idx, _name) = lookup_entry_reader(&state, session_id, node_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut buf = Vec::new();
        let _ = reader
            .read_entry_stream(entry_idx, &mut buf, Some(256 * 1024), &CancelToken::new())
            .map_err(|e| e.to_string())?;
        Ok(inspect_image_metadata(&buf))
    })
    .await
    .map_err(|e| e.to_string())?
}
