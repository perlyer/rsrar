//! Persistent app settings, system diagnostics, cache cleanup, GitHub link opener,
//! and auto-update check commands.

#![allow(clippy::needless_pass_by_value)]

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rsrar_cli::{DEFAULT_GITHUB_URL, check_for_updates};
use rsrar_core::IoPriority;
use rsrar_os_integration::{
    app_config_dir, install_os_context_menus, is_distro_packaged, open_path_in_default_app,
    register_default_file_associations, user_home_dir,
};
use serde::{Deserialize, Serialize};
use tauri_plugin_updater::UpdaterExt;

fn default_language() -> String {
    "auto".to_owned()
}
fn default_theme() -> String {
    "system".to_owned()
}
fn default_ui_scale() -> u16 {
    100
}
fn default_row_density() -> String {
    "normal".to_owned()
}
fn default_true() -> bool {
    true
}
fn default_encoding() -> String {
    "auto".to_owned()
}
fn default_smart_extract() -> String {
    "auto".to_owned()
}
fn default_overwrite() -> String {
    "prompt".to_owned()
}
fn default_extract_dir_mode() -> String {
    "beside".to_owned()
}
fn default_custom_extract_dir() -> String {
    "~/Downloads".to_owned()
}
fn default_create_format() -> String {
    "tar.zst".to_owned()
}
fn default_create_level() -> u8 {
    3
}
fn default_zip_bomb_max_ratio() -> u64 {
    1_000
}
fn default_free_space_reserve_mb() -> u64 {
    512
}
fn default_io_priority() -> String {
    "normal".to_owned()
}
fn default_remote_cache_pages() -> usize {
    rsrar_vfs::DEFAULT_CACHE_PAGES
}
fn default_update_channel() -> String {
    "stable".to_owned()
}
fn default_github_url() -> String {
    DEFAULT_GITHUB_URL.to_owned()
}

/// Persistent desktop preferences saved in the OS config directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettingsDto {
    // Interface
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: u16,
    #[serde(default = "default_row_density")]
    pub row_density: String,
    #[serde(default = "default_true")]
    pub show_tree_by_default: bool,
    #[serde(default = "default_true")]
    pub show_inspector_by_default: bool,
    #[serde(default = "default_true")]
    pub auto_preview_readme: bool,
    #[serde(default = "default_encoding")]
    pub default_encoding: String,

    // Extraction
    #[serde(default = "default_smart_extract")]
    pub default_smart_extract: String,
    #[serde(default = "default_overwrite")]
    pub default_overwrite: String,
    #[serde(default = "default_extract_dir_mode")]
    pub default_extract_dir_mode: String,
    #[serde(default = "default_custom_extract_dir")]
    pub custom_extract_dir: String,
    #[serde(default = "default_true")]
    pub skip_os_junk: bool,
    #[serde(default = "default_true")]
    pub preserve_permissions: bool,
    #[serde(default)]
    pub open_folder_after_extract: bool,

    // Compression
    #[serde(default = "default_create_format")]
    pub default_create_format: String,
    #[serde(default = "default_create_level")]
    pub default_create_level: u8,
    #[serde(default = "default_true")]
    pub default_smart_compress: bool,
    #[serde(default)]
    pub default_respect_gitignore: bool,
    #[serde(default = "default_true")]
    pub default_encrypt_headers: bool,

    // Security
    #[serde(default = "default_true")]
    pub preserve_motw: bool,
    #[serde(default)]
    pub allow_unsafe_links: bool,
    #[serde(default = "default_zip_bomb_max_ratio")]
    pub zip_bomb_max_ratio: u64,
    #[serde(default = "default_free_space_reserve_mb")]
    pub free_space_reserve_mb: u64,

    // System & Cache
    #[serde(default = "default_io_priority")]
    pub io_priority: String,
    #[serde(default = "default_remote_cache_pages")]
    pub remote_cache_pages: usize,

    // Updates & About
    #[serde(default = "default_true")]
    pub auto_update: bool,
    #[serde(default = "default_update_channel")]
    pub update_channel: String,
    #[serde(default = "default_github_url")]
    pub github_url: String,
}

