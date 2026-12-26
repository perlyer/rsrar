//! Utility commands: conflict check, archive diff, CLI serializer, password vault, and power.

#![allow(clippy::needless_pass_by_value)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use rsrar_cli::{parse_format_flag, serialize_plan_to_string};
use rsrar_core::{
    CancelToken, CompressOpts, ExtractOpts, LocalFileBackend, OperationKind, OperationPlan,
    OverwritePolicy, SecretSource, ShellDialect, SmartExtractMode,
};
use rsrar_crypto::{KeychainStore, PasswordProfile, SecretPassword};
use rsrar_formats::open_archive;
use rsrar_os_integration::{PostQueuePowerAction, PowerCountdownHandle, expand_user_path};
use uuid::Uuid;

use super::{CliCompressPayload, CliExtractPayload, ConflictItemDto, DiffReportDto};
use crate::state::{AppState, persist_vault_profiles};

#[tauri::command]
pub fn cli_serialize_command(
    mode: String,
    payload: serde_json::Value,
    shell: String,
) -> Result<String, String> {
    let dialect = match shell.as_str() {
        "powershell" => ShellDialect::PowerShell,
        "cmd" => ShellDialect::Cmd,
        _ => ShellDialect::Posix,
    };
    let plan = if mode == "compress" {
        let p: CliCompressPayload = serde_json::from_value(payload).map_err(|e| e.to_string())?;
        OperationPlan {
            operation: OperationKind::Compress {
                inputs: p.inputs.into_iter().map(PathBuf::from).collect(),
                output: PathBuf::from(p.output),
                options: CompressOpts {
                    format: parse_format_flag(&p.format),
                    level: Some(p.level),
                    smart_compress: p.smart_compress,
                    respect_gitignore: p.respect_gitignore,
                    encrypt: p.encrypt,
                    encrypt_headers: p.encrypt_headers,
                    secret_source: if p.encrypt {
                        SecretSource::Stdin
                    } else {
                        SecretSource::None
                    },
                    ..Default::default()
                },
            },
        }
    } else {
        let p: CliExtractPayload = serde_json::from_value(payload).map_err(|e| e.to_string())?;
        let smart_extract = match p.smart_extract.as_str() {
            "always" => SmartExtractMode::Always,
            "never" => SmartExtractMode::Never,
            _ => SmartExtractMode::Auto,
        };
        let overwrite = match p.overwrite.as_str() {
            "always" => OverwritePolicy::Always,
            "skip" => OverwritePolicy::Skip,
            "rename" => OverwritePolicy::Rename,
            "newer" => OverwritePolicy::Newer,
            "fail" => OverwritePolicy::Fail,
            _ => OverwritePolicy::Prompt,
        };
        OperationPlan {
            operation: OperationKind::Extract {
                archives: vec![PathBuf::from(p.archive)],
                inner_paths: p.inner_paths,
                options: ExtractOpts {
                    output_dir: PathBuf::from(p.output_dir),
                    smart_extract,
                    overwrite,
                    preserve_motw: p.preserve_motw,
                    trash_source: p.trash_source,
                    ..Default::default()
                },
            },
        }
    };
    Ok(serialize_plan_to_string(&plan, dialect))
}

