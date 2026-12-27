//! Shared application state for the Tauri v2 host (`rsrar-gui`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use parking_lot::Mutex;
use rsrar_core::{ArchiveReader, StorageBackend, TaintOrigin};
use rsrar_crypto::{PasswordProfile, SecretPassword};
use rsrar_os_integration::{LiveEditWatchHandle, PowerCountdownHandle, app_config_dir};
use rsrar_scheduler::TaskQueue;
use rsrar_vfs::{ArchiveIndex, EncodingId, SortField};

/// Cache key identifying a sorted/filtered directory view inside an [`ArchiveSession`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewportCacheKey {
    pub dir_node: u32,
    pub filter: String,
    pub sort_field: SortField,
    pub ascending: bool,
    pub encoding: EncodingId,
}

/// Cached sorted node IDs and precomputed byte totals for O(limit) viewport scrolling.
pub struct ViewportCache {
    pub key: ViewportCacheKey,
    pub view_ids: Vec<u32>,
    pub total_uncompressed: u64,
    pub total_compressed: u64,
}

/// Open archive session held exclusively in Rust memory.
pub struct ArchiveSession {
    pub source: String,
    pub local_path: Option<PathBuf>,
    pub name_hint: Option<PathBuf>,
    pub backend: Arc<dyn StorageBackend>,
    pub reader: Arc<dyn ArchiveReader>,
    pub password: Option<SecretPassword>,
    pub index: ArchiveIndex,
    pub viewport_cache: Option<ViewportCache>,
    pub taint: Option<TaintOrigin>,
    pub is_solid: bool,
    pub is_encrypted: bool,
    pub format_name: String,
    pub comment: Option<String>,
}

/// Active Live Edit watcher bound to a specific session entry.
pub struct LiveEditEntry {
    pub session_id: u32,
    pub node_id: u32,
    pub archive_path: String,
    pub handle: LiveEditWatchHandle,
}

/// Global Tauri managed state.
pub struct AppState {
    next_session_id: AtomicU32,
    pub is_russian: Arc<AtomicBool>,
    pub sessions: Mutex<HashMap<u32, ArchiveSession>>,
    pub queue: Arc<TaskQueue>,
    pub queue_sub_gens: Mutex<HashMap<String, u64>>,
    pub power_waiter_gen: Arc<AtomicU64>,
    pub live_watchers: Mutex<Vec<LiveEditEntry>>,
    pub vault_profiles: Mutex<Vec<PasswordProfile>>,
    pub power_countdown: Arc<Mutex<Option<PowerCountdownHandle>>>,
    pub pending_open_paths: Mutex<Vec<String>>,
    pub icon_cache: Mutex<HashMap<String, Vec<u8>>>,
    #[cfg(target_os = "linux")]
    pub fuse_sessions: Mutex<Vec<rsrar_vfs::fuse_mount::linux_mount::FuseDragSession>>,
}

impl Default for AppState {
    fn default() -> Self {
        let ru = crate::commands::settings::is_russian_locale(
            &crate::commands::settings::settings_get(),
        );
        Self {
            next_session_id: AtomicU32::new(1),
            is_russian: Arc::new(AtomicBool::new(ru)),
            sessions: Mutex::new(HashMap::new()),
            queue: Arc::new(TaskQueue::new()),
            queue_sub_gens: Mutex::new(HashMap::new()),
            power_waiter_gen: Arc::new(AtomicU64::new(0)),
            live_watchers: Mutex::new(Vec::new()),
            vault_profiles: Mutex::new(load_saved_vault_profiles()),
            power_countdown: Arc::new(Mutex::new(None)),
            pending_open_paths: Mutex::new(Vec::new()),
            icon_cache: Mutex::new(HashMap::new()),
            #[cfg(target_os = "linux")]
            fuse_sessions: Mutex::new(Vec::new()),
        }
    }
}

impl AppState {
    pub fn alloc_session_id(&self) -> u32 {
        self.next_session_id.fetch_add(1, Ordering::Relaxed)
    }
}

pub fn load_saved_vault_profiles() -> Vec<PasswordProfile> {
    app_config_dir()
        .map(|d| d.join("vault_profiles.json"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<Vec<PasswordProfile>>(&raw).ok())
        .unwrap_or_default()
}

pub fn persist_vault_profiles(profiles: &[PasswordProfile]) {
    let Some(dir) = app_config_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(profiles) {
        let _ = std::fs::write(dir.join("vault_profiles.json"), json);
    }
}
