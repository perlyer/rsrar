//! Tauri v2 desktop host for `rsrar` with `< 250 ms` headless quick-extract fast path,
//! `rsrar-preview://` streaming Range protocol, native vibrancy, TrayIcon, Dock progress,
//! pure-Rust `syntect` Quick Look highlighting, and `"RSRV"` / `"RSRQ"` binary IPC.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_code)]

mod commands;
mod preview_protocol;
mod state;
mod syntax;
mod system_icons;

use std::path::{Path, PathBuf};

use rsrar_os_integration::is_distro_packaged;
#[cfg(not(target_os = "macos"))]
use tauri::menu::{MenuBuilder, MenuItemBuilder};
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};

use crate::state::{AppState, PendingShellActionDto};

#[derive(Debug, Clone, PartialEq, Eq)]
enum GuiLaunchAction {
    None,
    Open(Vec<PathBuf>),
    QuickExtract {
        paths: Vec<PathBuf>,
        force_smart: bool,
    },
    TestIntegrity(Vec<PathBuf>),
    ExtractDialog(Vec<PathBuf>),
    QuickCompress {
        paths: Vec<PathBuf>,
        format: Option<String>,
    },
}

fn resolve_launch_path(raw: &str, cwd: Option<&Path>) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else if let Some(base) = cwd {
        base.join(p)
    } else {
        p
    }
}

fn parse_gui_launch_args(args: &[String], cwd: Option<&Path>) -> GuiLaunchAction {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mode {
        Open,
        QuickExtract,
        Test,
        ExtractDialog,
        QuickCompress,
    }
    let mut mode = Mode::Open;
    let mut force_smart = false;
    let mut format: Option<String> = None;
    let mut paths = Vec::new();
    let mut end_of_flags = false;
    let mut iter = args.iter().skip(1).peekable();

    while let Some(arg) = iter.next() {
        if end_of_flags {
            paths.push(resolve_launch_path(arg, cwd));
            continue;
        }
        match arg.as_str() {
            "--" => end_of_flags = true,
            "--quick-extract" => mode = Mode::QuickExtract,
            "--smart-extract=always" => force_smart = true,
            "--test" => mode = Mode::Test,
            "--extract-dialog" => mode = Mode::ExtractDialog,
            "--quick-compress" => mode = Mode::QuickCompress,
            "--format" => {
                if let Some(val) = iter.next() {
                    format = Some(val.clone());
                }
            }
            s if s.starts_with("--format=") => {
                if let Some(val) = s.strip_prefix("--format=")
                    && !val.is_empty()
                {
                    format = Some(val.to_owned());
                }
            }
            s if s.starts_with('-') => {}
            other => paths.push(resolve_launch_path(other, cwd)),
        }
    }

    if paths.is_empty() {
        return GuiLaunchAction::None;
    }
    match mode {
        Mode::QuickExtract => GuiLaunchAction::QuickExtract { paths, force_smart },
        Mode::Test => GuiLaunchAction::TestIntegrity(paths),
        Mode::ExtractDialog => GuiLaunchAction::ExtractDialog(paths),
        Mode::QuickCompress => GuiLaunchAction::QuickCompress { paths, format },
        Mode::Open => GuiLaunchAction::Open(paths),
    }
}

