//! Native OS integrations for `rsrar`: Trash (no archived `trash` crate), Drag-Out staging &
//! lazy OS loops, Live Edit file watcher, startup env hygiene, thread I/O priority + power
//! countdown, and desktop context-menu generators.

#![deny(unsafe_code)]

pub mod desktop_actions;
pub mod drag_out;
pub mod env_hygiene;
pub mod live_edit;
pub mod power;
pub mod trash;

pub use desktop_actions::{
    ASSOCIATED_EXTENSIONS, DesktopActionFile, desktop_entry, install_desktop_actions,
    install_os_context_menus, kde_dolphin_service_menu, nautilus_python_extension, nemo_action,
    plan_linux_desktop_actions, plan_macos_quick_actions, register_default_file_associations,
    rsrar_mime_xml,
};
#[cfg(target_os = "linux")]
pub use drag_out::prepare_linux_drag_uri_list;
#[cfg(target_os = "macos")]
pub use drag_out::start_macos_drag_session;
#[cfg(target_os = "windows")]
pub use drag_out::start_windows_drag_session;
pub use drag_out::{
    DragOutMode, DragPromiseItem, DragSessionOutcome, FulfillPromiseFn, LAZY_DRAG_THRESHOLD_BYTES,
    ReadPromiseBytesFn, build_cf_hdrop_payload, build_file_group_descriptor_w,
    create_drag_session_dir, drag_staging_root, select_drag_mode, sweep_stale_drag_sessions,
};
pub use env_hygiene::{
    app_config_dir, consume_secret_env, expand_user_path, install_sigint_cancel_hook,
    is_distro_packaged, resolve_secret_from_source, user_home_dir,
};
pub use live_edit::{
    LiveEditChangeEvent, LiveEditWatchHandle, create_live_edit_sandbox_dir,
    open_path_in_default_app, start_live_edit_watch, sweep_stale_live_edit_dirs,
    watch_live_edit_file,
};
#[cfg(target_os = "macos")]
pub use power::current_thread_io_policy_macos;
pub use power::{PostQueuePowerAction, PowerCountdownHandle, apply_current_thread_io_priority};
pub use trash::{encode_double_nul_utf16, format_freedesktop_trashinfo, move_to_trash};

/// Creates `root` (with `0700` on Unix) and a fresh `0700` UUID child session directory.
pub(crate) fn create_private_session_dir(
    root: &std::path::Path,
) -> Result<std::path::PathBuf, rsrar_core::CoreError> {
    std::fs::create_dir_all(root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700));
    }
    let dir = root.join(uuid::Uuid::new_v4().simple().to_string());
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// Removes session subdirectories under `root` whose mtime is at least `max_age` old.
pub(crate) fn sweep_stale_session_dirs(
    root: &std::path::Path,
    max_age: std::time::Duration,
    skip_prefix: Option<&str>,
) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    let mut removed = 0usize;
    for entry in entries.flatten() {
        if let Some(prefix) = skip_prefix
            && entry.file_name().to_string_lossy().starts_with(prefix)
        {
            continue;
        }
        let path = entry.path();
        let older = path
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age >= max_age);
        if older && std::fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}
