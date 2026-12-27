//! Native Drag-Out and Live Edit watch/commit commands.

#![allow(clippy::needless_pass_by_value)]

use std::collections::{HashMap, HashSet};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(any(target_os = "macos", target_os = "windows"))]
use rsrar_core::{ArchiveEntry, CompressionMethod, EntryKind};
use rsrar_core::{CancelToken, LocalFileBackend, SafeEntrySink, StorageBackend};
use rsrar_formats::{open_archive, repack_archive_with_updates};
use rsrar_os_integration::{
    DragOutMode, create_drag_session_dir, open_path_in_default_app, select_drag_mode,
    start_live_edit_watch, sweep_stale_drag_sessions,
};
use rsrar_security::{CapStdExtractionSink, ExtractionOptions, sanitize_archive_path};
use rsrar_vfs::ArchiveIndex;
use tauri::Emitter;

use super::{SessionMetaDto, session_to_dto};
use crate::state::{AppState, LiveEditEntry};

static DRAG_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct DragGuard;

impl Drop for DragGuard {
    fn drop(&mut self) {
        DRAG_IN_PROGRESS.store(false, Ordering::Release);
    }
}

struct SelectedEntryMeta {
    entry_idx: u32,
    rel_path: String,
    full_path: String,
    uncompressed_size: u64,
    mtime_unix: i64,
    is_dir: bool,
}

fn common_parent_prefix(root_full_paths: &[String]) -> Vec<String> {
    let split: Vec<Vec<&str>> = root_full_paths
        .iter()
        .map(|p| {
            let mut segs: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
            if !segs.is_empty() {
                segs.pop();
            }
            segs
        })
        .collect();
    let Some(first) = split.first() else {
        return Vec::new();
    };
    let mut prefix_len = first.len();
    for segs in split.iter().skip(1) {
        prefix_len = prefix_len.min(segs.len());
        let mut matched = 0usize;
        for i in 0..prefix_len {
            if first.get(i) == segs.get(i) {
                matched += 1;
            } else {
                break;
            }
        }
        prefix_len = matched;
    }
    first
        .iter()
        .take(prefix_len)
        .map(|&s| s.to_owned())
        .collect()
}

fn relative_from_prefix(full_path: &str, prefix: &[String]) -> String {
    let segs: Vec<&str> = full_path.split('/').filter(|s| !s.is_empty()).collect();
    if prefix.len() < segs.len()
        && prefix
            .iter()
            .zip(segs.iter())
            .all(|(a, &b)| a.as_str() == b)
    {
        return segs.get(prefix.len()..).unwrap_or(&[]).join("/");
    }
    segs.last().copied().unwrap_or(full_path).to_owned()
}

