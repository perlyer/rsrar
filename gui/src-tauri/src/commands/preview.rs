//! Quick Look preview helpers (`syntect`, EXIF/IHDR, binary headers) and content search.

#![allow(clippy::needless_pass_by_value)]

use std::collections::HashMap;
use std::sync::Arc;

use rsrar_core::{ArchiveReader, CancelToken};
use rsrar_vfs::{ContentSearchQuery, search_archive_contents};
use serde::Serialize;

use crate::preview_protocol::{BinaryHeaderInfo, inspect_binary_header};
use crate::state::AppState;
use crate::syntax::{ExifTagDto, HighlightedCodeDto, highlight_code, inspect_image_metadata};

/// Content search hit enriched with VFS navigation IDs (`node_id` and `parent_dir_node`).
#[derive(Debug, Clone, Serialize)]
pub struct ContentSearchHitDto {
    pub entry_index: u32,
    pub node_id: u32,
    pub parent_dir_node: u32,
    pub path: String,
    pub line_number: u64,
    pub snippet: String,
}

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
) -> Result<Vec<ContentSearchHitDto>, String> {
    let (reader, targets, node_map) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let mut targets = Vec::new();
        let mut node_map = HashMap::new();
        for i in 1..sess.index.node_count() {
            let Ok(nid) = u32::try_from(i) else {
                continue;
            };
            let Some(&eidx) = sess.index.entry_indices.get(i) else {
                continue;
            };
            if eidx == u32::MAX {
                continue;
            }
            let parent = sess.index.nodes.get(i).map_or(0, |n| n.parent_idx);
            targets.push((eidx, sess.index.full_path(nid)));
            node_map.insert(eidx, (nid, parent));
        }
        (Arc::clone(&sess.reader), targets, node_map)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let hits = search_archive_contents(
            &*reader,
            &targets,
            &ContentSearchQuery {
                pattern,
                ..Default::default()
            },
            &CancelToken::new(),
        )
        .map_err(|e| e.to_string())?;
        Ok(hits
            .into_iter()
            .map(|h| {
                let (node_id, parent_dir_node) =
                    node_map.get(&h.entry_index).copied().unwrap_or((0, 0));
                ContentSearchHitDto {
                    entry_index: h.entry_index,
                    node_id,
                    parent_dir_node,
                    path: h.path,
                    line_number: h.line_number,
                    snippet: h.snippet,
                }
            })
            .collect())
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