impl Default for AppSettingsDto {
    fn default() -> Self {
        Self {
            language: default_language(),
            theme: default_theme(),
            ui_scale: default_ui_scale(),
            row_density: default_row_density(),
            show_tree_by_default: true,
            show_inspector_by_default: true,
            auto_preview_readme: true,
            default_encoding: default_encoding(),
            default_smart_extract: default_smart_extract(),
            default_overwrite: default_overwrite(),
            default_extract_dir_mode: default_extract_dir_mode(),
            custom_extract_dir: default_custom_extract_dir(),
            skip_os_junk: true,
            preserve_permissions: true,
            open_folder_after_extract: false,
            default_create_format: default_create_format(),
            default_create_level: default_create_level(),
            default_smart_compress: true,
            default_respect_gitignore: false,
            default_encrypt_headers: true,
            preserve_motw: true,
            allow_unsafe_links: false,
            zip_bomb_max_ratio: default_zip_bomb_max_ratio(),
            free_space_reserve_mb: default_free_space_reserve_mb(),
            io_priority: default_io_priority(),
            remote_cache_pages: default_remote_cache_pages(),
            auto_update: true,
            update_channel: default_update_channel(),
            github_url: default_github_url(),
        }
    }
}

/// Live system, sandbox, external RAR, and cache diagnostics shown in Settings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemDiagnosticsDto {
    pub version: String,
    pub os_arch: String,
    pub sandbox_mechanism: String,
    pub external_rar: Option<String>,
    pub external_unrar: Option<String>,
    pub settings_path: String,
    pub drag_staging_bytes: u64,
}

/// Result returned when checking for a newer release.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusDto {
    pub status: String,
    pub current_version: String,
    pub latest_version: String,
    pub auto_update_enabled: bool,
    pub channel: String,
    pub checked_at_unix: u64,
    pub can_install: bool,
    pub download_url: Option<String>,
    pub notes: Option<String>,
    pub message: String,
}

/// Returns `true` when the active UI language resolves to Russian (`"ru"`).
#[must_use]
pub(crate) fn is_russian_locale(cfg: &AppSettingsDto) -> bool {
    match cfg.language.as_str() {
        "ru" => true,
        "en" => false,
        _ => ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(std::env::var_os)
            .is_some_and(|v| v.to_string_lossy().to_ascii_lowercase().starts_with("ru")),
    }
}

/// Maps the configured `io_priority` setting to [`IoPriority`].
pub(crate) fn configured_io_priority(cfg: &AppSettingsDto) -> IoPriority {
    match cfg.io_priority.as_str() {
        "low" => IoPriority::Low,
        "high" => IoPriority::High,
        _ => IoPriority::Normal,
    }
}