#[tauri::command]
pub async fn start_native_drag_out(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_ids: Vec<u32>,
) -> Result<String, String> {
    if node_ids.is_empty() {
        return Ok(String::new());
    }
    if DRAG_IN_PROGRESS
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok("busy".to_owned());
    }
    let drag_guard = DragGuard;
    let _ = sweep_stale_drag_sessions(std::time::Duration::from_secs(3600));

    let (
        backend,
        local_path,
        session_pw,
        taint,
        root_paths,
        selected_meta,
        total_selected,
        has_dir,
    ) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;

        let mut root_full_paths = Vec::new();
        let mut any_root_dir = false;
        for &nid in &node_ids {
            if let Some(node) = sess.index.nodes.get(nid as usize) {
                let fp = sess.index.full_path(nid);
                if !fp.is_empty() {
                    if (node.flags & rsrar_vfs::FLAG_DIR) != 0 {
                        any_root_dir = true;
                    }
                    root_full_paths.push(fp);
                }
            }
        }
        let prefix = common_parent_prefix(&root_full_paths);

        let expanded = sess.index.collect_subtree_nodes(&node_ids);
        let mut total = 0u64;
        let mut meta = Vec::new();
        for nid in expanded {
            let Some(node) = sess.index.nodes.get(nid as usize) else {
                continue;
            };
            let entry_idx = sess
                .index
                .entry_indices
                .get(nid as usize)
                .copied()
                .unwrap_or(u32::MAX);
            let is_dir = (node.flags & rsrar_vfs::FLAG_DIR) != 0;
            // Skip synthetic non-directory placeholders (virtual nodes without archive entries).
            if !is_dir && entry_idx == u32::MAX {
                continue;
            }
            let full_path = sess.index.full_path(nid);
            if full_path.is_empty() {
                continue;
            }
            if !is_dir {
                total = total.saturating_add(node.uncompressed_size);
            }
            let rel_path = relative_from_prefix(&full_path, &prefix);
            meta.push(SelectedEntryMeta {
                entry_idx,
                rel_path,
                full_path,
                uncompressed_size: node.uncompressed_size,
                mtime_unix: node.mtime_unix,
                is_dir,
            });
        }
        (
            Arc::clone(&sess.backend),
            sess.local_path.clone(),
            sess.password.clone(),
            sess.taint.clone(),
            root_full_paths,
            meta,
            total,
            any_root_dir,
        )
    };

    if selected_meta.is_empty() {
        return Ok(String::new());
    }

    // Finder handles `NSURL` folders natively with full progress and icons for up to 256 MiB.
    let mode = if cfg!(target_os = "macos") && has_dir && total_selected < 256 * 1024 * 1024 {
        DragOutMode::FastStaging
    } else {
        select_drag_mode(total_selected)
    };

    match mode {
        DragOutMode::FastStaging => {
            let (session_dir, staged_paths) =
                tokio::task::spawn_blocking(move || -> Result<(PathBuf, Vec<PathBuf>), String> {
                    let session_dir = create_drag_session_dir().map_err(|e| e.to_string())?;
                    let compressed_len = backend.len();
                    let cfg = super::settings::settings_get();
                    let sink = CapStdExtractionSink::new(
                        &session_dir,
                        ExtractionOptions {
                            skip_os_junk: cfg.skip_os_junk,
                            preserve_motw: cfg.preserve_motw,
                            allow_unsafe_links: cfg.allow_unsafe_links,
                            preserve_permissions: cfg.preserve_permissions,
                            taint_origin: taint,
                            ..Default::default()
                        },
                    )
                    .map_err(|e| e.to_string())?;
                    sink.set_compressed_hint(compressed_len);

                    let mut indices = Vec::new();
                    for item in &selected_meta {
                        if item.is_dir {
                            // Ensure empty or synthetic folders exist inside the staging root.
                            let _ = sink.create_dir(&item.full_path);
                        }
                        if item.entry_idx != u32::MAX {
                            indices.push(item.entry_idx);
                        }
                    }

                    // Critical guard: never pass an empty slice to `extract_entries`,
                    // because format drivers treat empty `indices` as "extract entire archive".
                    if !indices.is_empty() {
                        indices.sort_unstable();
                        indices.dedup();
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
                    }

                    let mut seen = HashSet::new();
                    let mut staged = Vec::new();
                    for root_fp in &root_paths {
                        if let Ok(safe) = sanitize_archive_path(root_fp) {
                            let p = safe.join_under(&session_dir);
                            if p.exists() && seen.insert(p.clone()) {
                                staged.push(p);
                            }
                        }
                    }
                    if staged.is_empty() {
                        staged = std::fs::read_dir(&session_dir)
                            .into_iter()
                            .flatten()
                            .flatten()
                            .map(|e| e.path())
                            .collect();
                    }
                    Ok((session_dir, staged))
                })
                .await
                .map_err(|e| format!("drag staging task failed: {e}"))??;

            if staged_paths.is_empty() {
                return Ok(String::new());
            }

            let session_dir_str = session_dir.display().to_string();
            let win_handle = window.clone();
            window
                .run_on_main_thread(move || {
                    let _guard = drag_guard;
                    #[cfg(target_os = "macos")]
                    {
                        let view_ptr = win_handle.ns_view().unwrap_or(std::ptr::null_mut());
                        let _ = rsrar_os_integration::start_macos_drag_session(
                            view_ptr,
                            mode,
                            &staged_paths,
                            Vec::new(),
                        );
                    }
                    #[cfg(target_os = "windows")]
                    {
                        let _ = win_handle;
                        let _ = rsrar_os_integration::start_windows_drag_session(
                            mode,
                            staged_paths,
                            Vec::new(),
                            CancelToken::new(),
                        );
                    }
                    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                    {
                        let _ = (win_handle, staged_paths);
                    }
                })
                .map_err(|e| e.to_string())?;

            Ok(session_dir_str)
        }
        DragOutMode::LazyStream => {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            {
                let promises: Vec<rsrar_os_integration::DragPromiseItem> = selected_meta
                    .into_iter()
                    .map(|item| {
                        let b = Arc::clone(&backend);
                        let lp = local_path.clone();
                        let pw = session_pw.clone();
                        let t = taint.clone();
                        let entry_idx = item.entry_idx;
                        let is_dir = item.is_dir;
                        let uncompressed_size = item.uncompressed_size;
                        let mtime_unix = (item.mtime_unix > 0).then_some(item.mtime_unix);
                        let rel_path = item.rel_path;
                        let base_name = rel_path
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or(&rel_path)
                            .to_owned();

                        let read_bytes: Option<rsrar_os_integration::ReadPromiseBytesFn> = if is_dir
                            || entry_idx == u32::MAX
                        {
                            None
                        } else {
                            let b = Arc::clone(&b);
                            let lp = lp.clone();
                            let pw = pw.clone();
                            Some(Arc::new(move || {
                                let reader =
                                    open_archive(Arc::clone(&b), lp.as_deref(), pw.clone(), None)?;
                                let mut buf = Vec::new();
                                let _ = reader.read_entry_stream(
                                    entry_idx,
                                    &mut buf,
                                    None,
                                    &CancelToken::new(),
                                )?;
                                Ok(buf)
                            }))
                        };

                        let base_name_for_fulfill = base_name;
                        let fulfill_to_dir: rsrar_os_integration::FulfillPromiseFn =
                            Arc::new(move |dest_dir| {
                                let sink = CapStdExtractionSink::new(
                                    dest_dir,
                                    ExtractionOptions {
                                        taint_origin: t.clone(),
                                        ..Default::default()
                                    },
                                )?;
                                if is_dir {
                                    return sink.create_dir(&base_name_for_fulfill);
                                }
                                if entry_idx == u32::MAX {
                                    return Ok(());
                                }
                                let reader =
                                    open_archive(Arc::clone(&b), lp.as_deref(), pw.clone(), None)?;
                                let mut buf = Vec::new();
                                let _ = reader.read_entry_stream(
                                    entry_idx,
                                    &mut buf,
                                    None,
                                    &CancelToken::new(),
                                )?;
                                let entry = ArchiveEntry {
                                    index: entry_idx,
                                    raw_path: bytes::Bytes::from(base_name_for_fulfill.clone()),
                                    is_utf8_flagged: true,
                                    kind: EntryKind::File,
                                    uncompressed_size: buf.len() as u64,
                                    compressed_size: buf.len() as u64,
                                    mtime_unix_ns: mtime_unix
                                        .map(|s| i128::from(s) * 1_000_000_000),
                                    ctime_unix_ns: None,
                                    unix_mode: None,
                                    win_attrs: None,
                                    checksum: None,
                                    method: CompressionMethod::Store,
                                    is_encrypted: false,
                                    solid_block_id: None,
                                    header_offset: 0,
                                };
                                let mut cursor = Cursor::new(buf);
                                let _ = sink.write_file(
                                    &entry,
                                    &base_name_for_fulfill,
                                    &mut cursor,
                                    &CancelToken::new(),
                                )?;
                                Ok(())
                            });

                        rsrar_os_integration::DragPromiseItem {
                            file_name: rel_path,
                            is_dir,
                            uncompressed_size,
                            mtime_unix,
                            fulfill_to_dir,
                            read_bytes,
                        }
                    })
                    .collect();

                let win_handle = window.clone();
                window
                    .run_on_main_thread(move || {
                        let _guard = drag_guard;
                        #[cfg(target_os = "macos")]
                        {
                            let view_ptr = win_handle.ns_view().unwrap_or(std::ptr::null_mut());
                            let _ = rsrar_os_integration::start_macos_drag_session(
                                view_ptr,
                                mode,
                                &[],
                                promises,
                            );
                        }
                        #[cfg(target_os = "windows")]
                        {
                            let _ = win_handle;
                            let _ = rsrar_os_integration::start_windows_drag_session(
                                mode,
                                Vec::new(),
                                promises,
                                CancelToken::new(),
                            );
                        }
                    })
                    .map_err(|e| e.to_string())?;

                Ok("lazy-promise".to_owned())
            }
            #[cfg(target_os = "linux")]
            {
                let _ = (window, root_paths, has_dir, drag_guard);
                let staged_dir = create_drag_session_dir().map_err(|e| e.to_string())?;
                let entries: Vec<rsrar_vfs::VirtualDragEntry> = selected_meta
                    .iter()
                    .filter(|item| !item.is_dir && item.entry_idx != u32::MAX)
                    .enumerate()
                    .map(|(i, item)| rsrar_vfs::VirtualDragEntry {
                        inode: (i as u64) + 2,
                        name: item
                            .rel_path
                            .rsplit('/')
                            .next()
                            .unwrap_or(&item.rel_path)
                            .to_owned(),
                        entry_index: item.entry_idx,
                        size: item.uncompressed_size,
                        mtime_unix: item.mtime_unix,
                        mode: 0o444,
                    })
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
                if maybe_fuse.is_none() {
                    // FUSE unavailable: stage selected files into `staged_dir` so `text/uri-list` points to real files.
                    let indices: Vec<u32> = entries.iter().map(|e| e.entry_index).collect();
                    if !indices.is_empty() {
                        let cfg = super::settings::settings_get();
                        let reader = open_archive(
                            Arc::clone(&backend),
                            local_path.as_deref(),
                            session_pw.clone(),
                            None,
                        )
                        .map_err(|e| e.to_string())?;
                        let sink = CapStdExtractionSink::new(
                            &staged_dir,
                            ExtractionOptions {
                                skip_os_junk: cfg.skip_os_junk,
                                preserve_motw: cfg.preserve_motw,
                                allow_unsafe_links: cfg.allow_unsafe_links,
                                preserve_permissions: cfg.preserve_permissions,
                                taint_origin: taint,
                                ..Default::default()
                            },
                        )
                        .map_err(|e| e.to_string())?;
                        sink.set_compressed_hint(backend.len());
                        reader
                            .extract_entries(
                                &indices,
                                &sink,
                                &rsrar_core::NullProgressSink,
                                &CancelToken::new(),
                            )
                            .map_err(|e| e.to_string())?;
                    }
                }
                {
                    let mut fuse = state.fuse_sessions.lock();
                    let now = std::time::Instant::now();
                    fuse.retain(|s| !s.tracker.should_unmount(now));
                    if let Some(fuse_sess) = maybe_fuse {
                        fuse.push(fuse_sess);
                    }
                }
                Ok(outcome
                    .uri_list
                    .unwrap_or_else(|| staged_dir.display().to_string()))
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
            {
                let _ = (
                    window, backend, local_path, taint, root_paths, has_dir, drag_guard,
                );
                Err("lazy drag unsupported on this target".to_owned())
            }
        }
    }
}

