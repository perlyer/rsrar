//! Queue control and zero-JSON `"RSRQ"` binary telemetry streaming channel.

#![allow(clippy::needless_pass_by_value)]

use std::sync::Arc;

use rsrar_core::IoPriority;
use rsrar_scheduler::{TaskSnapshot, TaskStatus, encode_queue_binary_frame};
use tauri::Manager;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::window::{ProgressBarState, ProgressBarStatus};

use crate::state::AppState;

#[tauri::command]
pub fn task_control(state: tauri::State<'_, AppState>, task_id: String, action: String) {
    match action.as_str() {
        "pause" => state.queue.pause(&task_id),
        "resume" => state.queue.resume(&task_id),
        "cancel" => state.queue.cancel(&task_id),
        "low" => state.queue.set_priority(&task_id, IoPriority::Low),
        "normal" => state.queue.set_priority(&task_id, IoPriority::Normal),
        "high" => state.queue.set_priority(&task_id, IoPriority::High),
        "dismiss" => state.queue.dismiss(&task_id),
        "clear_finished" => state.queue.clear_finished(),
        _ => {}
    }
}

#[tauri::command]
pub fn queue_snapshot(state: tauri::State<'_, AppState>) -> Vec<TaskSnapshot> {
    state.queue.snapshots()
}

/// Creates or focuses the compact floating `quick-progress` mini window (`quick-progress.html`).
#[tauri::command]
pub fn open_quick_progress_window(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("quick-progress") {
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }
    let ru = super::settings::is_russian_locale(&super::settings::settings_get());
    tauri::WebviewWindowBuilder::new(
        &app,
        "quick-progress",
        tauri::WebviewUrl::App("quick-progress.html".into()),
    )
    .title(if ru {
        "rsrar — прогресс"
    } else {
        "rsrar — progress"
    })
    .inner_size(360.0, 218.0)
    .resizable(false)
    .always_on_top(true)
    .build()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Pushes zero-JSON `"RSRQ"` binary queue telemetry over `tauri::ipc::Channel` (adaptive 60/8 Hz),
/// updating native Dock/Taskbar progress bars and tray tooltip.
#[tauri::command]
pub fn subscribe_queue_channel(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    channel: Channel,
) {
    let queue = Arc::clone(&state.queue);
    tauri::async_runtime::spawn(async move {
        loop {
            let snapshots = queue.snapshots();
            let active = snapshots.iter().find(|t| t.status == TaskStatus::Running);
            let paused = snapshots.iter().find(|t| t.status == TaskStatus::Paused);
            let any_active = active.is_some();

            let (bar_status, bar_pct) = if let Some(t) = active.or(paused) {
                let pct = t
                    .bytes_done
                    .saturating_mul(100)
                    .checked_div(t.bytes_total)
                    .map(|v| v.min(100));
                let status = if t.status == TaskStatus::Paused {
                    ProgressBarStatus::Paused
                } else {
                    ProgressBarStatus::Normal
                };
                (Some(status), pct)
            } else {
                (Some(ProgressBarStatus::None), None)
            };
            for label in ["explorer", "quick-progress"] {
                if let Some(win) = app.get_webview_window(label) {
                    let _ = win.set_progress_bar(ProgressBarState {
                        status: bar_status,
                        progress: bar_pct,
                    });
                }
            }
            if let Some(tray) = app.tray_by_id("rsrar-tray") {
                let ru = super::settings::is_russian_locale(&super::settings::settings_get());
                let tip = active.map_or_else(
                    || {
                        if ru {
                            "rsrar — готово".to_owned()
                        } else {
                            "rsrar — ready".to_owned()
                        }
                    },
                    |t| {
                        let pct = t
                            .bytes_done
                            .saturating_mul(100)
                            .checked_div(t.bytes_total)
                            .map_or(0, |v| v.min(100));
                        format!("rsrar — {} ({pct}%)", t.label)
                    },
                );
                let _ = tray.set_tooltip(Some(&tip));
            }

            let frame = encode_queue_binary_frame(&snapshots);
            if channel.send(InvokeResponseBody::Raw(frame)).is_err() {
                break;
            }
            let delay_ms = if any_active { 16 } else { 120 };
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
    });
}
