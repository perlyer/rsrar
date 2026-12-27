//! Background task queue commands (`extract`, `compress`, `test`, `batch_convert`, telemetry).

#![allow(clippy::needless_pass_by_value)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ignore::WalkBuilder;
use rsrar_cli::parse_format_flag;
use rsrar_core::{
    ArchiveFormatId, CompressOpts, ExtractOpts, IoPriority, OverwritePolicy, ProgressSink,
    SmartExtractMode,
};
use rsrar_crypto::{Argon2Params, SecretPassword};
use rsrar_formats::{CreateArchiveParams, create_archive, open_archive};
use rsrar_os_integration::{apply_current_thread_io_priority, expand_user_path, user_home_dir};
use rsrar_scheduler::{
    TransactionalFile, convert_archive_file, extract_with_reader_policy, verify_archive_reader,
    write_disk_inputs,
};

use crate::state::AppState;

const fn requires_password(fmt: ArchiveFormatId) -> bool {
    matches!(
        fmt,
        ArchiveFormatId::RsrarVault | ArchiveFormatId::TarZstdRsrar | ArchiveFormatId::TarGzipRsrar
    )
}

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
            let opts = ExtractOpts {
                output_dir: resolved_out,
                smart_extract: smart_mode,
                overwrite: ow,
                preserve_motw,
                trash_source,
                skip_os_junk: cfg.skip_os_junk,
                allow_unsafe_links: cfg.allow_unsafe_links,
                io_priority: prio,
                ..Default::default()
            };
            let quota = rsrar_security::QuotaConfig {
                max_ratio: cfg.zip_bomb_max_ratio,
                free_space_reserve: cfg.free_space_reserve_mb.saturating_mul(1024 * 1024),
                ..Default::default()
            };
            let dest_dir = if !has_selection_filter || !entry_indices.is_empty() {
                let (_report, plan) = extract_with_reader_policy(
                    &*reader,
                    &arc_path,
                    compressed_len,
                    &entry_indices,
                    &refs,
                    &opts,
                    taint,
                    cfg.preserve_permissions,
                    quota,
                    &*handle.telemetry,
                    &handle.cancel,
                )?;
                Some(plan.destination)
            } else {
                None
            };
            if trash_source
                && let Some(p) = &local_path
                && p.symlink_metadata().is_ok()
            {
                let _ = rsrar_os_integration::move_to_trash(p);
            }
            if cfg.open_folder_after_extract
                && let Some(dest) = dest_dir
            {
                super::settings::reveal_local_directory(&dest);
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
    let need_pw = encrypt || requires_password(fmt);
    let secret = if need_pw {
        let pw = password
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "password is required for encrypted archives".to_owned())?;
        Some(SecretPassword::from_string(pw))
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
            let resolved_inputs: Vec<PathBuf> =
                inputs.iter().map(|i| expand_user_path(i)).collect();
            let total_input_bytes: u64 = resolved_inputs
                .iter()
                .map(|p| {
                    if p.is_file() {
                        p.metadata().map_or(0, |m| m.len())
                    } else if p.is_dir() {
                        WalkBuilder::new(p)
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
            let opts = CompressOpts {
                format: Some(fmt),
                level: Some(level),
                smart_compress,
                respect_gitignore,
                include_hidden: true,
                encrypt: need_pw,
                encrypt_headers,
                preserve_permissions: cfg_now.preserve_permissions,
                io_priority: prio,
                ..Default::default()
            };
            write_disk_inputs(
                &mut *writer,
                &resolved_inputs,
                &opts,
                None,
                None,
                &*handle.telemetry,
                &handle.cancel,
            )?;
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
            let _ = verify_archive_reader(&*reader, &*handle.telemetry, &handle.cancel)?;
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
    _level: u8,
    verify_after: bool,
    trash_originals: bool,
    password: Option<String>,
) -> Result<String, String> {
    let fmt =
        parse_format_flag(&target_format).ok_or_else(|| format!("unsupported: {target_format}"))?;
    let secret = password
        .filter(|s| !s.is_empty())
        .map(SecretPassword::from_string);
    if requires_password(fmt) && secret.is_none() {
        return Err("password is required for encrypted .rsrar conversion".to_owned());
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
            for (idx, src_str) in archives.iter().enumerate() {
                handle.cancel.check_or_wait()?;
                let src_path = expand_user_path(src_str);
                handle
                    .telemetry
                    .on_entry_start(u32::try_from(idx).unwrap_or(0), src_str, 0);
                let dst_path = convert_archive_file(
                    &src_path,
                    &out_base,
                    fmt,
                    secret.as_ref(),
                    None,
                    false,
                    &rsrar_core::NullProgressSink,
                    &handle.cancel,
                )?;
                if verify_after {
                    let vb: Arc<dyn rsrar_core::StorageBackend> =
                        Arc::new(rsrar_core::LocalFileBackend::open(&dst_path)?);
                    let vr = open_archive(vb, Some(&dst_path), secret.clone(), None)?;
                    let _ =
                        verify_archive_reader(&*vr, &rsrar_core::NullProgressSink, &handle.cancel)?;
                }
                if trash_originals {
                    let same = match (src_path.canonicalize(), dst_path.canonicalize()) {
                        (Ok(a), Ok(b)) => a == b,
                        _ => src_path == dst_path,
                    };
                    if !same && src_path.symlink_metadata().is_ok() {
                        let _ = rsrar_os_integration::move_to_trash(&src_path);
                    }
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
