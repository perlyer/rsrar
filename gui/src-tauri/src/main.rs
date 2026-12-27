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

use rsrar_os_integration::is_distro_packaged;
#[cfg(not(target_os = "macos"))]
use tauri::menu::{MenuBuilder, MenuItemBuilder};
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};

use crate::state::AppState;

fn main() {
    let _ = rsrar_os_integration::consume_secret_env("RSRAR_PASSWORD");
    let _ = rsrar_os_integration::sweep_stale_drag_sessions(std::time::Duration::from_secs(3600));
    let _ = rsrar_os_integration::sweep_stale_live_edit_dirs(std::time::Duration::from_secs(3600));

    let args: Vec<String> = std::env::args().collect();
    let force_smart = args.iter().any(|a| a == "--smart-extract=always");
    let quick_extract_target = args
        .iter()
        .position(|a| a == "--quick-extract")
        .and_then(|pos| args.get(pos + 1))
        .map(std::path::PathBuf::from);
    if quick_extract_target.is_some() && try_fast_headless_extract(&args, force_smart) {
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

    let mut builder =
        tauri::Builder::default()
            .manage(initial_state)
            .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
                let cwd_path = std::path::Path::new(&cwd);
                let resolve = |raw: &str| {
                    let p = std::path::PathBuf::from(raw);
                    if p.is_absolute() { p } else { cwd_path.join(p) }
                };
                if let Some(pos) = argv.iter().position(|a| a == "--quick-extract")
                    && let Some(raw_target) = argv.get(pos + 1)
                {
                    let target = resolve(raw_target);
                    let smart_flag = argv.iter().any(|a| a == "--smart-extract=always");
                    let _ = commands::queue::open_quick_progress_window(app.clone());
                    spawn_quick_extract_job(app.clone(), target, smart_flag, false);
                    return;
                }
                let open_paths: Vec<String> = argv
                    .iter()
                    .skip(1)
                    .filter(|a| !a.starts_with('-'))
                    .map(|a| resolve(a).display().to_string())
                    .collect();
                if !open_paths.is_empty() {
                    let _ = app.emit("rsrar://open-paths", open_paths);
                }
                let resolved_argv: Vec<String> = argv
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        if i > 0 && !a.starts_with('-') {
                            resolve(a).display().to_string()
                        } else {
                            a.clone()
                        }
                    })
                    .collect();
                let _ = app.emit("rsrar://open-args", resolved_argv);
                if let Some(win) = app.get_webview_window("explorer") {
                    let _ = win.show();
                    let _ = win.set_focus();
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

            if let Some(qf) = quick_extract_target.clone() {
                if let Some(win) = app.get_webview_window("explorer") {
                    let _ = win.hide();
                }
                let _ = commands::queue::open_quick_progress_window(app.handle().clone());
                spawn_quick_extract_job(app.handle().clone(), qf, force_smart, true);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::session::archive_open,
            commands::session::archive_close,
            commands::session::take_pending_open_paths,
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

/// Executes small `--quick-extract <archive>` jobs directly in Rust without starting WebView.
fn try_fast_headless_extract(args: &[String], force_smart: bool) -> bool {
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
    let cfg = commands::settings::settings_get();
    let taint = rsrar_security::read_taint_origin(&path);
    let smart_extract = if force_smart {
        rsrar_core::SmartExtractMode::Always
    } else {
        match cfg.default_smart_extract.as_str() {
            "always" => rsrar_core::SmartExtractMode::Always,
            "never" => rsrar_core::SmartExtractMode::Never,
            _ => rsrar_core::SmartExtractMode::Auto,
        }
    };
    let Ok(backend) = rsrar_core::LocalFileBackend::open(&path) else {
        return false;
    };
    let compressed_len = rsrar_core::StorageBackend::len(&backend);
    let Ok(reader) =
        rsrar_formats::open_archive(std::sync::Arc::new(backend), Some(&path), None, None)
    else {
        return false;
    };
    let base_dir = path.parent().map_or_else(
        || std::path::PathBuf::from("."),
        std::path::Path::to_path_buf,
    );
    let cancel = rsrar_core::CancelToken::new();
    let mut paths = Vec::new();
    if reader
        .scan_entries(
            &mut |e| {
                paths.push(String::from_utf8_lossy(&e.raw_path).into_owned());
                Ok(())
            },
            &cancel,
        )
        .is_err()
    {
        return false;
    }
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let opts = rsrar_core::ExtractOpts {
        output_dir: base_dir,
        smart_extract,
        overwrite: rsrar_core::OverwritePolicy::Rename,
        preserve_motw: cfg.preserve_motw,
        skip_os_junk: cfg.skip_os_junk,
        allow_unsafe_links: cfg.allow_unsafe_links,
        ..Default::default()
    };
    let quota = rsrar_security::QuotaConfig {
        max_ratio: cfg.zip_bomb_max_ratio,
        free_space_reserve: cfg.free_space_reserve_mb.saturating_mul(1024 * 1024),
        ..Default::default()
    };
    rsrar_scheduler::extract_with_reader_policy(
        &*reader,
        &path,
        compressed_len,
        &[],
        &refs,
        &opts,
        taint,
        cfg.preserve_permissions,
        quota,
        &rsrar_core::NullProgressSink,
        &cancel,
    )
    .is_ok()
}

/// Runs a larger (`> 4 MiB`) `--quick-extract` job with the floating `quick-progress` mini window.
fn spawn_quick_extract_job(
    app: tauri::AppHandle,
    path: std::path::PathBuf,
    force_smart: bool,
    exit_on_finish: bool,
) {
    let queue = std::sync::Arc::clone(&app.state::<AppState>().queue);
    let total = path.metadata().map_or(0, |m| m.len());
    let cfg = commands::settings::settings_get();
    let ru = commands::settings::is_russian_locale(&cfg);
    let taint = rsrar_security::read_taint_origin(&path);
    let smart_extract = if force_smart {
        rsrar_core::SmartExtractMode::Always
    } else {
        match cfg.default_smart_extract.as_str() {
            "always" => rsrar_core::SmartExtractMode::Always,
            "never" => rsrar_core::SmartExtractMode::Never,
            _ => rsrar_core::SmartExtractMode::Auto,
        }
    };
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
            let compressed_len = rsrar_core::StorageBackend::len(&backend);
            let reader =
                rsrar_formats::open_archive(std::sync::Arc::new(backend), Some(&path), None, None)?;
            let base_dir = path.parent().map_or_else(
                || std::path::PathBuf::from("."),
                std::path::Path::to_path_buf,
            );
            let mut paths = Vec::new();
            reader.scan_entries(
                &mut |e| {
                    paths.push(String::from_utf8_lossy(&e.raw_path).into_owned());
                    Ok(())
                },
                &handle.cancel,
            )?;
            let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
            let opts = rsrar_core::ExtractOpts {
                output_dir: base_dir,
                smart_extract,
                overwrite: rsrar_core::OverwritePolicy::Rename,
                preserve_motw: cfg.preserve_motw,
                skip_os_junk: cfg.skip_os_junk,
                allow_unsafe_links: cfg.allow_unsafe_links,
                ..Default::default()
            };
            let quota = rsrar_security::QuotaConfig {
                max_ratio: cfg.zip_bomb_max_ratio,
                free_space_reserve: cfg.free_space_reserve_mb.saturating_mul(1024 * 1024),
                ..Default::default()
            };
            let _ = rsrar_scheduler::extract_with_reader_policy(
                &*reader,
                &path,
                compressed_len,
                &[],
                &refs,
                &opts,
                taint,
                cfg.preserve_permissions,
                quota,
                &*handle.telemetry,
                &handle.cancel,
            )?;
            Ok(())
        })();
        match res {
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
