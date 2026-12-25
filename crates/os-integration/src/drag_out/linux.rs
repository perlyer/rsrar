//! Linux ephemeral FUSE3 mount + Wayland `text/uri-list` / Flatpak `FileTransfer` helper.

use std::path::Path;

use rsrar_core::CoreError;
use uuid::Uuid;

use super::{DragOutMode, DragSessionOutcome, drag_staging_root};

/// Prepares a `text/uri-list` payload on Linux using an ephemeral FUSE3 mount when available
/// in `LazyStream` mode, falling back cleanly to `FastStaging` when `/dev/fuse` is missing.
#[cfg(target_os = "linux")]
pub fn prepare_linux_drag_uri_list(
    mode: DragOutMode,
    entries: Vec<rsrar_vfs::VirtualDragEntry>,
    staged_dir: &Path,
    reader: rsrar_vfs::fuse_mount::linux_mount::LazyEntryReader,
) -> Result<
    (
        DragSessionOutcome,
        Option<rsrar_vfs::fuse_mount::linux_mount::FuseDragSession>,
    ),
    CoreError,
> {
    if mode == DragOutMode::LazyStream && rsrar_vfs::is_fuse_available() {
        let mount_point = drag_staging_root().join(format!("fuse-{}", Uuid::new_v4().simple()));
        let cfg = rsrar_vfs::FuseMountConfig {
            mount_point: mount_point.clone(),
            grace_period_secs: 30,
        };
        let uri_list = rsrar_vfs::build_uri_list(&mount_point, &entries);
        match rsrar_vfs::fuse_mount::linux_mount::mount_ephemeral_drag_fs(
            &cfg,
            entries.clone(),
            reader,
        ) {
            Ok(session) => {
                // Inside Flatpak, verify session D-Bus availability for the FileTransfer portal.
                if Path::new("/.flatpak-info").exists() {
                    let _ = zbus::blocking::Connection::session();
                }
                return Ok((
                    DragSessionOutcome {
                        mode: DragOutMode::LazyStream,
                        session_dir: Some(mount_point),
                        native_loop_started: true,
                        uri_list: Some(uri_list),
                    },
                    Some(session),
                ));
            }
            Err(_) => {
                // Graceful fallback to FastStaging below when fusermount3 is unavailable.
            }
        }
    }
    let uri_list = rsrar_vfs::build_uri_list(staged_dir, &entries);
    Ok((
        DragSessionOutcome {
            mode: DragOutMode::FastStaging,
            session_dir: Some(staged_dir.to_path_buf()),
            native_loop_started: false,
            uri_list: Some(uri_list),
        },
        None,
    ))
}
