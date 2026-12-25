//! Archive session lifecycle commands (`open`, `info`, `close`, pending launch paths).

#![allow(clippy::needless_pass_by_value)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rsrar_core::{ArchiveReader, CancelToken, CoreError, LocalFileBackend, StorageBackend};
use rsrar_crypto::{KeychainStore, SecretPassword};
use rsrar_formats::{open_archive, try_open_multivolume};
use rsrar_os_integration::expand_user_path;
use rsrar_security::read_taint_origin;
use rsrar_vfs::{ArchiveIndex, CachedRangeBackend, EncodingId, detect_encoding};

use super::{SessionMetaDto, session_to_dto};
use crate::state::{AppState, ArchiveSession};

const fn is_auth_error(err: &CoreError) -> bool {
    matches!(err, CoreError::PasswordRequired | CoreError::AuthFailed(_))
}

fn try_open_and_index(
    backend: &Arc<dyn StorageBackend>,
    local_path: Option<&Path>,
    pw: Option<SecretPassword>,
) -> Result<(Box<dyn ArchiveReader>, ArchiveIndex), CoreError> {
    let reader = open_archive(Arc::clone(backend), local_path, pw, None)?;
    let mut index = ArchiveIndex::new();
    let cancel = CancelToken::new();
    reader.scan_entries(
        &mut |entry| {
            index.insert_entry(&entry);
            Ok(())
        },
        &cancel,
    )?;
    index.finalize();
    Ok((reader, index))
}

#[tauri::command]
pub fn archive_open(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, AppState>,
    source: String,
    encoding: Option<String>,
    password: Option<String>,
) -> Result<SessionMetaDto, String> {
    let cfg = super::settings::settings_get();
    let (resolved_source, backend, local_path, taint): (
        String,
        Arc<dyn StorageBackend>,
        Option<PathBuf>,
        Option<rsrar_core::TaintOrigin>,
    ) = if source.starts_with("http://")
        || source.starts_with("https://")
        || source.starts_with("s3://")
    {
        let remote = CachedRangeBackend::open_url_or_s3(&source, cfg.remote_cache_pages, None)
            .map_err(|e| e.to_string())?;
        let hint = source
            .split('?')
            .next()
            .and_then(|s| s.rsplit('/').next())
            .map(PathBuf::from);
        (
            source.clone(),
            Arc::new(remote),
            hint,
            Some(rsrar_core::TaintOrigin::from_remote_url(&source)),
        )
    } else {
        let p = expand_user_path(&source);
        let display_src = p.display().to_string();
        let t = read_taint_origin(&p);
        if let Some((mv, logical)) = try_open_multivolume(&p).map_err(|e| e.to_string())? {
            (display_src, Arc::new(mv), Some(logical), t)
        } else {
            let local = LocalFileBackend::open(&p).map_err(|e| e.to_string())?;
            (display_src, Arc::new(local), Some(p), t)
        }
    };

    let ru = super::settings::is_russian_locale(&cfg);
    let explicit_secret = password
        .filter(|s| !s.is_empty())
        .map(SecretPassword::from_string);

    let (reader, mut index, active_secret) =
        match try_open_and_index(&backend, local_path.as_deref(), explicit_secret.clone()) {
            Ok((r, idx)) => (r, idx, explicit_secret),
            Err(err) if is_auth_error(&err) && explicit_secret.is_none() => {
                // Try saved Keychain profiles automatically before prompting the user.
                let profile_ids: Vec<String> = state
                    .vault_profiles
                    .lock()
                    .iter()
                    .map(|p| p.id.clone())
                    .collect();
                let mut unlocked = None;
                for pid in profile_ids {
                    if let Ok(saved_pw) = KeychainStore::load(&pid)
                        && let Ok((r, idx)) = try_open_and_index(
                            &backend,
                            local_path.as_deref(),
                            Some(saved_pw.clone()),
                        )
                    {
                        unlocked = Some((r, idx, Some(saved_pw)));
                        break;
                    }
                }
                if let Some(found) = unlocked {
                    found
                } else if ru {
                    return Err("PASSWORD_REQUIRED: Архив защищён паролем".to_owned());
                } else {
                    return Err("PASSWORD_REQUIRED: Archive is password-protected".to_owned());
                }
            }
            Err(err) if is_auth_error(&err) => {
                if ru {
                    return Err("PASSWORD_INVALID: Неверный пароль для архива".to_owned());
                }
                return Err("PASSWORD_INVALID: Incorrect archive password".to_owned());
            }
            Err(err) => return Err(err.to_string()),
        };

    let info = reader.format_info();
    let detected_enc = encoding
        .as_deref()
        .and_then(EncodingId::from_label)
        .or_else(|| {
            (cfg.default_encoding != "auto")
                .then(|| EncodingId::from_label(&cfg.default_encoding))
                .flatten()
        })
        .unwrap_or_else(|| {
            let samples = index.sample_non_ascii_names(256);
            detect_encoding(&samples)
        });
    index.active_encoding = detected_enc;

    let session_id = state.alloc_session_id();
    let sess = ArchiveSession {
        source: resolved_source,
        local_path,
        backend,
        reader: Arc::from(reader),
        password: active_secret,
        index,
        taint,
        is_solid: info.is_solid,
        is_encrypted: info.has_encrypted_entries || info.is_encrypted_headers,
        format_name: info.format.display_name().to_owned(),
        comment: info.comment,
    };
    let dto = session_to_dto(session_id, &sess);

    let short_name = Path::new(&dto.source)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&dto.source);
    let _ = window.set_title(&format!("rsrar — {short_name} ({})", dto.entry_count));

    state.sessions.lock().insert(session_id, sess);
    Ok(dto)
}

#[tauri::command]
pub fn archive_close(state: tauri::State<'_, AppState>, session_id: u32) {
    state.sessions.lock().remove(&session_id);
}

#[tauri::command]
pub fn archive_info(
    state: tauri::State<'_, AppState>,
    session_id: u32,
) -> Result<SessionMetaDto, String> {
    let guard = state.sessions.lock();
    let sess = guard
        .get(&session_id)
        .ok_or_else(|| "session not found".to_owned())?;
    Ok(session_to_dto(session_id, sess))
}

/// Drains archive paths passed at startup or via macOS Finder "Open With".
#[tauri::command]
pub fn take_pending_open_paths(state: tauri::State<'_, AppState>) -> Vec<String> {
    std::mem::take(&mut *state.pending_open_paths.lock())
}