fn main() {
    let _ = rsrar_os_integration::consume_secret_env("RSRAR_PASSWORD");
    let _ = rsrar_os_integration::sweep_stale_drag_sessions(std::time::Duration::from_secs(3600));
    let _ = rsrar_os_integration::sweep_stale_live_edit_dirs(std::time::Duration::from_secs(3600));

    let args: Vec<String> = std::env::args().collect();
    let launch_action = parse_gui_launch_args(&args, None);
    if let GuiLaunchAction::QuickExtract {
        ref paths,
        force_smart,
    } = launch_action
        && try_fast_headless_extract(paths, force_smart)
    {
        return;
    }

    let initial_state = AppState::default();
    let mut startup_quick_extract: Option<(Vec<PathBuf>, bool)> = None;
    let mut startup_test: Option<Vec<PathBuf>> = None;
    match launch_action {
        GuiLaunchAction::None => {}
        GuiLaunchAction::Open(paths) => {
            let existing: Vec<String> = paths
                .into_iter()
                .filter(|p| p.is_file())
                .map(|p| p.display().to_string())
                .collect();
            initial_state.pending_open_paths.lock().extend(existing);
        }
        GuiLaunchAction::QuickExtract { paths, force_smart } => {
            startup_quick_extract = Some((paths, force_smart));
        }
        GuiLaunchAction::TestIntegrity(paths) => {
            startup_test = Some(paths);
        }
        GuiLaunchAction::ExtractDialog(paths) => {
            *initial_state.pending_shell_action.lock() = Some(PendingShellActionDto {
                kind: "extract-dialog".to_owned(),
                paths: paths.into_iter().map(|p| p.display().to_string()).collect(),
                format: None,
            });
        }
        GuiLaunchAction::QuickCompress { paths, format } => {
            *initial_state.pending_shell_action.lock() = Some(PendingShellActionDto {
                kind: "quick-compress".to_owned(),
                paths: paths.into_iter().map(|p| p.display().to_string()).collect(),
                format,
            });
        }
    }

    let mut builder =
        tauri::Builder::default()
            .manage(initial_state)
            .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
                let cwd_path = Path::new(&cwd);
                match parse_gui_launch_args(&argv, Some(cwd_path)) {
                    GuiLaunchAction::None => {
                        if let Some(win) = app.get_webview_window("explorer") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    GuiLaunchAction::QuickExtract { paths, force_smart } => {
                        let _ = commands::queue::open_quick_progress_window(app.clone());
                        spawn_quick_extract_job(app.clone(), paths, force_smart, false);
                    }
                    GuiLaunchAction::TestIntegrity(paths) => {
                        if let Some(win) = app.get_webview_window("explorer") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                        spawn_test_integrity_jobs(app, paths);
                    }
                    GuiLaunchAction::ExtractDialog(paths) => {
                        let action = PendingShellActionDto {
                            kind: "extract-dialog".to_owned(),
                            paths: paths.into_iter().map(|p| p.display().to_string()).collect(),
                            format: None,
                        };
                        let _ = app.emit("rsrar://shell-action", action);
                        if let Some(win) = app.get_webview_window("explorer") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    GuiLaunchAction::QuickCompress { paths, format } => {
                        let action = PendingShellActionDto {
                            kind: "quick-compress".to_owned(),
                            paths: paths.into_iter().map(|p| p.display().to_string()).collect(),
                            format,
                        };
                        let _ = app.emit("rsrar://shell-action", action);
                        if let Some(win) = app.get_webview_window("explorer") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    GuiLaunchAction::Open(paths) => {
                        let open_paths: Vec<String> =
                            paths.into_iter().map(|p| p.display().to_string()).collect();
                        if !open_paths.is_empty() {
                            let _ = app.emit("rsrar://open-paths", open_paths);
                        }
                        if let Some(win) = app.get_webview_window("explorer") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                }
            }));

    if !is_distro_packaged() {
        let mut updater_plugin = tauri_plugin_updater::Builder::new();
        if let Some(pubkey) = option_env!("RSRAR_UPDATER_PUBKEY")
            && !pubkey.is_empty()
        {
            updater_plugin = updater_plugin.pubkey(pubkey);
        }
        builder = builder.plugin(updater_plugin.build());
    }

    let builder = builder
        .register_asynchronous_uri_scheme_protocol("rsrar-preview", |ctx, request, responder| {
            let app_handle = ctx.app_handle().clone();
            if let Some(resp) =
                preview_protocol::try_handle_icon_request(&app_handle.state::<AppState>(), &request)
            {
                responder.respond(resp);
                return;
            }
            tauri::async_runtime::spawn_blocking(move || {
                let state = app_handle.state::<AppState>();
                responder.respond(preview_protocol::handle_preview_request(&state, &request));
            });
        })
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            system_icons::apply_macos_dock_icon();
            system_icons::prewarm_common_icons(&app.state::<AppState>());
            if let Some(win) = app.get_webview_window("explorer") {
                #[cfg(target_os = "macos")]
                {
                    let _ = window_vibrancy::apply_vibrancy(
                        &win,
                        window_vibrancy::NSVisualEffectMaterial::Sidebar,
                        None,
                        None,
                    );
                }
                #[cfg(target_os = "windows")]
                {
                    let _ = window_vibrancy::apply_mica(&win, None);
                }
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                {
                    let _ = win;
                }
            }

            // Native system tray integration (skipped on macOS to keep the menu bar uncluttered).
            #[cfg(not(target_os = "macos"))]
            {
                let ru = commands::settings::is_russian_locale(&commands::settings::settings_get());
                let item_open = MenuItemBuilder::with_id(
                    "open",
                    if ru {
                        "Открыть rsrar"
                    } else {
                        "Open rsrar"
                    },
                )
                .build(app)?;
                let item_create = MenuItemBuilder::with_id(
                    "create",
                    if ru {
                        "Создать архив..."
                    } else {
                        "Create Archive..."
                    },
                )
                .build(app)?;
                let item_convert = MenuItemBuilder::with_id(
                    "convert",
                    if ru {
                        "Пакетный конвертер..."
                    } else {
                        "Batch Convert..."
                    },
                )
                .build(app)?;
                let item_quit = MenuItemBuilder::with_id("quit", if ru { "Выход" } else { "Quit" })
                    .build(app)?;
                let menu = MenuBuilder::new(app)
                    .items(&[&item_open, &item_create, &item_convert, &item_quit])
                    .build()?;

                let mut tray = TrayIconBuilder::with_id("rsrar-tray")
                    .menu(&menu)
                    .tooltip(if ru {
                        "rsrar — готово"
                    } else {
                        "rsrar — ready"
                    })
                    .on_menu_event(|app_handle, event| {
                        let id = event.id().as_ref();
                        if id == "quit" {
                            app_handle.exit(0);
                            return;
                        }
                        if let Some(win) = app_handle.get_webview_window("explorer") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                        let _ = app_handle.emit("rsrar://tray-action", id);
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                            && let Some(win) = tray.app_handle().get_webview_window("explorer")
                        {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    });
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone());
                }
                let _ = tray.build(app)?;
            }

            if let Some((qf_paths, force_smart)) = startup_quick_extract.take() {
                if let Some(win) = app.get_webview_window("explorer") {
                    let _ = win.hide();
                }
                let _ = commands::queue::open_quick_progress_window(app.handle().clone());
                spawn_quick_extract_job(app.handle().clone(), qf_paths, force_smart, true);
            } else if let Some(test_paths) = startup_test.take() {
                spawn_test_integrity_jobs(app.handle(), test_paths);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::session::archive_open,
            commands::session::archive_close,
            commands::session::take_pending_open_paths,
            commands::session::take_pending_shell_action,
            commands::session::app_set_window_title,
            commands::vfs::vfs_get_viewport,
            commands::vfs::vfs_get_folder_tree,
            commands::vfs::vfs_get_breadcrumbs,
            commands::vfs::vfs_set_encoding,
            commands::tasks::task_enqueue_extract,
            commands::tasks::task_enqueue_compress,
            commands::tasks::task_enqueue_test,
            commands::tasks::task_enqueue_batch_convert,
            commands::queue::task_control,
            commands::queue::open_quick_progress_window,
            commands::queue::subscribe_queue_channel,
            commands::tools::cli_serialize_command,
            commands::tools::check_extract_conflicts,
            commands::tools::archive_diff,
            commands::tools::vault_list_profiles,
            commands::tools::vault_save_profile,
            commands::tools::vault_delete_profile,
            commands::tools::schedule_post_queue_power,
            commands::tools::cancel_post_queue_power,
            commands::drag_live::start_native_drag_out,
            commands::drag_live::live_edit_open,
            commands::drag_live::live_edit_commit,
            commands::preview::search_inside_contents,
            commands::preview::preview_inspect_header,
            commands::preview::preview_highlight_code,
            commands::preview::preview_inspect_exif,
            commands::dialogs::pick_archive_file_dialog,
            commands::dialogs::pick_directory_dialog,
            commands::dialogs::pick_input_paths_dialog,
            commands::settings::settings_get,
            commands::settings::settings_save,
            commands::settings::settings_get_diagnostics,
            commands::settings::settings_clear_cache,
            commands::settings::app_check_update,
            commands::settings::app_install_update,
            commands::settings::app_open_url,
            commands::settings::os_register_file_associations,
            commands::settings::os_install_context_menu,
        ]);

    let app = match builder.build(tauri::generate_context!()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("rsrar-gui build failed: {e}");
            std::process::exit(1);
        }
    };
    app.run(|app_handle, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = event {
            let paths: Vec<String> = urls
                .iter()
                .filter_map(|u| {
                    u.to_file_path().ok().or_else(|| {
                        (u.scheme() == "file").then(|| std::path::PathBuf::from(u.path()))
                    })
                })
                .map(|p| p.display().to_string())
                .collect();
            if !paths.is_empty() {
                let st = app_handle.state::<AppState>();
                st.pending_open_paths.lock().extend(paths.clone());
                if let Some(win) = app_handle.get_webview_window("explorer") {
                    let _ = win.show();
                    let _ = win.set_focus();
                }
                let _ = app_handle.emit("rsrar://open-paths", paths);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_handle, event);
    });
}

