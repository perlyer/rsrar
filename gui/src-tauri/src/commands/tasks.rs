//! Background task queue commands (`extract`, `compress`, `test`, `batch_convert`, telemetry).

#![allow(clippy::needless_pass_by_value)]

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::WalkBuilder;
use rsrar_cli::parse_format_flag;
use rsrar_core::{
    IoPriority, LocalFileBackend, OverwritePolicy, ProgressSink, SafeEntrySink, SmartExtractMode,
    StorageBackend, WriteEntryMeta,
};
use rsrar_crypto::{Argon2Params, SecretPassword};
use rsrar_formats::{CreateArchiveParams, create_archive, open_archive};
use rsrar_os_integration::{apply_current_thread_io_priority, expand_user_path, user_home_dir};
use rsrar_scheduler::{
    CompressionAdvice, TransactionalFile, analyze_for_compression, plan_smart_extract,
};
use rsrar_security::{CapStdExtractionSink, ExtractionOptions};

use crate::state::AppState;

#[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
#[tauri::command]
pub fn task_enqueue_extract(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_ids: Vec<u32>,
    output_dir: String,
    smart_extract: String,
    overwrite: String,
    preserve_motw: bool,
    trash_source: bool,
) -> Result<String, String> {
    let has_selection_filter = !node_ids.is_empty();
    let (
        local_path,
        name_hint,
        backend,
        session_pw,
        taint,
        entry_indices,
        paths,
        total_uncompressed,
    ) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let selected_nodes: Vec<u32> = if node_ids.is_empty() {
            (1..sess.index.node_count())
                .filter_map(|i| u32::try_from(i).ok())
                .collect()
        } else {
            sess.index.collect_subtree_nodes(&node_ids)
        };
        let total_uncompressed = selected_nodes.iter().fold(0u64, |acc, &nid| {
            sess.index
                .nodes
                .get(nid as usize)
                .filter(|n| (n.flags & rsrar_vfs::FLAG_DIR) == 0)
                .map_or(acc, |n| acc.saturating_add(n.uncompressed_size))
        });
        let selected: Vec<u32> = if node_ids.is_empty() {
            Vec::new()
        } else {
            sess.index.collect_entry_indices_recursive(&node_ids)
        };
        let all_paths: Vec<String> = (1..sess.index.node_count())
            .map(|i| sess.index.full_path(u32::try_from(i).unwrap_or(0)))
            .collect();
        (
            sess.local_path.clone(),
            sess.name_hint.clone(),
            Arc::clone(&sess.backend),
            sess.password.clone(),
            sess.taint.clone(),
            selected,
            all_paths,
            total_uncompressed,
        )
    };

    let smart_mode = match smart_extract.as_str() {
        "always" => SmartExtractMode::Always,
        "never" => SmartExtractMode::Never,
        _ => SmartExtractMode::Auto,
    };
    let ow = match overwrite.as_str() {
        "skip" => OverwritePolicy::Skip,
        "rename" => OverwritePolicy::Rename,
        "newer" => OverwritePolicy::Newer,
        "fail" => OverwritePolicy::Fail,
        _ => OverwritePolicy::Always,
    };

    let cfg = super::settings::settings_get();
    let ru = super::settings::is_russian_locale(&cfg);
    let prio = super::settings::configured_io_priority(&cfg);
    let label = name_hint
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .map_or_else(
            || {
                if ru {
                    "Извлечение архива".to_owned()
                } else {
                    "Extracting archive".to_owned()
                }
            },
            |n| {
                if ru {
                    format!("Извлечение {n}")
                } else {
                    format!("Extracting {n}")
                }
            },
        );
    let compressed_len = backend.len();
    let progress_total = if total_uncompressed > 0 {
        total_uncompressed
    } else {
        compressed_len
    };
    let handle = state.queue.register(label, progress_total, prio);
    let task_id = handle.id.clone();
    let queue = Arc::clone(&state.queue);
    std::thread::spawn(move || {
        let _ = apply_current_thread_io_priority(prio);
        let res: Result<(), rsrar_core::CoreError> = (|| {
            let reader = open_archive(backend, name_hint.as_deref(), session_pw, None)?;
            let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
            let arc_path = name_hint
                .clone()
                .unwrap_or_else(|| PathBuf::from("archive.zip"));
            let raw_out = expand_user_path(&output_dir);
            let resolved_out = if raw_out.is_relative()
                && std::env::current_dir().is_ok_and(|d| d == Path::new("/"))
            {
                local_path
                    .as_deref()
                    .and_then(Path::parent)
                    .map(PathBuf::from)
                    .or_else(|| user_home_dir().map(|h| h.join("Downloads")))
                    .unwrap_or(raw_out)
            } else {
                raw_out
            };
            let plan = plan_smart_extract(&resolved_out, &arc_path, &refs, smart_mode);
            let sink = CapStdExtractionSink::new(
                &plan.destination,
                ExtractionOptions {
                    overwrite: ow,
                    skip_os_junk: cfg.skip_os_junk,
                    preserve_motw,
                    allow_unsafe_links: cfg.allow_unsafe_links,
                    preserve_permissions: cfg.preserve_permissions,
                    taint_origin: taint,
                    quota: rsrar_security::QuotaConfig {
                        max_ratio: cfg.zip_bomb_max_ratio,
                        free_space_reserve: cfg.free_space_reserve_mb.saturating_mul(1024 * 1024),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
            sink.set_compressed_hint(compressed_len);
            if (!has_selection_filter || !entry_indices.is_empty())
                && let Err(e) = reader.extract_entries(
                    &entry_indices,
                    &sink,
                    &*handle.telemetry,
                    &handle.cancel,
                )
            {
                sink.rollback();
                return Err(e);
            }
            if trash_source
                && let Some(p) = &local_path
                && p.exists()
            {
                let _ = rsrar_os_integration::move_to_trash(p);
            }
            if cfg.open_folder_after_extract {
                super::settings::reveal_local_directory(&plan.destination);
            }
            Ok(())
        })();
        match res {
            Ok(()) => queue.mark_completed(&handle.id),
            Err(e) => queue.mark_failed(&handle.id, e.to_string()),
        }
    });
    Ok(task_id)
}

#[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
#[tauri::command]
pub fn task_enqueue_compress(
    state: tauri::State<'_, AppState>,
    inputs: Vec<String>,
    output: String,
    format: String,
    level: u8,
    smart_compress: bool,
    encrypt: bool,
    encrypt_headers: bool,
    respect_gitignore: bool,
    password: Option<String>,
) -> Result<String, String> {
    let fmt = parse_format_flag(&format).ok_or_else(|| format!("unsupported format: {format}"))?;
    let secret = if encrypt {
        password
            .filter(|s| !s.is_empty())
            .map(SecretPassword::from_string)
    } else {
        None
    };
    let resolved_output = expand_user_path(&output);
    let cfg_now = super::settings::settings_get();
    let ru = super::settings::is_russian_locale(&cfg_now);
    let prio = super::settings::configured_io_priority(&cfg_now);
    let out_label = resolved_output
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&output);
    let handle = state.queue.register(
        if ru {
            format!("Упаковка {out_label}")
        } else {
            format!("Compressing {out_label}")
        },
        0,
        prio,
    );
    let task_id = handle.id.clone();
    let queue = Arc::clone(&state.queue);
    std::thread::spawn(move || {
        let _ = apply_current_thread_io_priority(prio);
        let res: Result<(), rsrar_core::CoreError> = (|| {
            let total_input_bytes: u64 = inputs
                .iter()
                .map(|inp| {
                    let p = expand_user_path(inp);
                    if p.is_file() {
                        p.metadata().map_or(0, |m| m.len())
                    } else if p.is_dir() {
                        WalkBuilder::new(&p)
                            .git_ignore(respect_gitignore)
                            .hidden(false)
                            .build()
                            .flatten()
                            .filter(|e| e.path().is_file())
                            .fold(0u64, |acc, e| {
                                acc.saturating_add(e.metadata().map_or(0, |m| m.len()))
                            })
                    } else {
                        0
                    }
                })
                .fold(0u64, u64::saturating_add);
            handle.telemetry.set_total_bytes(total_input_bytes);
            if let Some(parent) = resolved_output.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            let (file, tx) = TransactionalFile::create(&resolved_output)?;
            let mut writer = create_archive(
                file,
                &CreateArchiveParams {
                    format: fmt,
                    method: None,
                    level: Some(level),
                    password: secret.as_ref(),
                    keyfile: None,
                    encrypt_headers,
                    argon2: Argon2Params::default(),
                },
            )?;
            for inp in inputs {
                let p = expand_user_path(&inp);
                if p.is_file() {
                    let name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("file.bin")
                        .to_owned();
                    add_file_entry(
                        &mut *writer,
                        &p,
                        name,
                        smart_compress,
                        &*handle.telemetry,
                        &handle.cancel,
                    )?;
                } else if p.is_dir() {
                    let root_name = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("dir")
                        .to_owned();
                    let walker = WalkBuilder::new(&p)
                        .git_ignore(respect_gitignore)
                        .hidden(false)
                        .build();
                    for item in walker {
                        handle.cancel.check_or_wait()?;
                        let Ok(entry) = item else {
                            continue;
                        };
                        let ep = entry.path();
                        let Ok(rel) = ep.strip_prefix(&p) else {
                            continue;
                        };
                        if rel.as_os_str().is_empty() {
                            continue;
                        }
                        let arc_name =
                            format!("{root_name}/{}", rel.to_string_lossy().replace('\\', "/"));
                        if ep.is_dir() {
                            writer.add_entry(
                                WriteEntryMeta {
                                    archive_path: arc_name,
                                    is_dir: true,
                                    size_hint: Some(0),
                                    mtime_unix_sec: None,
                                    unix_mode: Some(0o755),
                                    symlink_target: None,
                                    force_store: false,
                                },
                                &mut &[][..],
                                &*handle.telemetry,
                                &handle.cancel,
                            )?;
                        } else if ep.is_file() {
                            add_file_entry(
                                &mut *writer,
                                ep,
                                arc_name,
                                smart_compress,
                                &*handle.telemetry,
                                &handle.cancel,
                            )?;
                        }
                    }
                }
            }
            writer.finish(&handle.cancel)?;
            tx.commit()?;
            Ok(())
        })();
        match res {
            Ok(()) => queue.mark_completed(&handle.id),
            Err(e) => queue.mark_failed(&handle.id, e.to_string()),
        }
    });
    Ok(task_id)
}

fn add_file_entry(
    writer: &mut dyn rsrar_core::ArchiveWriter,
    path: &Path,
    archive_path: String,
    smart_compress: bool,
    progress: &dyn ProgressSink,
    cancel: &rsrar_core::CancelToken,
) -> Result<(), rsrar_core::CoreError> {
    let mut f = std::fs::File::open(path)?;
    let md = f.metadata()?;
    let size = md.len();
    let force_store = if smart_compress {
        let mut head = [0u8; 8192];
        let n = f.read(&mut head)?;
        f.seek(SeekFrom::Start(0))?;
        matches!(
            analyze_for_compression(head.get(..n).unwrap_or(&[]), None),
            CompressionAdvice::Store
        )
    } else {
        false
    };
    writer.add_entry(
        WriteEntryMeta {
            archive_path,
            is_dir: false,
            size_hint: Some(size),
            mtime_unix_sec: None,
            unix_mode: Some(0o644),
            symlink_target: None,
            force_store,
        },
        &mut f,
        progress,
        cancel,
    )?;
    Ok(())
}

/// Streams every file entry in the active session archive to `io::sink()` to verify integrity.
#[tauri::command]
pub fn task_enqueue_test(
    state: tauri::State<'_, AppState>,
    session_id: u32,
) -> Result<String, String> {
    let (local_path, backend, session_pw, total_bytes) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let total = sess
            .index
            .nodes
            .iter()
            .skip(1)
            .filter(|n| (n.flags & rsrar_vfs::FLAG_DIR) == 0)
            .fold(0u64, |acc, n| acc.saturating_add(n.uncompressed_size));
        (
            sess.local_path.clone(),
            Arc::clone(&sess.backend),
            sess.password.clone(),
            total,
        )
    };
    let ru = super::settings::is_russian_locale(&super::settings::settings_get());
    let name = local_path
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .unwrap_or(if ru { "архива" } else { "archive" });
    let handle = state.queue.register(
        if ru {
            format!("Проверка целостности: {name}")
        } else {
            format!("Verifying integrity: {name}")
        },
        total_bytes,
        IoPriority::Low,
    );
    let task_id = handle.id.clone();
    let queue = Arc::clone(&state.queue);
    std::thread::spawn(move || {
        let _ = apply_current_thread_io_priority(IoPriority::Low);
        let res: Result<(), rsrar_core::CoreError> = (|| {
            let reader = open_archive(backend, local_path.as_deref(), session_pw, None)?;
            let mut entries = Vec::new();
            reader.scan_entries(
                &mut |e| {
                    if matches!(e.kind, rsrar_core::EntryKind::File) {
                        entries.push(e);
                    }
                    Ok(())
                },
                &handle.cancel,
            )?;
            for e in entries {
                handle.cancel.check_or_wait()?;
                let path_str = String::from_utf8_lossy(&e.raw_path).into_owned();
                handle
                    .telemetry
                    .on_entry_start(e.index, &path_str, e.uncompressed_size);
                let mut sink = std::io::sink();
                let n = reader.read_entry_stream(e.index, &mut sink, None, &handle.cancel)?;
                handle.telemetry.on_bytes_processed(n, 0);
            }
            Ok(())
        })();
        match res {
            Ok(()) => queue.mark_completed(&handle.id),
            Err(e) => queue.mark_failed(&handle.id, e.to_string()),
        }
    });
    Ok(task_id)
}

