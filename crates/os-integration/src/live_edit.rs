//! Live Edit external editor watcher (`notify 9.0.1`) with `BLAKE3` content hash verification
//! and `0700` session sandboxing (handles atomic save-via-rename in VS Code / Zed).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use notify::{Event, RecursiveMode, Watcher};
use parking_lot::Mutex;
use rsrar_core::CoreError;
use serde::{Deserialize, Serialize};

/// Change event emitted when an externally edited file's `BLAKE3` digest changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveEditChangeEvent {
    pub session_id: u32,
    pub node_id: u32,
    pub archive_path: String,
    pub temp_file_path: PathBuf,
    pub new_blake3_hex: String,
}

/// Active Live Edit watch handle monitoring the parent `0700` sandbox folder.
pub struct LiveEditWatchHandle {
    pub sandbox_dir: PathBuf,
    pub temp_file: PathBuf,
    stop: Arc<AtomicBool>,
    watcher: Option<notify::RecommendedWatcher>,
}

impl std::fmt::Debug for LiveEditWatchHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveEditWatchHandle")
            .field("sandbox_dir", &self.sandbox_dir)
            .field("temp_file", &self.temp_file)
            .finish_non_exhaustive()
    }
}

impl Drop for LiveEditWatchHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        drop(self.watcher.take());
        let _ = std::fs::remove_dir_all(&self.sandbox_dir);
    }
}

/// Creates an isolated `0700` Live Edit sandbox folder (`$TMPDIR/rsrar-edit/<uuid>`).
pub fn create_live_edit_sandbox_dir() -> Result<PathBuf, CoreError> {
    let root = std::env::temp_dir().join("rsrar-edit");
    crate::create_private_session_dir(&root)
}

fn hash_file_blake3(path: &Path) -> std::io::Result<blake3::Hash> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let _ = hasher.update_reader(&mut file)?;
    Ok(hasher.finalize())
}

/// Attaches a `notify` watcher to an existing `0700` `sandbox_dir` monitoring `temp_file`
/// for content changes (including atomic save-via-rename in external editors).
pub fn watch_live_edit_file<F>(
    session_id: u32,
    node_id: u32,
    archive_path: String,
    sandbox_dir: PathBuf,
    temp_file: PathBuf,
    on_change: F,
) -> Result<LiveEditWatchHandle, CoreError>
where
    F: Fn(LiveEditChangeEvent) + Send + Sync + 'static,
{
    let initial_hash = hash_file_blake3(&temp_file)?;
    let last_hash = Arc::new(Mutex::new(*initial_hash.as_bytes()));
    let stop = Arc::new(AtomicBool::new(false));

    let watch_target = temp_file.clone();
    let hash_ref = Arc::clone(&last_hash);
    let stop_ref = Arc::clone(&stop);

    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        if stop_ref.load(Ordering::Acquire) {
            return;
        }
        let Ok(_event) = res else {
            return;
        };
        let Ok(digest) = hash_file_blake3(&watch_target) else {
            return;
        };
        let new_bytes = *digest.as_bytes();
        let changed = {
            let mut prev = hash_ref.lock();
            if *prev == new_bytes {
                false
            } else {
                *prev = new_bytes;
                true
            }
        };
        if !changed {
            return;
        }
        on_change(LiveEditChangeEvent {
            session_id,
            node_id,
            archive_path: archive_path.clone(),
            temp_file_path: watch_target.clone(),
            new_blake3_hex: digest.to_hex().to_string(),
        });
    })
    .map_err(|e| CoreError::Io(std::io::Error::other(format!("notify init: {e}"))))?;

    watcher
        .watch(&sandbox_dir, RecursiveMode::NonRecursive)
        .map_err(|e| CoreError::Io(std::io::Error::other(format!("notify watch: {e}"))))?;

    Ok(LiveEditWatchHandle {
        sandbox_dir,
        temp_file,
        stop,
        watcher: Some(watcher),
    })
}

/// Writes `content` into a `0700` sandbox folder and watches its parent directory for atomic saves.
pub fn start_live_edit_watch<F>(
    session_id: u32,
    node_id: u32,
    archive_path: String,
    file_name: &str,
    content: &[u8],
    on_change: F,
) -> Result<LiveEditWatchHandle, CoreError>
where
    F: Fn(LiveEditChangeEvent) + Send + Sync + 'static,
{
    let sandbox_dir = create_live_edit_sandbox_dir()?;
    let safe_name = Path::new(file_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("edited.bin");
    let temp_file = sandbox_dir.join(safe_name);
    std::fs::write(&temp_file, content)?;
    watch_live_edit_file(
        session_id,
        node_id,
        archive_path,
        sandbox_dir,
        temp_file,
        on_change,
    )
}

/// Removes orphaned Live Edit sandbox folders (`$TMPDIR/rsrar-edit/*`) older than `max_age`.
pub fn sweep_stale_live_edit_dirs(max_age: Duration) -> usize {
    let root = std::env::temp_dir().join("rsrar-edit");
    crate::sweep_stale_session_dirs(&root, max_age, None)
}

/// Opens a local file or directory in the user's default OS application / file manager
/// without invoking an intermediate shell.
pub fn open_path_in_default_app(path: &Path) -> Result<(), CoreError> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSString, NSURL};
        let path_str = path.to_string_lossy();
        let ns_path = NSString::from_str(&path_str);
        let url = NSURL::fileURLWithPath(&ns_path);
        let ok = NSWorkspace::sharedWorkspace().openURL(&url);
        if !ok {
            return Err(CoreError::Io(std::io::Error::other(format!(
                "NSWorkspace failed to open {}",
                path.display()
            ))));
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(CoreError::Io)?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(CoreError::Io)?;
        Ok(())
    }
}