/// Opens a local directory in Finder / Explorer / file manager without invoking a shell.
pub fn reveal_local_directory(dir: &Path) {
    let _ = open_path_in_default_app(dir);
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in rd.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn settings_file_path() -> Option<PathBuf> {
    app_config_dir().map(|d| d.join("settings.json"))
}

fn sanitize(mut s: AppSettingsDto) -> AppSettingsDto {
    if !matches!(s.language.as_str(), "auto" | "en" | "ru") {
        s.language = default_language();
    }
    if !matches!(s.theme.as_str(), "system" | "light" | "dark") {
        s.theme = default_theme();
    }
    s.ui_scale = if s.ui_scale == 0 {
        default_ui_scale()
    } else {
        s.ui_scale.clamp(80, 160)
    };
    if !matches!(s.row_density.as_str(), "compact" | "normal" | "comfortable") {
        s.row_density = default_row_density();
    }
    if s.default_encoding != "auto" {
        if let Some(enc) = rsrar_vfs::EncodingId::from_label(&s.default_encoding) {
            enc.code().clone_into(&mut s.default_encoding);
        } else {
            s.default_encoding = default_encoding();
        }
    }
    if !matches!(
        s.default_smart_extract.as_str(),
        "auto" | "always" | "never"
    ) {
        s.default_smart_extract = default_smart_extract();
    }
    if !matches!(
        s.default_overwrite.as_str(),
        "prompt" | "always" | "skip" | "rename" | "newer" | "fail"
    ) {
        s.default_overwrite = default_overwrite();
    }
    if !matches!(s.default_extract_dir_mode.as_str(), "beside" | "custom") {
        s.default_extract_dir_mode = default_extract_dir_mode();
    }
    if s.custom_extract_dir.trim().is_empty() {
        s.custom_extract_dir = default_custom_extract_dir();
    }
    if !matches!(
        s.default_create_format.as_str(),
        "tar.zst" | "7z" | "zip" | "tar.xz" | "tar.gz" | "tar.zst.rsrar"
    ) {
        s.default_create_format = default_create_format();
    }
    s.default_create_level = s.default_create_level.min(9);
    s.zip_bomb_max_ratio = s.zip_bomb_max_ratio.clamp(100, 50_000);
    s.free_space_reserve_mb = s.free_space_reserve_mb.clamp(64, 16_384);
    if !matches!(s.io_priority.as_str(), "low" | "normal" | "high") {
        s.io_priority = default_io_priority();
    }
    s.remote_cache_pages = s.remote_cache_pages.clamp(32, 2048);
    if !matches!(s.update_channel.as_str(), "stable" | "beta") {
        s.update_channel = default_update_channel();
    }
    if !s.github_url.starts_with("https://") {
        s.github_url = default_github_url();
    }
    s
}

/// Loads persisted user settings or returns defaults.
#[tauri::command]
pub fn settings_get() -> AppSettingsDto {
    settings_file_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<AppSettingsDto>(&raw).ok())
        .map_or_else(AppSettingsDto::default, sanitize)
}

/// Persists validated user settings to the OS application config directory.
#[tauri::command]
pub fn settings_save(
    state: tauri::State<'_, crate::state::AppState>,
    settings: AppSettingsDto,
) -> Result<AppSettingsDto, String> {
    let clean = sanitize(settings);
    let path = settings_file_path().ok_or_else(|| "config directory unavailable".to_owned())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    state.is_russian.store(
        is_russian_locale(&clean),
        std::sync::atomic::Ordering::Relaxed,
    );
    Ok(clean)
}

/// Returns live platform, sandbox, external RAR, config path, and staging cache diagnostics.
#[tauri::command]
pub fn settings_get_diagnostics() -> SystemDiagnosticsDto {
    let engines = rsrar_formats::SandboxedRarReader::discover_external_engines();
    let sandbox_mechanism = if cfg!(target_os = "macos") {
        "macOS Seatbelt + cap-std"
    } else if cfg!(target_os = "linux") {
        "Linux Landlock + seccomp + cap-std"
    } else if cfg!(target_os = "windows") {
        "Windows JobObject (1 GiB/UI cap, no FS/net jail) + cap-std"
    } else {
        "cap-std"
    };
    let staging = rsrar_os_integration::drag_staging_root();
    SystemDiagnosticsDto {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        os_arch: format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH),
        sandbox_mechanism: sandbox_mechanism.to_owned(),
        external_rar: engines.rar_bin.map(|p| p.display().to_string()),
        external_unrar: engines.unrar_bin.map(|p| p.display().to_string()),
        settings_path: settings_file_path().map_or_else(String::new, |p| p.display().to_string()),
        drag_staging_bytes: dir_size_bytes(&staging),
    }
}