#[tauri::command]
pub async fn live_edit_open(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_id: u32,
) -> Result<String, String> {
    let (reader, entry_idx, archive_path, file_name) = {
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
            .ok_or_else(|| "node not found".to_owned())?;
        if entry_idx == u32::MAX {
            return Err("cannot live-edit a folder or virtual entry".to_owned());
        }
        (Arc::clone(&sess.reader), entry_idx, path, name)
    };

    let (path_str, watch, archive_path_copy) = tauri::async_runtime::spawn_blocking(move || {
        let mut buf = Vec::new();
        reader
            .read_entry_stream(entry_idx, &mut buf, None, &CancelToken::new())
            .map_err(|e| e.to_string())?;

        let app_handle = app.clone();
        let archive_path_copy = archive_path.clone();
        let watch = start_live_edit_watch(
            session_id,
            node_id,
            archive_path,
            &file_name,
            &buf,
            move |event| {
                let _ = app_handle.emit("rsrar://live-edit-changed", event);
            },
        )
        .map_err(|e| e.to_string())?;
        open_path_in_default_app(&watch.temp_file).map_err(|e| e.to_string())?;
        let path_str = watch.temp_file.display().to_string();
        Ok::<_, String>((path_str, watch, archive_path_copy))
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut watchers = state.live_watchers.lock();
    watchers.retain(|w| !(w.session_id == session_id && w.node_id == node_id));
    watchers.push(LiveEditEntry {
        session_id,
        node_id,
        archive_path: archive_path_copy,
        handle: watch,
    });
    Ok(path_str)
}

/// Atomically repacks the session archive with changes from a watched Live Edit temp file.
#[tauri::command]
pub async fn live_edit_commit(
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
    // Temporarily remove the session so its open `File` handle is dropped before `rename` on Windows.
    let sess = {
        let mut guard = state.sessions.lock();
        let sess = guard
            .remove(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        if sess.local_path.is_none() {
            guard.insert(session_id, sess);
            return Err("cannot commit Live Edit to a remote archive".to_owned());
        }
        sess
    };
    let local_path = sess.local_path.clone().unwrap_or_default();
    let session_pw = sess.password.clone();
    let active_encoding = sess.index.active_encoding;
    let source = sess.source.clone();
    let name_hint = sess.name_hint.clone();
    let taint = sess.taint.clone();

    // Drop open reader/backend handles before invoking `repack_archive_with_updates`.
    drop(sess);

    let (repack_err, restored_res) = tauri::async_runtime::spawn_blocking(move || {
        let repack_err = match std::fs::read(&temp_file) {
            Ok(updated_bytes) => {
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
                .err()
                .map(|e| e.to_string())
            }
            Err(e) => Some(e.to_string()),
        };

        let reopen = || -> Result<crate::state::ArchiveSession, String> {
            let backend: Arc<dyn StorageBackend> =
                Arc::new(LocalFileBackend::open(&local_path).map_err(|e| e.to_string())?);
            let reader = open_archive(
                Arc::clone(&backend),
                Some(&local_path),
                session_pw.clone(),
                None,
            )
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
            index.active_encoding = active_encoding;
            Ok(crate::state::ArchiveSession {
                source,
                local_path: Some(local_path),
                name_hint,
                backend,
                reader: Arc::from(reader),
                password: session_pw,
                index,
                viewport_cache: None,
                taint,
                is_solid: info.is_solid,
                is_encrypted: info.has_encrypted_entries || info.is_encrypted_headers,
                format_name: info.format.display_name().to_owned(),
                comment: info.comment,
            })
        };

        (repack_err, reopen())
    })
    .await
    .map_err(|e| e.to_string())?;

    let new_sess = restored_res?;
    let dto = session_to_dto(session_id, &new_sess);
    state.sessions.lock().insert(session_id, new_sess);
    if let Some(err_msg) = repack_err {
        return Err(err_msg);
    }
    Ok(dto)
}