/// Shared quick-extract implementation supporting single, multi-archive, and `.001` multi-volume sets.
fn execute_quick_extract(
    paths: &[PathBuf],
    force_smart: bool,
    progress: &dyn rsrar_core::ProgressSink,
    cancel: &rsrar_core::CancelToken,
) -> Result<(), rsrar_core::CoreError> {
    let cfg = commands::settings::settings_get();
    let smart_extract = if force_smart {
        rsrar_core::SmartExtractMode::Always
    } else {
        match cfg.default_smart_extract.as_str() {
            "always" => rsrar_core::SmartExtractMode::Always,
            "never" => rsrar_core::SmartExtractMode::Never,
            _ => rsrar_core::SmartExtractMode::Auto,
        }
    };
    let quota = rsrar_security::QuotaConfig {
        max_ratio: cfg.zip_bomb_max_ratio,
        free_space_reserve: cfg.free_space_reserve_mb.saturating_mul(1024 * 1024),
        ..Default::default()
    };

    for path in paths {
        cancel.check_or_wait()?;
        let opened = rsrar_scheduler::open_archive_source(&path.to_string_lossy(), 0, false)?;
        let compressed_len = opened.backend.len();
        let open_hint = opened
            .open_hint
            .as_deref()
            .or(opened.local_path.as_deref())
            .unwrap_or(path);
        let reader = rsrar_formats::open_archive(
            std::sync::Arc::clone(&opened.backend),
            Some(open_hint),
            None,
            None,
        )?;
        let base_dir = opened
            .local_path
            .as_deref()
            .unwrap_or(path)
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let mut entry_paths = Vec::new();
        reader.scan_entries(
            &mut |e| {
                entry_paths.push(String::from_utf8_lossy(&e.raw_path).into_owned());
                Ok(())
            },
            cancel,
        )?;
        let refs: Vec<&str> = entry_paths.iter().map(String::as_str).collect();
        let opts = rsrar_core::ExtractOpts {
            output_dir: base_dir,
            smart_extract,
            overwrite: rsrar_core::OverwritePolicy::Rename,
            preserve_motw: cfg.preserve_motw,
            skip_os_junk: cfg.skip_os_junk,
            allow_unsafe_links: cfg.allow_unsafe_links,
            ..Default::default()
        };
        let (_report, plan) = rsrar_scheduler::extract_with_reader_policy(
            &*reader,
            open_hint,
            compressed_len,
            &[],
            &refs,
            &opts,
            opened.taint,
            cfg.preserve_permissions,
            quota.clone(),
            progress,
            cancel,
        )?;
        if cfg.open_folder_after_extract {
            commands::settings::reveal_local_directory(&plan.destination);
        }
    }
    Ok(())
}