/// Cleans temporary drag-out staging sessions, stale Live Edit sandboxes, remote L2 cache,
/// and the in-memory OS icon cache.
#[tauri::command]
pub fn settings_clear_cache(state: tauri::State<'_, crate::state::AppState>) -> u64 {
    let mut cleaned = rsrar_os_integration::sweep_stale_drag_sessions(Duration::ZERO);
    cleaned += rsrar_os_integration::sweep_stale_live_edit_dirs(Duration::ZERO);
    let remote_dir = std::env::temp_dir().join("rsrar-remote-cache");
    if remote_dir.is_dir() && std::fs::remove_dir_all(&remote_dir).is_ok() {
        cleaned += 1;
    }
    let icons_cleared = state.icon_cache.lock().len();
    state.icon_cache.lock().clear();
    u64::try_from(cleaned + usize::from(icons_cleared > 0)).unwrap_or(0)
}

fn build_updater(
    app: &tauri::AppHandle,
    custom_ep: Option<&str>,
) -> tauri_plugin_updater::UpdaterBuilder {
    let ub = app.updater_builder();
    if let Some(ep_str) = custom_ep
        && let Ok(parsed_url) = tauri::Url::parse(ep_str)
        && let Ok(with_ep) = ub.endpoints(vec![parsed_url])
    {
        return with_ep;
    }
    app.updater_builder()
}

/// Checks GitHub Releases via `tauri-plugin-updater` (with minisign verification) and falls back
/// to the GitHub Releases API when running beta/unsigned channels.
#[tauri::command]
pub async fn app_check_update(app: tauri::AppHandle) -> Result<UpdateStatusDto, String> {
    let current = env!("CARGO_PKG_VERSION").to_owned();
    let cfg = settings_get();
    let ru = is_russian_locale(&cfg);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());

    if is_distro_packaged() {
        return Ok(UpdateStatusDto {
            status: "managed_by_distro".to_owned(),
            current_version: current.clone(),
            latest_version: current,
            auto_update_enabled: false,
            channel: cfg.update_channel,
            checked_at_unix: now,
            can_install: false,
            download_url: None,
            notes: None,
            message: if ru {
                "Обновления управляются пакетным менеджером вашей системы".to_owned()
            } else {
                "Updates are managed by your system package manager".to_owned()
            },
        });
    }

    let custom_ep = std::env::var("RSRAR_UPDATER_ENDPOINT")
        .ok()
        .filter(|s| !s.trim().is_empty());

    // Try signed Tauri updater first on stable channel (or when RSRAR_UPDATER_ENDPOINT is set).
    if (cfg.update_channel == "stable" || custom_ep.is_some())
        && let Ok(updater) = build_updater(&app, custom_ep.as_deref()).build()
    {
        match updater.check().await {
            Ok(Some(update)) => {
                return Ok(UpdateStatusDto {
                    status: "available".to_owned(),
                    latest_version: update.version.clone(),
                    current_version: current,
                    auto_update_enabled: cfg.auto_update,
                    channel: cfg.update_channel,
                    checked_at_unix: now,
                    can_install: true,
                    download_url: Some(update.download_url.to_string()),
                    notes: update.body.clone(),
                    message: if ru {
                        format!("Доступно подписанное обновление v{}", update.version)
                    } else {
                        format!("Signed update v{} is available", update.version)
                    },
                });
            }
            Ok(None) => {
                return Ok(UpdateStatusDto {
                    status: "up_to_date".to_owned(),
                    latest_version: current.clone(),
                    current_version: current.clone(),
                    auto_update_enabled: cfg.auto_update,
                    channel: cfg.update_channel,
                    checked_at_unix: now,
                    can_install: false,
                    download_url: None,
                    notes: None,
                    message: if ru {
                        format!("Установлена последняя версия v{current}")
                    } else {
                        format!("You are running the latest version v{current}")
                    },
                });
            }
            Err(_) => {
                // Fall through to GitHub Releases API check (e.g. before first binary release or 404 on latest.json).
            }
        }
    }

    let channel = cfg.update_channel.clone();
    let auto_enabled = cfg.auto_update;
    let current_clone = current.clone();
    let report_res = tauri::async_runtime::spawn_blocking(move || {
        check_for_updates(&current_clone, &channel, custom_ep.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?;

    match report_res {
        Ok(r) => {
            let msg = if ru {
                match r.status.as_str() {
                    "available" => format!(
                        "Доступно обновление v{} (установлена v{})",
                        r.latest_version, r.current_version
                    ),
                    "managed_by_distro" => format!(
                        "Обновления управляются пакетным менеджером ОС (v{})",
                        r.current_version
                    ),
                    _ => format!("Установлена последняя версия v{}", r.current_version),
                }
            } else {
                r.message
            };
            Ok(UpdateStatusDto {
                can_install: false,
                status: r.status,
                current_version: r.current_version,
                latest_version: r.latest_version,
                auto_update_enabled: auto_enabled,
                channel: r.channel,
                checked_at_unix: now,
                download_url: r.download_url,
                notes: r.notes,
                message: msg,
            })
        }
        Err(e) => Ok(UpdateStatusDto {
            status: "error".to_owned(),
            current_version: current.clone(),
            latest_version: current,
            auto_update_enabled: auto_enabled,
            channel: cfg.update_channel,
            checked_at_unix: now,
            can_install: false,
            download_url: None,
            notes: None,
            message: if ru {
                format!("Не удалось проверить обновления: {e}")
            } else {
                format!("Failed to check for updates: {e}")
            },
        }),
    }
}

/// Downloads, cryptographically verifies (Ed25519 minisign), and installs an available update.
#[tauri::command]
pub async fn app_install_update(app: tauri::AppHandle) -> Result<String, String> {
    if is_distro_packaged() {
        return Err("In-app updates are disabled in distro-packaged builds".to_owned());
    }
    let custom_ep = std::env::var("RSRAR_UPDATER_ENDPOINT")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let ru = is_russian_locale(&settings_get());
    let updater = build_updater(&app, custom_ep.as_deref())
        .build()
        .map_err(|e| e.to_string())?;
    let update = updater
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            if ru {
                "Обновление уже установлено или более не доступно".to_owned()
            } else {
                "Update is already installed or no longer available".to_owned()
            }
        })?;
    let ver = update.version.clone();
    update
        .download_and_install(|_chunk_len, _content_len| {}, || {})
        .await
        .map_err(|e| format!("Failed to download or verify update signature: {e}"))?;
    Ok(ver)
}

