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

use rsrar_core::SafeEntrySink;
use rsrar_os_integration::is_distro_packaged;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};

use crate::state::AppState;

fn main() {
    let _ = rsrar_os_integration::consume_secret_env("RSRAR_PASSWORD");
    let _ = rsrar_os_integration::sweep_stale_drag_sessions(std::time::Duration::from_secs(3600));

    let args: Vec<String> = std::env::args().collect();
    let quick_extract_target = args
        .iter()
        .position(|a| a == "--quick-extract")
        .and_then(|pos| args.get(pos + 1))
        .map(std::path::PathBuf::from);
    if quick_extract_target.is_some() && try_fast_headless_extract(&args) {
        return;
    }

    let initial_state = AppState::default();
    let mut skip_next = false;
    for arg in args.iter().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if arg == "--quick-extract" {
            skip_next = true;
            continue;
        }
        if arg.starts_with('-') {
            continue;
        }
        let p = std::path::PathBuf::from(arg);
        if p.is_file() {
            initial_state
                .pending_open_paths
                .lock()
                .push(p.display().to_string());
        }
    }

    let mut builder = tauri::Builder::default()
        .manage(initial_state)
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let _ = app.emit("rsrar://open-args", argv);
            if let Some(win) = app.get_webview_window("explorer") {
                let _ = win.show();
                let _ = win.set_focus();
            }
        }))
        .plugin(tauri_plugin_notification::init());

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

            // Native system tray / macOS Menu Bar integration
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
            let item_quit =
                MenuItemBuilder::with_id("quit", if ru { "Выход" } else { "Quit" }).build(app)?;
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

            if let Some(qf) = quick_extract_target.clone() {
                if let Some(win) = app.get_webview_window("explorer") {
                    let _ = win.hide();
                }
                let _ = commands::queue::open_quick_progress_window(app.handle().clone());
                spawn_quick_extract_job(app.handle().clone(), qf);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::session::archive_open,
            commands::session::archive_info,
            commands::session::archive_close,
            commands::session::take_pending_open_paths,
            commands::vfs::vfs_get_viewport,
            commands::vfs::vfs_get_folder_tree,
            commands::vfs::vfs_get_breadcrumbs,
            commands::vfs::vfs_set_encoding,
            commands::tasks::task_enqueue_extract,
            commands::tasks::task_enqueue_compress,
            commands::tasks::task_enqueue_test,
            commands::tasks::task_enqueue_batch_convert,
            commands::queue::task_control,
            commands::queue::queue_snapshot,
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
            if let Some(first) = paths.first().cloned() {
                let st = app_handle.state::<AppState>();
                st.pending_open_paths.lock().extend(paths);
                if let Some(win) = app_handle.get_webview_window("explorer") {
                    let _ = win.show();
                    let _ = win.set_focus();
                }
                let _ = app_handle.emit("rsrar://open-path", first);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_handle, event);
    });
}

/// Executes small `--quick-extract <archive>` jobs directly in Rust without starting WebView.
fn try_fast_headless_extract(args: &[String]) -> bool {
    let Some(pos) = args.iter().position(|a| a == "--quick-extract") else {
        return false;
    };
    let Some(archive_str) = args.get(pos + 1) else {
        return false;
    };
    let path = std::path::PathBuf::from(archive_str);
    let Ok(md) = path.metadata() else {
        return false;
    };
    // Small archives (< 4 MiB) finish well under 250 ms without launching WebView.
    if md.len() > 4 * 1024 * 1024 {
        return false;
    }
    let Ok(backend) = rsrar_core::LocalFileBackend::open(&path) else {
        return false;
    };
    let Ok(reader) =
        rsrar_formats::open_archive(std::sync::Arc::new(backend), Some(&path), None, None)
    else {
        return false;
    };
    let base_dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let Ok(sink) = rsrar_security::CapStdExtractionSink::new(
        base_dir,
        rsrar_security::ExtractionOptions::default(),
    ) else {
        return false;
    };
    reader
        .extract_entries(
            &[],
            &sink,
            &rsrar_core::NullProgressSink,
            &rsrar_core::CancelToken::new(),
        )
        .is_ok()
}

/// Runs a larger (`> 4 MiB`) `--quick-extract` job with the floating `quick-progress` mini window.
fn spawn_quick_extract_job(app: tauri::AppHandle, path: std::path::PathBuf) {
    let queue = std::sync::Arc::clone(&app.state::<AppState>().queue);
    let total = path.metadata().map_or(0, |m| m.len());
    let ru = commands::settings::is_russian_locale(&commands::settings::settings_get());
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or(if ru {
        "архива"
    } else {
        "archive"
    });
    let handle = queue.register(
        if ru {
            format!("Распаковка {name}")
        } else {
            format!("Extracting {name}")
        },
        total,
        rsrar_core::IoPriority::Normal,
    );
    std::thread::spawn(move || {
        let res: Result<(), rsrar_core::CoreError> = (|| {
            let backend = rsrar_core::LocalFileBackend::open(&path)?;
            let reader =
                rsrar_formats::open_archive(std::sync::Arc::new(backend), Some(&path), None, None)?;
            let base_dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
            let mut paths = Vec::new();
            reader.scan_entries(
                &mut |e| {
                    paths.push(String::from_utf8_lossy(&e.raw_path).into_owned());
                    Ok(())
                },
                &handle.cancel,
            )?;
            let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
            let plan = rsrar_scheduler::plan_smart_extract(
                base_dir,
                &path,
                &refs,
                rsrar_core::SmartExtractMode::Auto,
            );
            let sink = rsrar_security::CapStdExtractionSink::new(
                &plan.destination,
                rsrar_security::ExtractionOptions::default(),
            )?;
            if let Err(e) = reader.extract_entries(&[], &sink, &*handle.telemetry, &handle.cancel) {
                sink.rollback();
                return Err(e);
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                queue.mark_completed(&handle.id);
                std::thread::sleep(std::time::Duration::from_millis(650));
                app.exit(0);
            }
            Err(e) => queue.mark_failed(&handle.id, e.to_string()),
        }
    });
}