/// Executes small `--quick-extract <archive>` jobs directly in Rust without starting WebView.
fn try_fast_headless_extract(paths: &[PathBuf], force_smart: bool) -> bool {
    let total_bytes: u64 = paths
        .iter()
        .map(|p| p.metadata().map_or(u64::MAX, |m| m.len()))
        .fold(0u64, u64::saturating_add);
    // Small archives (< 4 MiB) finish well under 250 ms without launching WebView.
    if paths.is_empty() || total_bytes > 4 * 1024 * 1024 {
        return false;
    }
    // Skip headless fast-path for multi-volume `.001` sets whose combined size may exceed 4 MiB.
    if paths.iter().any(|p| p.to_string_lossy().ends_with(".001")) {
        return false;
    }
    let cancel = rsrar_core::CancelToken::new();
    execute_quick_extract(paths, force_smart, &rsrar_core::NullProgressSink, &cancel).is_ok()
}

/// Runs a larger (`> 4 MiB`) or multi-archive `--quick-extract` job with the floating `quick-progress` mini window.
fn spawn_quick_extract_job(
    app: tauri::AppHandle,
    paths: Vec<PathBuf>,
    force_smart: bool,
    exit_on_finish: bool,
) {
    let queue = std::sync::Arc::clone(&app.state::<AppState>().queue);
    let total: u64 = paths
        .iter()
        .map(|p| p.metadata().map_or(0, |m| m.len()))
        .fold(0u64, u64::saturating_add);
    let cfg = commands::settings::settings_get();
    let ru = commands::settings::is_russian_locale(&cfg);
    let label = if paths.len() == 1
        && let Some(name) = paths
            .first()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
    {
        if ru {
            format!("Распаковка {name}")
        } else {
            format!("Extracting {name}")
        }
    } else if ru {
        format!("Распаковка {} архив(ов)", paths.len())
    } else {
        format!("Extracting {} archive(s)", paths.len())
    };
    let handle = queue.register(label, total, rsrar_core::IoPriority::Normal);
    std::thread::spawn(move || {
        match execute_quick_extract(&paths, force_smart, &*handle.telemetry, &handle.cancel) {
            Ok(()) => {
                queue.mark_completed(&handle.id);
                if exit_on_finish {
                    std::thread::sleep(std::time::Duration::from_millis(650));
                    app.exit(0);
                }
            }
            Err(e) => queue.mark_failed(&handle.id, e.to_string()),
        }
    });
}

