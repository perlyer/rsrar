//! Native Drag-Out and Live Edit watch/commit commands.

#![allow(clippy::needless_pass_by_value)]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rsrar_core::{
    CancelToken, CoreError, LocalFileBackend, OverwritePolicy, SafeEntrySink, StorageBackend,
    TaintOrigin,
};
use rsrar_crypto::SecretPassword;
use rsrar_formats::{open_archive, repack_archive_with_updates};
use rsrar_os_integration::{
    DragOutMode, create_drag_session_dir, create_live_edit_sandbox_dir, open_path_in_default_app,
    select_drag_mode, sweep_stale_drag_sessions, watch_live_edit_file,
};
use rsrar_security::{CapStdExtractionSink, ExtractionOptions, QuotaConfig, sanitize_archive_path};
use tauri::Emitter;

use super::settings::AppSettingsDto;
use super::{SessionMetaDto, session_to_dto};
use crate::state::{AppState, LiveEditEntry};

#[cfg(any(target_os = "macos", target_os = "windows"))]
const LAZY_READ_BYTES_CAP: u64 = 64 * 1024 * 1024;

fn build_drag_extraction_sink(
    dest_dir: &Path,
    cfg: &AppSettingsDto,
    taint: Option<TaintOrigin>,
    compressed_len: u64,
    strip_components: u32,
) -> Result<CapStdExtractionSink, CoreError> {
    let sink = CapStdExtractionSink::new(
        dest_dir,
        ExtractionOptions {
            strip_components,
            skip_os_junk: cfg.skip_os_junk,
            preserve_motw: cfg.preserve_motw,
            allow_unsafe_links: cfg.allow_unsafe_links,
            preserve_permissions: cfg.preserve_permissions,
            taint_origin: taint,
            quota: QuotaConfig {
                max_ratio: cfg.zip_bomb_max_ratio,
                free_space_reserve: cfg.free_space_reserve_mb.saturating_mul(1024 * 1024),
                ..Default::default()
            },
            ..Default::default()
        },
    )?;
    sink.set_compressed_hint(compressed_len);
    Ok(sink)
}

