//! Virtual filesystem viewport (`"RSRV"` binary IPC), folder tree, breadcrumbs, and encoding.

#![allow(clippy::needless_pass_by_value)]

use rsrar_vfs::{
    BreadcrumbNode, EncodingId, EncodingPreviewItem, FilterMode, FolderTreeNode, SortField,
    SortSpec, build_encoding_previews, encode_viewport_packet,
};
use tauri::ipc::Response as IpcResponse;

use crate::state::AppState;

/// Zero-JSON binary `"RSRV"` viewport command returning raw bytes via `tauri::ipc::Response`.
#[tauri::command]
pub fn vfs_get_viewport(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    dir_node: u32,
    sort_field: String,
    ascending: bool,
    filter: Option<String>,
    offset: u32,
    limit: u16,
) -> Result<IpcResponse, String> {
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
    let mode = match filter.as_deref() {
        Some(q) if !q.trim().is_empty() => {
            let trimmed = q.trim();
            if let Some(glob) = trimmed.strip_prefix("glob:") {
                FilterMode::Glob(glob.to_owned())
            } else if let Some(rx) = trimmed.strip_prefix("re:") {
                FilterMode::Regex(rx.to_owned())
            } else {
                FilterMode::Fuzzy(trimmed.to_owned())
            }
        }
        _ => FilterMode::None,
    };
    let guard = state.sessions.lock();
    let sess = guard
        .get(&session_id)
        .ok_or_else(|| "session not found".to_owned())?;
    let ids = sess
        .index
        .query_view(dir_node, &mode, SortSpec { field, ascending });
    let frame = encode_viewport_packet(
        &sess.index,
        &ids,
        offset as usize,
        usize::from(limit.min(256)),
    );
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
    let samples = sess.index.sample_non_ascii_names(1);
    let first = samples.first().copied().unwrap_or(b"sample.txt");
    Ok(build_encoding_previews(first))
}
