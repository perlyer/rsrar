//! Virtual filesystem viewport (`"RSRV"` binary IPC), folder tree, breadcrumbs, and encoding.

#![allow(clippy::needless_pass_by_value)]

use rsrar_vfs::{
    BreadcrumbNode, EncodingId, EncodingPreviewItem, FilterMode, FolderTreeNode, SortField,
    SortSpec, build_encoding_previews, compute_view_totals, encode_viewport_packet_with_totals,
};
use tauri::Manager;
use tauri::ipc::Response as IpcResponse;

use crate::state::{AppState, ViewportCache, ViewportCacheKey};

/// Zero-JSON binary `"RSRV"` viewport command returning raw bytes via `tauri::ipc::Response`.
///
/// Runs off the IPC thread via `spawn_blocking` and caches sorted/filtered node IDs + totals
/// so scrolling across 2M+ entries runs in `O(limit)`.
#[tauri::command]
pub async fn vfs_get_viewport(
    app: tauri::AppHandle,
    session_id: u32,
    dir_node: u32,
    sort_field: String,
    ascending: bool,
    filter: Option<String>,
    offset: u32,
    limit: u16,
) -> Result<IpcResponse, String> {
    let frame = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let field = match sort_field.as_str() {
            "kind" => SortField::Kind,
            "size" => SortField::Size,
            "compressed" => SortField::Compressed,
            "ratio" => SortField::Ratio,
            "modified" => SortField::Modified,
            "created" => SortField::Created,
            "attrs" => SortField::Attrs,
            "crc32" => SortField::Crc32,
            "method" => SortField::Method,
            _ => SortField::Name,
        };
        let filter_str = filter.unwrap_or_default();
        let trimmed = filter_str.trim();
        let mode = if trimmed.is_empty() {
            FilterMode::None
        } else if let Some(glob) = trimmed.strip_prefix("glob:") {
            FilterMode::Glob(glob.to_owned())
        } else if let Some(rx) = trimmed.strip_prefix("re:") {
            FilterMode::Regex(rx.to_owned())
        } else {
            FilterMode::Fuzzy(trimmed.to_owned())
        };

        let state = app.state::<AppState>();
        let mut guard = state.sessions.lock();
        let sess = guard
            .get_mut(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let key = ViewportCacheKey {
            dir_node,
            filter: trimmed.to_owned(),
            sort_field: field,
            ascending,
            encoding: sess.index.active_encoding,
        };
        let hit = sess.viewport_cache.as_ref().is_some_and(|c| c.key == key);
        if !hit {
            let view_ids = sess
                .index
                .query_view(dir_node, &mode, SortSpec { field, ascending });
            let (total_uncompressed, total_compressed) =
                compute_view_totals(&sess.index, &view_ids);
            sess.viewport_cache = Some(ViewportCache {
                key,
                view_ids,
                total_uncompressed,
                total_compressed,
            });
        }
        let Some(cache) = sess.viewport_cache.as_ref() else {
            return Err("viewport cache missing".to_owned());
        };
        Ok(encode_viewport_packet_with_totals(
            &sess.index,
            &cache.view_ids,
            offset as usize,
            usize::from(limit.min(256)),
            cache.total_uncompressed,
            cache.total_compressed,
        ))
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(IpcResponse::new(frame))
}

#[tauri::command]
pub fn vfs_get_folder_tree(
    state: tauri::State<'_, AppState>,
    session_id: u32,
) -> Result<Vec<FolderTreeNode>, String> {
    let guard = state.sessions.lock();
    let sess = guard
        .get(&session_id)
        .ok_or_else(|| "session not found".to_owned())?;
    Ok(sess.index.folder_tree(5_000))
}

/// Returns clickable breadcrumb chain from root (`0`) down to `dir_node`.
#[tauri::command]
pub fn vfs_get_breadcrumbs(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    dir_node: u32,
) -> Result<Vec<BreadcrumbNode>, String> {
    let guard = state.sessions.lock();
    let sess = guard
        .get(&session_id)
        .ok_or_else(|| "session not found".to_owned())?;
    Ok(sess.index.breadcrumbs(dir_node))
}

#[tauri::command]
pub fn vfs_set_encoding(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    encoding_label: String,
) -> Result<Vec<EncodingPreviewItem>, String> {
    let enc = EncodingId::from_label(&encoding_label).unwrap_or(EncodingId::Utf8);
    let mut guard = state.sessions.lock();
    let sess = guard
        .get_mut(&session_id)
        .ok_or_else(|| "session not found".to_owned())?;
    sess.index.active_encoding = enc;
    sess.viewport_cache = None;
    let samples = sess.index.sample_non_ascii_names(1);
    let first = samples.first().copied().unwrap_or(b"sample.txt");
    Ok(build_encoding_previews(first))
}
