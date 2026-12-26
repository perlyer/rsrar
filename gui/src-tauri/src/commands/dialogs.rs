//! Native OS file and directory picker dialogs (`NSOpenPanel` on macOS, `zenity`/`kdialog` on
//! Linux, WinForms dialog via `powershell -NoProfile` on Windows).

#![allow(clippy::needless_pass_by_value, clippy::unnecessary_wraps)]

/// Opens a native OS file-picker dialog to select a single archive.
#[tauri::command]
pub async fn pick_archive_file_dialog(app: tauri::AppHandle) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = tokio::sync::oneshot::channel::<Option<String>>();
        app.run_on_main_thread(move || {
            let selected = objc2::MainThreadMarker::new().and_then(|mtm| {
                let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
                panel.setCanChooseFiles(true);
                panel.setCanChooseDirectories(false);
                panel.setAllowsMultipleSelection(false);
                if panel.runModal() == 1 {
                    panel.URL().and_then(|u| u.path()).map(|p| p.to_string())
                } else {
                    None
                }
            });
            let _ = tx.send(selected);
        })
        .map_err(|e| e.to_string())?;
        Ok(rx.await.ok().flatten())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        let title = if super::settings::is_russian_locale(&super::settings::settings_get()) {
            "--title=Открыть архив"
        } else {
            "--title=Open Archive"
        };
        tauri::async_runtime::spawn_blocking(move || {
            run_linux_picker(&["--file-selection", title])
                .into_iter()
                .next()
        })
        .await
        .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        tauri::async_runtime::spawn_blocking(|| run_windows_picker(false, false).into_iter().next())
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = app;
        Ok(None)
    }
}

/// Opens a native OS folder-picker dialog allowing directory creation.
#[tauri::command]
pub async fn pick_directory_dialog(app: tauri::AppHandle) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = tokio::sync::oneshot::channel::<Option<String>>();
        app.run_on_main_thread(move || {
            let selected = objc2::MainThreadMarker::new().and_then(|mtm| {
                let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
                panel.setCanChooseFiles(false);
                panel.setCanChooseDirectories(true);
                panel.setCanCreateDirectories(true);
                panel.setAllowsMultipleSelection(false);
                if panel.runModal() == 1 {
                    panel.URL().and_then(|u| u.path()).map(|p| p.to_string())
                } else {
                    None
                }
            });
            let _ = tx.send(selected);
        })
        .map_err(|e| e.to_string())?;
        Ok(rx.await.ok().flatten())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        let title = if super::settings::is_russian_locale(&super::settings::settings_get()) {
            "--title=Выберите папку"
        } else {
            "--title=Select Folder"
        };
        tauri::async_runtime::spawn_blocking(move || {
            run_linux_picker(&["--file-selection", "--directory", title])
                .into_iter()
                .next()
        })
        .await
        .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        tauri::async_runtime::spawn_blocking(|| run_windows_picker(true, false).into_iter().next())
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = app;
        Ok(None)
    }
}

/// Opens a native OS multi-selection dialog for files (and optionally folders).
#[tauri::command]
pub async fn pick_input_paths_dialog(
    app: tauri::AppHandle,
    archives_only: bool,
) -> Result<Vec<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = tokio::sync::oneshot::channel::<Vec<String>>();
        app.run_on_main_thread(move || {
            let selected = objc2::MainThreadMarker::new().map_or_default(|mtm| {
                let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
                panel.setCanChooseFiles(true);
                panel.setCanChooseDirectories(!archives_only);
                panel.setAllowsMultipleSelection(true);
                if panel.runModal() == 1 {
                    let urls = panel.URLs();
                    let count = urls.count();
                    let mut out = Vec::with_capacity(count);
                    for i in 0..count {
                        if let Some(p) = urls.objectAtIndex(i).path() {
                            out.push(p.to_string());
                        }
                    }
                    out
                } else {
                    Vec::new()
                }
            });
            let _ = tx.send(selected);
        })
        .map_err(|e| e.to_string())?;
        Ok(rx.await.unwrap_or_default())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (app, archives_only);
        let title = if super::settings::is_russian_locale(&super::settings::settings_get()) {
            "--title=Выберите файлы"
        } else {
            "--title=Select Files"
        };
        tauri::async_runtime::spawn_blocking(move || {
            run_linux_picker(&["--file-selection", "--multiple", "--separator=\n", title])
        })
        .await
        .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (app, archives_only);
        tauri::async_runtime::spawn_blocking(|| run_windows_picker(false, true))
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (app, archives_only);
        Ok(Vec::new())
    }
}

#[cfg(target_os = "linux")]
fn run_linux_picker(zenity_args: &[&str]) -> Vec<String> {
    if let Ok(out) = std::process::Command::new("zenity")
        .args(zenity_args)
        .output()
        && out.status.success()
    {
        return String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    let is_dir = zenity_args.contains(&"--directory");
    let k_arg = if is_dir {
        "--getexistingdirectory"
    } else {
        "--getopenfilename"
    };
    if let Ok(out) = std::process::Command::new("kdialog").arg(k_arg).output()
        && out.status.success()
    {
        return String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    Vec::new()
}

#[cfg(target_os = "windows")]
fn run_windows_picker(directory: bool, multiple: bool) -> Vec<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let script = if directory {
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; if ($d.ShowDialog() -eq 'OK') { [Console]::Out.WriteLine($d.SelectedPath) }"
    } else if multiple {
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect = $true; if ($d.ShowDialog() -eq 'OK') { $d.FileNames | ForEach-Object { [Console]::Out.WriteLine($_) } }"
    } else {
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; if ($d.ShowDialog() -eq 'OK') { [Console]::Out.WriteLine($d.FileName) }"
    };
    if let Ok(out) = std::process::Command::new("powershell")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-NoProfile", "-STA", "-Command", script])
        .output()
        && out.status.success()
    {
        return String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    Vec::new()
}
