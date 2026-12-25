//! Native Drag-Out and Live Edit watch/commit commands.

#![allow(clippy::needless_pass_by_value)]

use std::collections::HashMap;
use std::sync::Arc;

use rsrar_core::{CancelToken, LocalFileBackend, StorageBackend};
use rsrar_formats::{open_archive, repack_archive_with_updates};
use rsrar_os_integration::{
    create_drag_session_dir, open_path_in_default_app, select_drag_mode, start_live_edit_watch,
    sweep_stale_drag_sessions,
};
use rsrar_security::{CapStdExtractionSink, ExtractionOptions};
use rsrar_vfs::ArchiveIndex;
use tauri::Emitter;

use super::{SessionMetaDto, session_to_dto};
use crate::state::{AppState, LiveEditEntry};

#[tauri::command]
pub fn start_native_drag_out(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_ids: Vec<u32>,
) -> Result<String, String> {
    let _ = sweep_stale_drag_sessions(std::time::Duration::from_secs(3600));
    let (backend, local_path, session_pw, taint, selected_meta, total_selected) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let expanded = sess.index.collect_subtree_nodes(&node_ids);
        let mut total = 0u64;
        let mut meta = Vec::new();
        for nid in expanded {
            let Some(node) = sess.index.nodes.get(nid as usize) else {
                continue;
            };
            let Some(&entry_idx) = sess.index.entry_indices.get(nid as usize) else {
                continue;
            };
            if entry_idx == u32::MAX {
                continue;
            }
            if (node.flags & rsrar_vfs::FLAG_DIR) == 0 {
                total = total.saturating_add(node.uncompressed_size);
            }
            meta.push((
                entry_idx,
                sess.index.decoded_name(nid),
                node.uncompressed_size,
                node.mtime_unix,
            ));
        }
        (
            Arc::clone(&sess.backend),
            sess.local_path.clone(),
            sess.password.clone(),
            sess.taint.clone(),
            meta,
            total,
        )
    };

    let mode = select_drag_mode(total_selected);
    let indices: Vec<u32> = selected_meta.iter().map(|m| m.0).collect();

    match mode {
        rsrar_os_integration::DragOutMode::FastStaging => {
            let session_dir = create_drag_session_dir().map_err(|e| e.to_string())?;
            let sink = CapStdExtractionSink::new(
                &session_dir,
                ExtractionOptions {
                    taint_origin: taint,
                    ..Default::default()
                },
            )
            .map_err(|e| e.to_string())?;
            let reader = open_archive(backend, local_path.as_deref(), session_pw, None)
                .map_err(|e| e.to_string())?;
            reader
                .extract_entries(
                    &indices,
                    &sink,
                    &rsrar_core::NullProgressSink,
                    &CancelToken::new(),
                )
                .map_err(|e| e.to_string())?;

            let staged_paths: Vec<std::path::PathBuf> = std::fs::read_dir(&session_dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();

            #[cfg(target_os = "macos")]
            {
                let view_ptr = window.ns_view().unwrap_or(std::ptr::null_mut());
                let _ = rsrar_os_integration::start_macos_drag_session(
                    view_ptr,
                    mode,
                    &staged_paths,
                    Vec::new(),
                );
            }
            #[cfg(target_os = "windows")]
            {
                let _ = window;
                let _ = rsrar_os_integration::start_windows_drag_session(
                    mode,
                    staged_paths,
                    Vec::new(),
                    CancelToken::new(),
                );
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            {
                let _ = (window, staged_paths);
            }
            Ok(session_dir.display().to_string())
        }
        rsrar_os_integration::DragOutMode::LazyStream => {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            {
                let promises: Vec<rsrar_os_integration::DragPromiseItem> = selected_meta
                    .into_iter()
                    .map(|(entry_idx, file_name, uncompressed_size, mtime)| {
                        let b = Arc::clone(&backend);
                        let lp = local_path.clone();
                        let pw = session_pw.clone();
                        let t = taint.clone();
                        rsrar_os_integration::DragPromiseItem {
                            file_name,
                            uncompressed_size,
                            mtime_unix: (mtime > 0).then_some(mtime),
                            fulfill_to_dir: Arc::new(move |dest_dir| {
                                let reader =
                                    open_archive(Arc::clone(&b), lp.as_deref(), pw.clone(), None)?;
                                let sink = CapStdExtractionSink::new(
                                    dest_dir,
                                    ExtractionOptions {
                                        taint_origin: t.clone(),
                                        ..Default::default()
                                    },
                                )?;
                                reader.extract_entries(
                                    &[entry_idx],
                                    &sink,
                                    &rsrar_core::NullProgressSink,
                                    &CancelToken::new(),
                                )?;
                                Ok(())
                            }),
                        }
                    })
                    .collect();

                #[cfg(target_os = "macos")]
                {
                    let view_ptr = window.ns_view().unwrap_or(std::ptr::null_mut());
                    let _ = rsrar_os_integration::start_macos_drag_session(
                        view_ptr,
                        mode,
                        &[],
                        promises,
                    );
                }
                #[cfg(target_os = "windows")]
                {
                    let _ = window;
                    let _ = rsrar_os_integration::start_windows_drag_session(
                        mode,
                        Vec::new(),
                        promises,
                        CancelToken::new(),
                    );
                }
                Ok("lazy-promise".to_owned())
            }
            #[cfg(target_os = "linux")]
            {
                let _ = window;
                let staged_dir = create_drag_session_dir().map_err(|e| e.to_string())?;
                let entries: Vec<rsrar_vfs::VirtualDragEntry> = selected_meta
                    .iter()
                    .enumerate()
                    .map(
                        |(i, &(entry_idx, ref name, size, mtime))| rsrar_vfs::VirtualDragEntry {
                            inode: (i as u64) + 2,
                            name: name.clone(),
                            entry_index: entry_idx,
                            size,
                            mtime_unix: mtime,
                            mode: 0o444,
                        },
                    )
                    .collect();
                let b = Arc::clone(&backend);
                let lp = local_path.clone();
                let pw = session_pw.clone();
                let lazy_reader: rsrar_vfs::fuse_mount::linux_mount::LazyEntryReader =
                    Arc::new(move |eidx| {
                        let reader = open_archive(Arc::clone(&b), lp.as_deref(), pw.clone(), None)?;
                        let mut buf = Vec::new();
                        let _ =
                            reader.read_entry_stream(eidx, &mut buf, None, &CancelToken::new())?;
                        Ok(bytes::Bytes::from(buf))
                    });
                let (outcome, maybe_fuse) = rsrar_os_integration::prepare_linux_drag_uri_list(
                    mode,
                    &entries,
                    &staged_dir,
                    lazy_reader,
                )
                .map_err(|e| e.to_string())?;
                if let Some(fuse_sess) = maybe_fuse {
                    state.fuse_sessions.lock().push(fuse_sess);
                }
                Ok(outcome
                    .uri_list
                    .unwrap_or_else(|| staged_dir.display().to_string()))
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
            {
                let _ = (window, backend, local_path, taint, selected_meta, indices);
                Err("lazy drag unsupported on this target".to_owned())
            }
        }
    }
}

#[tauri::command]
pub fn live_edit_open(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_id: u32,
) -> Result<String, String> {
    let (archive_path, file_name, bytes) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let path = sess.index.full_path(node_id);
        let name = sess.index.decoded_name(node_id);
        let entry_idx = sess
            .index
            .entry_indices
            .get(node_id as usize)
            .copied()
            .unwrap_or(node_id);
        let mut buf = Vec::new();
        sess.reader
            .read_entry_stream(
                entry_idx,
                &mut buf,
                Some(32 * 1024 * 1024),
                &CancelToken::new(),
            )
            .map_err(|e| e.to_string())?;
        (path, name, buf)
    };

    let app_handle = app.clone();
    let archive_path_copy = archive_path.clone();
    let watch = start_live_edit_watch(
        session_id,
        node_id,
        archive_path,
        &file_name,
        &bytes,
        move |event| {
            let _ = app_handle.emit("rsrar://live-edit-changed", event);
        },
    )
    .map_err(|e| e.to_string())?;
    let _ = open_path_in_default_app(&watch.temp_file);
    let path_str = watch.temp_file.display().to_string();
    state.live_watchers.lock().push(LiveEditEntry {
        session_id,
        node_id,
        archive_path: archive_path_copy,
        handle: watch,
    });
    Ok(path_str)
}

/// Atomically repacks the session archive with changes from a watched Live Edit temp file.
#[tauri::command]
pub fn live_edit_commit(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_id: u32,
) -> Result<SessionMetaDto, String> {
    let (archive_path, temp_file) = {
        let watchers = state.live_watchers.lock();
        let entry = watchers
            .iter()
            .rev()
            .find(|w| w.session_id == session_id && w.node_id == node_id)
            .ok_or_else(|| "live edit session not found".to_owned())?;
        (entry.archive_path.clone(), entry.handle.temp_file.clone())
    };
    let updated_bytes = std::fs::read(&temp_file).map_err(|e| e.to_string())?;
    let (local_path, session_pw) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let lp = sess
            .local_path
            .clone()
            .ok_or_else(|| "cannot commit Live Edit to a remote archive".to_owned())?;
        (lp, sess.password.clone())
    };

    let mut replacements = HashMap::new();
    replacements.insert(archive_path, updated_bytes);
    repack_archive_with_updates(
        &local_path,
        &replacements,
        &std::collections::HashSet::new(),
        session_pw.as_ref(),
        None,
        &CancelToken::new(),
    )
    .map_err(|e| e.to_string())?;

    let backend: Arc<dyn StorageBackend> =
        Arc::new(LocalFileBackend::open(&local_path).map_err(|e| e.to_string())?);
    let reader = open_archive(Arc::clone(&backend), Some(&local_path), session_pw, None)
        .map_err(|e| e.to_string())?;
    let info = reader.format_info();
    let mut index = ArchiveIndex::new();
    reader
        .scan_entries(
            &mut |entry| {
                index.insert_entry(&entry);
                Ok(())
            },
            &CancelToken::new(),
        )
        .map_err(|e| e.to_string())?;
    index.finalize();

    let mut guard = state.sessions.lock();
    let sess = guard
        .get_mut(&session_id)
        .ok_or_else(|| "session closed".to_owned())?;
    index.active_encoding = sess.index.active_encoding;
    sess.backend = backend;
    sess.reader = Arc::from(reader);
    sess.index = index;
    info.format.display_name().clone_into(&mut sess.format_name);
    sess.comment.clone_from(&info.comment);
    sess.is_solid = info.is_solid;
    sess.is_encrypted = info.has_encrypted_entries || info.is_encrypted_headers;

    Ok(session_to_dto(session_id, sess))
}
