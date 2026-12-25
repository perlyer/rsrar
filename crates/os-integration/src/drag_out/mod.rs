//! Platform-native Drag-Out staging GC, mode selector, clipboard binary builders, and lazy
//! OS drag engines (ADR 0004):
//! - macOS: `NSDraggingSession` + `NSFilePromiseProvider` (`objc2-app-kit`) with self-drop guard
//! - Windows: STA COM `IDataObject` (`CFSTR_FILEDESCRIPTORW` + `IStream` / `CF_HDROP`) + `SHDoDragDrop`
//! - Linux: ephemeral `fuser 0.23.0` read-only mount + `text/uri-list` / Flatpak portal fallback

mod descriptors;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rsrar_core::CoreError;
use uuid::Uuid;

pub use descriptors::{build_cf_hdrop_payload, build_file_group_descriptor_w};
#[cfg(target_os = "linux")]
pub use linux::prepare_linux_drag_uri_list;
#[cfg(target_os = "macos")]
pub use macos::start_macos_drag_session;
#[cfg(target_os = "windows")]
pub use windows::start_windows_drag_session;

/// Threshold separating fast staging (`Mode A`) from lazy streaming (`Mode B`): `64 MiB`.
pub const LAZY_DRAG_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;

/// Selected Drag-Out delivery strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOutMode {
    /// Extract selected entries to a `0700` session dir and start OS drag loop.
    FastStaging,
    /// Lazy streaming (`NSFilePromiseProvider` / Win32 `IStream` / Linux FUSE3).
    LazyStream,
}

/// Callback invoked by OS lazy file promise delegates to extract into a destination folder.
pub type FulfillPromiseFn = Arc<dyn Fn(&Path) -> Result<(), CoreError> + Send + Sync>;

/// Callback descriptor for a single lazy file promised to an OS drop target.
pub struct DragPromiseItem {
    pub file_name: String,
    pub uncompressed_size: u64,
    pub mtime_unix: Option<i64>,
    /// Extracts the entry into the supplied destination directory via `CapStdExtractionSink`.
    pub fulfill_to_dir: FulfillPromiseFn,
}

impl std::fmt::Debug for DragPromiseItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragPromiseItem")
            .field("file_name", &self.file_name)
            .field("uncompressed_size", &self.uncompressed_size)
            .field("mtime_unix", &self.mtime_unix)
            .finish_non_exhaustive()
    }
}

/// Result returned after initiating a platform Drag-Out gesture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DragSessionOutcome {
    pub mode: DragOutMode,
    pub session_dir: Option<PathBuf>,
    pub native_loop_started: bool,
    pub uri_list: Option<String>,
}

/// Chooses the drag-out strategy for the given total uncompressed selection size.
pub const fn select_drag_mode(total_selected_bytes: u64) -> DragOutMode {
    if total_selected_bytes < LAZY_DRAG_THRESHOLD_BYTES {
        DragOutMode::FastStaging
    } else {
        DragOutMode::LazyStream
    }
}

/// Returns the base directory holding ephemeral Drag-Out staging folders.
pub fn drag_staging_root() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(runtime).join("rsrar-dnd");
    }
    std::env::temp_dir().join("rsrar-dnd")
}

/// Creates a new isolated `0700` staging directory for a single drag session.
pub fn create_drag_session_dir() -> Result<PathBuf, CoreError> {
    let dir = drag_staging_root().join(Uuid::new_v4().simple().to_string());
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// Removes orphaned drag session folders older than `max_age`.
pub fn sweep_stale_drag_sessions(max_age: Duration) -> usize {
    let root = drag_staging_root();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        if is_older_than(&path, now, max_age) && std::fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn is_older_than(path: &Path, now: SystemTime, max_age: Duration) -> bool {
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|modified| now.duration_since(modified).ok())
        .is_some_and(|age| age >= max_age)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::descriptors::WINDOWS_EPOCH_DIFF_100NS;
    use super::*;

    #[test]
    fn builds_valid_cf_hdrop_header_and_utf16_list() {
        let payload = build_cf_hdrop_payload(&[PathBuf::from("C:\\a.txt"), PathBuf::from("D:\\b")]);
        assert_eq!(u32::from_le_bytes(payload[0..4].try_into().unwrap()), 20);
        assert_eq!(u32::from_le_bytes(payload[16..20].try_into().unwrap()), 1);
        assert!(payload.ends_with(&[0, 0, 0, 0]));
        let u16s: Vec<u16> = payload[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        let text = String::from_utf16(&u16s).unwrap();
        assert_eq!(text, "C:\\a.txt\0D:\\b\0\0");
    }

    #[test]
    fn builds_valid_file_group_descriptor_w_records() {
        let buf = build_file_group_descriptor_w(&[("folder/hello.bin", 0x1_0000_002A, Some(0))]);
        assert_eq!(buf.len(), 4 + 592);
        assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()), 1);
        let rec = &buf[4..];
        let flags = u32::from_le_bytes(rec[0..4].try_into().unwrap());
        assert_ne!(flags & 0x0040, 0); // FD_FILESIZE
        assert_ne!(flags & 0x0020, 0); // FD_WRITESTIME
        assert_eq!(
            u64::from_le_bytes(rec[56..64].try_into().unwrap()),
            WINDOWS_EPOCH_DIFF_100NS
        );
        assert_eq!(u32::from_le_bytes(rec[64..68].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(rec[68..72].try_into().unwrap()), 0x2A);
        let name_u16: Vec<u16> = rec[72..72 + 18]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        assert_eq!(String::from_utf16(&name_u16).unwrap(), "hello.bin");
    }

    #[test]
    fn selects_lazy_stream_at_64_mib_threshold() {
        assert_eq!(
            select_drag_mode(LAZY_DRAG_THRESHOLD_BYTES - 1),
            DragOutMode::FastStaging
        );
        assert_eq!(
            select_drag_mode(LAZY_DRAG_THRESHOLD_BYTES),
            DragOutMode::LazyStream
        );
    }
}