/// Runs shell-invoked `--test <archive>...` integrity checks on the background `TaskQueue`.
fn spawn_test_integrity_jobs(app: &tauri::AppHandle, paths: Vec<PathBuf>) {
    let queue = std::sync::Arc::clone(&app.state::<AppState>().queue);
    let ru = commands::settings::is_russian_locale(&commands::settings::settings_get());
    for path in paths {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(if ru { "архива" } else { "archive" })
            .to_owned();
        let total = path.metadata().map_or(0, |m| m.len());
        let handle = queue.register(
            if ru {
                format!("Проверка целостности: {name}")
            } else {
                format!("Verifying integrity: {name}")
            },
            total,
            rsrar_core::IoPriority::Low,
        );
        let q = std::sync::Arc::clone(&queue);
        std::thread::spawn(move || {
            let res: Result<(), rsrar_core::CoreError> = (|| {
                let opened =
                    rsrar_scheduler::open_archive_source(&path.to_string_lossy(), 0, false)?;
                let open_hint = opened
                    .open_hint
                    .as_deref()
                    .or(opened.local_path.as_deref())
                    .unwrap_or(&path);
                let reader =
                    rsrar_formats::open_archive(opened.backend, Some(open_hint), None, None)?;
                let _ = rsrar_scheduler::verify_archive_reader(
                    &*reader,
                    &*handle.telemetry,
                    &handle.cancel,
                )?;
                Ok(())
            })();
            match res {
                Ok(()) => q.mark_completed(&handle.id),
                Err(e) => q.mark_failed(&handle.id, e.to_string()),
            }
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn parses_quick_extract_with_smart_extract_flag_before_path() {
        let act = parse_gui_launch_args(
            &s(&[
                "rsrar-gui",
                "--quick-extract",
                "--smart-extract=always",
                "/tmp/a.zip",
                "/tmp/b.7z",
            ]),
            None,
        );
        assert_eq!(
            act,
            GuiLaunchAction::QuickExtract {
                paths: vec![PathBuf::from("/tmp/a.zip"), PathBuf::from("/tmp/b.7z")],
                force_smart: true,
            }
        );
    }

    #[test]
    fn parses_shell_verbs_and_double_dash_paths() {
        assert_eq!(
            parse_gui_launch_args(
                &s(&["rsrar-gui", "--quick-compress", "--format=tar.zst", "src"]),
                Some(Path::new("/work"))
            ),
            GuiLaunchAction::QuickCompress {
                paths: vec![PathBuf::from("/work/src")],
                format: Some("tar.zst".to_owned()),
            }
        );
        assert_eq!(
            parse_gui_launch_args(&s(&["rsrar-gui", "--extract-dialog", "a.zip"]), None),
            GuiLaunchAction::ExtractDialog(vec![PathBuf::from("a.zip")])
        );
        assert_eq!(
            parse_gui_launch_args(&s(&["rsrar-gui", "--test", "--", "-odd.zip"]), None),
            GuiLaunchAction::TestIntegrity(vec![PathBuf::from("-odd.zip")])
        );
    }
}