#[tauri::command]
pub async fn archive_diff(path_a: String, path_b: String) -> Result<DiffReportDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let map_a = scan_local_map(&path_a)?;
        let map_b = scan_local_map(&path_b)?;
        let mut added = Vec::new();
        let mut removed = Vec::new();
        let mut changed = Vec::new();
        for (k, v) in &map_b {
            match map_a.get(k) {
                None => added.push(k.clone()),
                Some(old) if old != v => changed.push(k.clone()),
                _ => {}
            }
        }
        for k in map_a.keys() {
            if !map_b.contains_key(k) {
                removed.push(k.clone());
            }
        }
        added.sort();
        removed.sort();
        changed.sort();
        Ok(DiffReportDto {
            added,
            removed,
            changed,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn scan_local_map(path: &str) -> Result<HashMap<String, (u64, u32)>, String> {
    let p = expand_user_path(path);
    let backend = Arc::new(LocalFileBackend::open(&p).map_err(|e| e.to_string())?);
    let reader = open_archive(backend, Some(&p), None, None).map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    reader
        .scan_entries(
            &mut |e| {
                if matches!(e.kind, rsrar_core::EntryKind::File) {
                    let crc = e
                        .checksum
                        .map_or(0, rsrar_core::EntryChecksum::crc32_or_prefix);
                    map.insert(
                        String::from_utf8_lossy(&e.raw_path).into_owned(),
                        (e.uncompressed_size, crc),
                    );
                }
                Ok(())
            },
            &CancelToken::new(),
        )
        .map_err(|e| e.to_string())?;
    Ok(map)
}

/// Checks up to 64 files for extraction conflicts and computes `BLAKE3` equality.
#[tauri::command]
pub async fn check_extract_conflicts(
    state: tauri::State<'_, AppState>,
    session_id: u32,
    node_ids: Vec<u32>,
    output_dir: String,
    smart_extract: Option<String>,
) -> Result<Vec<ConflictItemDto>, String> {
    let out_base = expand_user_path(&output_dir);
    let (reader, arc_path, all_paths, candidates) = {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let iter_ids: Vec<u32> = if node_ids.is_empty() {
            (1..sess.index.node_count())
                .filter_map(|i| u32::try_from(i).ok())
                .collect()
        } else {
            sess.index.collect_subtree_nodes(&node_ids)
        };
        let all_paths: Vec<String> = (1..sess.index.node_count())
            .map(|i| sess.index.full_path(u32::try_from(i).unwrap_or(0)))
            .collect();
        let mut candidates = Vec::new();
        for nid in iter_ids {
            let Some(node) = sess.index.nodes.get(nid as usize) else {
                continue;
            };
            if (node.flags & rsrar_vfs::FLAG_DIR) != 0 {
                continue;
            }
            let entry_idx = sess
                .index
                .entry_indices
                .get(nid as usize)
                .copied()
                .unwrap_or(u32::MAX);
            candidates.push((
                sess.index.full_path(nid),
                node.uncompressed_size,
                node.mtime_unix,
                entry_idx,
            ));
        }
        let arc_path = sess
            .name_hint
            .clone()
            .unwrap_or_else(|| PathBuf::from("archive.zip"));
        (Arc::clone(&sess.reader), arc_path, all_paths, candidates)
    };

    let smart_mode = match smart_extract.as_deref() {
        Some("always") => SmartExtractMode::Always,
        Some("never") => SmartExtractMode::Never,
        _ => SmartExtractMode::Auto,
    };

    tauri::async_runtime::spawn_blocking(move || {
        let refs: Vec<&str> = all_paths.iter().map(String::as_str).collect();
        let plan = rsrar_scheduler::plan_smart_extract(&out_base, &arc_path, &refs, smart_mode);
        let mut conflicts = Vec::new();
        for (rel, uncompressed_size, src_mtime, entry_idx) in candidates {
            if conflicts.len() >= 64 {
                break;
            }
            let Ok(safe) = rsrar_security::sanitize_archive_path(&rel) else {
                continue;
            };
            if safe.is_empty() {
                continue;
            }
            let dst = safe.join_under(&plan.destination);
            let Ok(md) = dst.metadata() else {
                continue;
            };
            if !md.is_file() {
                continue;
            }
            let dst_size = md.len();
            let dst_mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_secs()).ok())
                .unwrap_or(0);

            let identical = if dst_size == uncompressed_size && dst_size <= 8 * 1024 * 1024 {
                if entry_idx == u32::MAX {
                    false
                } else {
                    let mut src_bytes = Vec::new();
                    if reader
                        .read_entry_stream(entry_idx, &mut src_bytes, None, &CancelToken::new())
                        .is_ok()
                        && let Ok(dst_bytes) = std::fs::read(&dst)
                    {
                        blake3::hash(&src_bytes) == blake3::hash(&dst_bytes)
                    } else {
                        false
                    }
                }
            } else {
                false
            };

            conflicts.push(ConflictItemDto {
                archive_path: safe.as_posix(),
                src_size: uncompressed_size,
                dst_size,
                src_mtime,
                dst_mtime,
                identical_blake3: identical,
            });
        }
        Ok(conflicts)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn vault_list_profiles(state: tauri::State<'_, AppState>) -> Vec<PasswordProfile> {
    state.vault_profiles.lock().clone()
}

#[tauri::command]
pub fn vault_save_profile(
    state: tauri::State<'_, AppState>,
    label: String,
    hint: Option<String>,
    secret: String,
) -> Result<(), String> {
    let id = Uuid::new_v4().simple().to_string();
    KeychainStore::store(&id, &SecretPassword::from_string(secret)).map_err(|e| e.to_string())?;
    let mut profiles = state.vault_profiles.lock();
    profiles.push(PasswordProfile {
        id,
        label,
        hint,
        has_keyfile: false,
        keyfile_path: None,
    });
    persist_vault_profiles(&profiles);
    Ok(())
}

#[tauri::command]
pub fn vault_delete_profile(state: tauri::State<'_, AppState>, id: String) {
    let _ = KeychainStore::delete(&id);
    let mut profiles = state.vault_profiles.lock();
    profiles.retain(|p| p.id != id);
    persist_vault_profiles(&profiles);
}

/// Schedules a cancellable post-queue sleep/hibernate/shutdown countdown.
#[tauri::command]
pub fn schedule_post_queue_power(
    state: tauri::State<'_, AppState>,
    action: String,
    delay_secs: u32,
) {
    let parsed = PostQueuePowerAction::from_label(&action);
    let mut guard = state.power_countdown.lock();
    if let Some(prev) = guard.take() {
        prev.cancel();
    }
    if parsed != PostQueuePowerAction::None {
        *guard = Some(PowerCountdownHandle::start(
            parsed,
            std::time::Duration::from_secs(u64::from(delay_secs.max(5))),
            false,
        ));
    }
}

/// Cancels any active post-queue power countdown.
#[tauri::command]
pub fn cancel_post_queue_power(state: tauri::State<'_, AppState>) {
    if let Some(prev) = state.power_countdown.lock().take() {
        prev.cancel();
    }
}