/// Opens an `https://` URL in the user's default system browser without invoking a shell.
#[tauri::command]
pub fn app_open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Only valid https:// links are allowed".to_owned());
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSString, NSURL};
        let ns_str = NSString::from_str(&url);
        let ns_url = NSURL::URLWithString(&ns_str).ok_or_else(|| "invalid URL".to_owned())?;
        let ok = NSWorkspace::sharedWorkspace().openURL(&ns_url);
        if !ok {
            return Err("failed to open URL in browser".to_owned());
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &url])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Registers `rsrar` as the default OS handler for `.rar`, `.7z`, `.zip`, `.tar.zst`, `.rsrar`, etc.
#[tauri::command]
pub fn os_register_file_associations() -> Result<usize, String> {
    let exe = std::env::current_exe()
        .map_or_else(|_| "rsrar-gui".to_owned(), |p| p.display().to_string());
    let home = user_home_dir();
    register_default_file_associations("dev.rsrar.desktop", &exe, home.as_deref())
        .map_err(|e| e.to_string())
}

/// Installs OS context-menu actions (macOS Finder Quick Actions, Windows Explorer verbs, Linux menus).
#[tauri::command]
pub fn os_install_context_menu() -> Result<usize, String> {
    let home =
        user_home_dir().ok_or_else(|| "HOME / USERPROFILE directory unavailable".to_owned())?;
    let exe = std::env::current_exe()
        .map_or_else(|_| "rsrar-gui".to_owned(), |p| p.display().to_string());
    install_os_context_menus(&home, &exe)
        .map(|list| list.len())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use base64::Engine;
    use minisign_verify::{PublicKey, Signature};
    use rsrar_cli::{check_for_updates, current_updater_target};

    const SIGNED_TEST_PAYLOAD: &[u8] = b"rsrar-updater-verification-payload-v0.1.0";
    const SIGNED_TEST_SIG_B64: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVROEFoT1JkVlFySFdQY2JGQlJRSHZZSkQzZXQyNDRGdlVqVllNK3FUNlpyaVFLNmE5MG1XcUVnQlEvYkgwTmhRSEhYOFYwU3ZtU3ppNXE2VXM4aEcrRk8raGE2aGNtdGdFPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4NTY2MTU3CWZpbGU6cGF5bG9hZC5iaW4KUEppZ3h5eG9qTkJEZ3dtdGNJaUwrbyt3WStZdm9QOEtJVWtLc0M1YXQ3MXg3ZjNRcncvMkI2S2NsRTNTOE1uNDYxdWtKeHAvVlRDUG5pN0p4eUwyQ1E9PQo=";

    #[test]
    fn tauri_conf_updater_pubkey_and_e2e_signed_update_flow_verify() {
        let conf_raw = include_str!("../../tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(conf_raw).unwrap();

        assert_eq!(conf["version"].as_str().unwrap(), env!("CARGO_PKG_VERSION"));
        assert_eq!(
            conf["bundle"]["createUpdaterArtifacts"].as_bool(),
            Some(true)
        );
        let endpoints = conf["plugins"]["updater"]["endpoints"].as_array().unwrap();
        assert_eq!(
            endpoints.first().and_then(serde_json::Value::as_str),
            Some("https://github.com/perlyer/rsrar/releases/latest/download/latest.json")
        );

        let pubkey_b64 = conf["plugins"]["updater"]["pubkey"].as_str().unwrap();
        let pubkey_box = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(pubkey_b64.trim())
                .unwrap(),
        )
        .unwrap();
        let public_key = PublicKey::decode(&pubkey_box).unwrap();

        // Spin up a local HTTP release server serving latest.json + signed artifact.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let target = current_updater_target();
        let artifact_url = format!("http://{addr}/rsrar.app.tar.gz");
        let manifest_body = serde_json::json!({
            "version": "0.2.0",
            "notes": "Signed updater E2E verification",
            "pub_date": "2026-12-25T20:35:00Z",
            "platforms": {
                target: {
                    "signature": SIGNED_TEST_SIG_B64,
                    "url": artifact_url
                }
            }
        })
        .to_string();

        let srv = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req = [0u8; 1024];
                let n = stream.read(&mut req).unwrap_or(0);
                let head = String::from_utf8_lossy(&req[..n]);
                if head.starts_with("GET /latest.json") {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        manifest_body.len(),
                        manifest_body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        SIGNED_TEST_PAYLOAD.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(SIGNED_TEST_PAYLOAD);
                }
            }
        });

        let endpoint = format!("http://{addr}/latest.json");
        let report =
            check_for_updates(env!("CARGO_PKG_VERSION"), "stable", Some(&endpoint)).unwrap();
        assert_eq!(report.status, "available");
        assert_eq!(report.latest_version, "0.2.0");

        let dl_url = report.download_url.unwrap();
        let downloaded = reqwest::blocking::get(&dl_url).unwrap().bytes().unwrap();
        let sig_box = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(report.signature.unwrap().trim())
                .unwrap(),
        )
        .unwrap();
        let signature = Signature::decode(&sig_box).unwrap();

        // Genuine signed payload verifies cleanly with tauri.conf.json's public key.
        public_key
            .verify(&downloaded, &signature, true)
            .expect("Updater Ed25519 minisign verification must succeed");

        // Tampered payload MUST fail signature verification.
        let mut tampered = downloaded.to_vec();
        tampered[0] ^= 0xFF;
        assert!(
            public_key.verify(&tampered, &signature, true).is_err(),
            "Tampered update payload must be rejected by minisign"
        );

        let _ = srv.join();
    }
}