#[allow(clippy::too_many_arguments)]
fn stage_entries_to_dir(
    dest_dir: &Path,
    backend: &Arc<dyn StorageBackend>,
    open_hint: Option<&Path>,
    session_pw: Option<SecretPassword>,
    cfg: &AppSettingsDto,
    taint: Option<TaintOrigin>,
    selected_meta: &[SelectedEntryMeta],
    strip_components: u32,
) -> Result<(), CoreError> {
    let sink = build_drag_extraction_sink(dest_dir, cfg, taint, backend.len(), strip_components)?;
    let mut indices = Vec::new();
    for item in selected_meta {
        if item.is_dir {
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
        let reader = open_archive(Arc::clone(backend), open_hint, session_pw, None)?;
        if let Err(err) = reader.extract_entries(
            &indices,
            &sink,
            &rsrar_core::NullProgressSink,
            &CancelToken::new(),
        ) {
            sink.rollback();
            return Err(err);
        }
    }
    Ok(())
}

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

    let (backend, open_hint, session_pw, taint, root_paths, selected_meta, total_selected, has_dir) = {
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
            sess.name_hint.clone().or_else(|| sess.local_path.clone()),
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
                    let cfg = super::settings::settings_get();
                    stage_entries_to_dir(
                        &session_dir,
                        &backend,
                        open_hint.as_deref(),
                        session_pw,
                        &cfg,
                        taint,
                        &selected_meta,
                        0,
                    )
                    .map_err(|e| e.to_string())?;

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
                let cfg = super::settings::settings_get();
                let promises: Vec<rsrar_os_integration::DragPromiseItem> = selected_meta
                    .into_iter()
                    .map(|item| {
                        let b = Arc::clone(&backend);
                        let hint = open_hint.clone();
                        let pw = session_pw.clone();
                        let t = taint.clone();
                        let cfg_clone = cfg.clone();
                        let entry_idx = item.entry_idx;
                        let is_dir = item.is_dir;
                        let uncompressed_size = item.uncompressed_size;
                        let mtime_unix = (item.mtime_unix > 0).then_some(item.mtime_unix);
                        let rel_path = item.rel_path;
                        let full_segs = item.full_path.split('/').filter(|s| !s.is_empty()).count();
                        let rel_segs = rel_path.split('/').filter(|s| !s.is_empty()).count();
                        let strip_components =
                            u32::try_from(full_segs.saturating_sub(rel_segs)).unwrap_or(0);

                        // Only offer in-memory `read_bytes` below 64 MiB; larger files stream via
                        // disk-backed `SHCreateStreamOnFileEx` + `fulfill_to_dir` on Windows.
                        let read_bytes: Option<rsrar_os_integration::ReadPromiseBytesFn> = if is_dir
                            || entry_idx == u32::MAX
                            || uncompressed_size > LAZY_READ_BYTES_CAP
                        {
                            None
                        } else {
                            let b = Arc::clone(&b);
                            let hint = hint.clone();
                            let pw = pw.clone();
                            Some(Arc::new(move || {
                                let reader = open_archive(
                                    Arc::clone(&b),
                                    hint.as_deref(),
                                    pw.clone(),
                                    None,
                                )?;
                                let mut buf = Vec::new();
                                let _ = reader.read_entry_stream(
                                    entry_idx,
                                    &mut buf,
                                    Some(LAZY_READ_BYTES_CAP.saturating_add(1)),
                                    &CancelToken::new(),
                                )?;
                                if (buf.len() as u64) > LAZY_READ_BYTES_CAP {
                                    return Err(CoreError::Security(
                                        rsrar_core::SecurityViolation::WriteQuotaExceeded {
                                            written: buf.len() as u64,
                                            limit: LAZY_READ_BYTES_CAP,
                                        },
                                    ));
                                }
                                Ok(buf)
                            }))
                        };

                        let rel_for_fulfill = rel_path.clone();
                        let fulfill_to_dir: rsrar_os_integration::FulfillPromiseFn =
                            Arc::new(move |dest_dir| {
                                let sink = build_drag_extraction_sink(
                                    dest_dir,
                                    &cfg_clone,
                                    t.clone(),
                                    b.len(),
                                    strip_components,
                                )?;
                                if is_dir {
                                    return sink.create_dir(&rel_for_fulfill);
                                }
                                if entry_idx == u32::MAX {
                                    return Ok(());
                                }
                                let reader = open_archive(
                                    Arc::clone(&b),
                                    hint.as_deref(),
                                    pw.clone(),
                                    None,
                                )?;
                                if let Err(err) = reader.extract_entries(
                                    &[entry_idx],
                                    &sink,
                                    &rsrar_core::NullProgressSink,
                                    &CancelToken::new(),
                                ) {
                                    sink.rollback();
                                    return Err(err);
                                }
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
                let hint = open_hint.clone();
                let pw = session_pw.clone();
                let lazy_reader: rsrar_vfs::fuse_mount::linux_mount::LazyEntryReader =
                    Arc::new(move |eidx| {
                        let reader =
                            open_archive(Arc::clone(&b), hint.as_deref(), pw.clone(), None)?;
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
                    // FUSE unavailable: stage selected files off the Tokio reactor thread.
                    let stage_dir_bg = staged_dir.clone();
                    let b_bg = Arc::clone(&backend);
                    let hint_bg = open_hint.clone();
                    let pw_bg = session_pw.clone();
                    let cfg_bg = super::settings::settings_get();
                    tauri::async_runtime::spawn_blocking(move || {
                        stage_entries_to_dir(
                            &stage_dir_bg,
                            &b_bg,
                            hint_bg.as_deref(),
                            pw_bg,
                            &cfg_bg,
                            taint,
                            &selected_meta,
                            0,
                        )
                        .map_err(|e| e.to_string())
                    })
                    .await
                    .map_err(|e| format!("linux drag staging task failed: {e}"))??;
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
                    window, backend, open_hint, taint, root_paths, has_dir, drag_guard,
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
    let (reader, entry_idx, archive_path, file_name, taint, compressed_len) = {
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
        (
            Arc::clone(&sess.reader),
            entry_idx,
            path,
            name,
            sess.taint.clone(),
            sess.backend.len(),
        )
    };

    let cfg = super::settings::settings_get();
    let (path_str, watch, archive_path_copy) = tauri::async_runtime::spawn_blocking(move || {
        let sandbox_dir = create_live_edit_sandbox_dir().map_err(|e| e.to_string())?;
        let strip = sanitize_archive_path(&archive_path)
            .ok()
            .and_then(|s| u32::try_from(s.components().len().saturating_sub(1)).ok())
            .unwrap_or(0);
        let sink = CapStdExtractionSink::new(
            &sandbox_dir,
            ExtractionOptions {
                overwrite: OverwritePolicy::Always,
                strip_components: strip,
                skip_os_junk: false,
                preserve_motw: cfg.preserve_motw,
                allow_unsafe_links: false,
                preserve_permissions: cfg.preserve_permissions,
                taint_origin: taint,
                quota: QuotaConfig {
                    max_ratio: cfg.zip_bomb_max_ratio,
                    free_space_reserve: cfg.free_space_reserve_mb.saturating_mul(1024 * 1024),
                    ..Default::default()
                },
            },
        )
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&sandbox_dir);
            e.to_string()
        })?;
        sink.set_compressed_hint(compressed_len);
        if let Err(err) = reader.extract_entries(
            &[entry_idx],
            &sink,
            &rsrar_core::NullProgressSink,
            &CancelToken::new(),
        ) {
            sink.rollback();
            let _ = std::fs::remove_dir_all(&sandbox_dir);
            return Err(err.to_string());
        }

        let safe_name = Path::new(&file_name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("edited.bin");
        let candidate = sandbox_dir.join(safe_name);
        let temp_file = if candidate.is_file() {
            candidate
        } else {
            find_first_extracted_file(&sandbox_dir).ok_or_else(|| {
                let _ = std::fs::remove_dir_all(&sandbox_dir);
                "extracted live-edit file not found in sandbox".to_owned()
            })?
        };

        let app_handle = app.clone();
        let archive_path_copy = archive_path.clone();
        let watch = watch_live_edit_file(
            session_id,
            node_id,
            archive_path,
            sandbox_dir.clone(),
            temp_file,
            move |event| {
                let _ = app_handle.emit("rsrar://live-edit-changed", event);
            },
        )
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&sandbox_dir);
            e.to_string()
        })?;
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

fn find_first_extracted_file(root: &Path) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                return Some(p);
            }
            if p.is_dir() {
                stack.push(p);
            }
        }
    }
    None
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
    // Reject remote or multi-volume archives BEFORE removing the live session from `state.sessions`.
    let sess = {
        let mut guard = state.sessions.lock();
        let Some(existing) = guard.get(&session_id) else {
            return Err("session not found".to_owned());
        };
        if existing.local_path.is_none() {
            return Err("cannot commit Live Edit to a remote archive".to_owned());
        }
        if existing.is_multivolume {
            return Err("cannot commit Live Edit to a multi-volume archive".to_owned());
        }
        guard
            .remove(&session_id)
            .ok_or_else(|| "session not found".to_owned())?
    };
    let local_path = sess.local_path.clone().unwrap_or_default();
    let session_pw = sess.password.clone();
    let active_encoding = sess.index.active_encoding;
    let source = sess.source.clone();
    let name_hint = sess.name_hint.clone();
    let volume_paths = sess.volume_paths.clone();
    let taint = sess.taint.clone();

    // Drop open reader/backend handles before invoking `repack_archive_with_updates` (Windows sharing).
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
            let mut index =
                super::session::index_archive_reader(&*reader, false).map_err(|e| e.to_string())?;
            index.active_encoding = active_encoding;
            Ok(crate::state::ArchiveSession {
                source,
                local_path: Some(local_path),
                name_hint,
                volume_paths,
                is_multivolume: false,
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
