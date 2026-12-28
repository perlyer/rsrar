//! Queue control and zero-JSON `"RSRQ"` binary telemetry streaming channel.

#![allow(clippy::needless_pass_by_value)]

use std::sync::Arc;
use std::sync::atomic::Ordering;

use rsrar_core::IoPriority;
use rsrar_scheduler::{TaskStatus, encode_queue_binary_frame};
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
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    channel: Channel,
) {
    let win_label = window.label().to_owned();
    let my_gen = {
        let mut gens = state.queue_sub_gens.lock();
        let entry = gens.entry(win_label.clone()).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry
    };
    let queue = Arc::clone(&state.queue);
    let is_russian = Arc::clone(&state.is_russian);
    tauri::async_runtime::spawn(async move {
        let mut last_bar: (u8, Option<u64>) = (0, None);
        let mut last_tray_tip: Option<String> = None;
        let mut last_frame: Option<Vec<u8>> = None;

        loop {
            if app.get_webview_window(&win_label).is_none() {
                break;
            }
            let current_gen = app
                .state::<AppState>()
                .queue_sub_gens
                .lock()
                .get(&win_label)
                .copied()
                .unwrap_or(0);
            if current_gen != my_gen {
                break;
            }
            let snapshots = queue.snapshots();
            let active = snapshots.iter().find(|t| t.status == TaskStatus::Running);
            let paused = snapshots.iter().find(|t| t.status == TaskStatus::Paused);
            let any_active = active.is_some();

            let (bar_key, bar_status, bar_pct) = if let Some(t) = active.or(paused) {
                let pct = t
                    .bytes_done
                    .saturating_mul(100)
                    .checked_div(t.bytes_total)
                    .map(|v| v.min(100));
                if t.status == TaskStatus::Paused {
                    (2u8, Some(ProgressBarStatus::Paused), pct)
                } else {
                    (1u8, Some(ProgressBarStatus::Normal), pct)
                }
            } else {
                (0u8, Some(ProgressBarStatus::None), None)
            };
            if (bar_key, bar_pct) != last_bar {
                for label in ["explorer", "quick-progress"] {
                    if let Some(win) = app.get_webview_window(label) {
                        let _ = win.set_progress_bar(ProgressBarState {
                            status: bar_status,
                            progress: bar_pct,
                        });
                    }
                }
                last_bar = (bar_key, bar_pct);
            }
            if let Some(tray) = app.tray_by_id("rsrar-tray") {
                let ru = is_russian.load(Ordering::Relaxed);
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
                if last_tray_tip.as_deref() != Some(tip.as_str()) {
                    let _ = tray.set_tooltip(Some(&tip));
                    last_tray_tip = Some(tip);
                }
            }

            let frame = encode_queue_binary_frame(&snapshots);
            if last_frame.as_deref() != Some(frame.as_slice()) {
                if channel
                    .send(InvokeResponseBody::Raw(frame.clone()))
                    .is_err()
                {
                    break;
                }
                last_frame = Some(frame);
            }
            let delay_ms = if any_active { 16 } else { 120 };
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
    });
}