/// Converts a batch of archives into `target_format`, verifying output before optional Trash.
#[allow(clippy::fn_params_excessive_bools)]
#[tauri::command]
pub fn task_enqueue_batch_convert(
    state: tauri::State<'_, AppState>,
    archives: Vec<String>,
    target_format: String,
    output_dir: String,
    level: u8,
    verify_after: bool,
    trash_originals: bool,
    password: Option<String>,
) -> Result<String, String> {
    let fmt =
        parse_format_flag(&target_format).ok_or_else(|| format!("unsupported: {target_format}"))?;
    let secret = password
        .filter(|s| !s.is_empty())
        .map(SecretPassword::from_string);
    if matches!(fmt, rsrar_core::ArchiveFormatId::RsrarVault) && secret.is_none() {
        return Err("password is required for .rsrar vault conversion".to_owned());
    }
    let cfg_now = super::settings::settings_get();
    let ru = super::settings::is_russian_locale(&cfg_now);
    let prio = super::settings::configured_io_priority(&cfg_now);
    let handle = state.queue.register(
        if ru {
            format!(
                "Конвертация {} архив(ов) → {}",
                archives.len(),
                fmt.display_name()
            )
        } else {
            format!(
                "Converting {} archive(s) → {}",
                archives.len(),
                fmt.display_name()
            )
        },
        archives.len() as u64,
        prio,
    );
    let task_id = handle.id.clone();
    let queue = Arc::clone(&state.queue);
    std::thread::spawn(move || {
        let _ = apply_current_thread_io_priority(prio);
        let res: Result<(), rsrar_core::CoreError> = (|| {
            let out_base = expand_user_path(&output_dir);
            std::fs::create_dir_all(&out_base)?;
            for (idx, src_str) in archives.iter().enumerate() {
                handle.cancel.check_or_wait()?;
                let src_path = expand_user_path(src_str);
                let backend: Arc<dyn StorageBackend> = Arc::new(LocalFileBackend::open(&src_path)?);
                let reader = open_archive(backend, Some(&src_path), None, None)?;
                let stem = rsrar_scheduler::archive_stem(&src_path);
                let dst_path = out_base.join(format!("{stem}.{}", fmt.default_extension()));
                handle
                    .telemetry
                    .on_entry_start(u32::try_from(idx).unwrap_or(0), src_str, 0);

                let (file, tx) = TransactionalFile::create(&dst_path)?;
                let mut writer = create_archive(
                    file,
                    &CreateArchiveParams {
                        format: fmt,
                        method: None,
                        level: Some(level),
                        password: secret.as_ref(),
                        keyfile: None,
                        encrypt_headers: secret.is_some(),
                        argon2: Argon2Params::default(),
                    },
                )?;
                let mut entries = Vec::new();
                reader.scan_entries(
                    &mut |e| {
                        entries.push(e);
                        Ok(())
                    },
                    &handle.cancel,
                )?;
                for e in entries {
                    handle.cancel.check_or_wait()?;
                    let name = String::from_utf8_lossy(&e.raw_path).into_owned();
                    if matches!(e.kind, rsrar_core::EntryKind::Directory) {
                        writer.add_entry(
                            WriteEntryMeta {
                                archive_path: name,
                                is_dir: true,
                                size_hint: Some(0),
                                mtime_unix_sec: None,
                                unix_mode: e.unix_mode,
                                symlink_target: None,
                                force_store: false,
                            },
                            &mut &[][..],
                            &rsrar_core::NullProgressSink,
                            &handle.cancel,
                        )?;
                    } else if matches!(e.kind, rsrar_core::EntryKind::File) {
                        let mut buf = Vec::new();
                        let _ =
                            reader.read_entry_stream(e.index, &mut buf, None, &handle.cancel)?;
                        writer.add_entry(
                            WriteEntryMeta {
                                archive_path: name,
                                is_dir: false,
                                size_hint: Some(buf.len() as u64),
                                mtime_unix_sec: None,
                                unix_mode: e.unix_mode,
                                symlink_target: None,
                                force_store: false,
                            },
                            &mut &buf[..],
                            &rsrar_core::NullProgressSink,
                            &handle.cancel,
                        )?;
                    }
                }
                writer.finish(&handle.cancel)?;
                tx.commit()?;

                if verify_after {
                    let vb: Arc<dyn StorageBackend> = Arc::new(LocalFileBackend::open(&dst_path)?);
                    let vr = open_archive(vb, Some(&dst_path), secret.clone(), None)?;
                    let mut v_entries = Vec::new();
                    vr.scan_entries(
                        &mut |e| {
                            v_entries.push(e);
                            Ok(())
                        },
                        &handle.cancel,
                    )?;
                    for ve in v_entries {
                        if matches!(ve.kind, rsrar_core::EntryKind::File) {
                            let mut sink = std::io::sink();
                            let _ =
                                vr.read_entry_stream(ve.index, &mut sink, None, &handle.cancel)?;
                        }
                    }
                }
                if trash_originals && src_path.exists() {
                    let _ = rsrar_os_integration::move_to_trash(&src_path);
                }
                handle.telemetry.on_bytes_processed(1, 0);
            }
            Ok(())
        })();
        match res {
            Ok(()) => queue.mark_completed(&handle.id),
            Err(e) => queue.mark_failed(&handle.id, e.to_string()),
        }
    });
    Ok(task_id)
}
