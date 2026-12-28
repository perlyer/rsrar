//! Ephemeral read-only FUSE virtual drag-out table, grace tracker, and Linux `fuser 0.23.0`
//! mount support (ADR 0004).

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// Virtual entry exposed in an ephemeral Drag-Out FUSE mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDragEntry {
    pub inode: u64,
    pub name: String,
    pub entry_index: u32,
    pub size: u64,
    pub mtime_unix: i64,
    pub mode: u16,
}

/// Configuration for a lazy FUSE Drag-Out mount session on Linux.
#[derive(Debug, Clone)]
pub struct FuseMountConfig {
    pub mount_point: PathBuf,
    /// Grace delay after the last file handle closes (protects against Hyprland/Wayland
    /// spurious `wl_data_device.leave` / `cancelled` events).
    pub grace_period_secs: u64,
}

impl Default for FuseMountConfig {
    fn default() -> Self {
        Self {
            mount_point: PathBuf::new(),
            grace_period_secs: 30,
        }
    }
}

#[derive(Debug)]
struct GraceState {
    open_handles: usize,
    ever_opened: bool,
    last_close: Option<Instant>,
}

/// Tracks active open handles and a post-close grace period before unmounting FUSE.
#[derive(Debug)]
pub struct FuseGraceTracker {
    state: Mutex<GraceState>,
    grace_period: Duration,
}

impl FuseGraceTracker {
    /// Creates a new tracker with the given grace duration after the last close.
    pub fn new(grace_period: Duration) -> Self {
        Self {
            state: Mutex::new(GraceState {
                open_handles: 0,
                ever_opened: false,
                last_close: None,
            }),
            grace_period,
        }
    }

    /// Marks an open file handle as active.
    pub fn on_open(&self) {
        let mut st = self.state.lock();
        st.ever_opened = true;
        st.open_handles = st.open_handles.saturating_add(1);
        st.last_close = None;
    }

    /// Marks a file handle as released at `now`.
    pub fn on_release_at(&self, now: Instant) {
        let mut st = self.state.lock();
        if st.open_handles == 0 {
            return;
        }
        st.open_handles -= 1;
        if st.open_handles == 0 {
            st.last_close = Some(now);
        }
    }

    /// Marks a file handle as released at the current instant.
    pub fn on_release(&self) {
        self.on_release_at(Instant::now());
    }

    /// Returns the number of currently open file handles.
    pub fn open_count(&self) -> usize {
        self.state.lock().open_handles
    }

    /// Returns `true` if no handles are open and the grace period has elapsed.
    pub fn should_unmount(&self, now: Instant) -> bool {
        let st = self.state.lock();
        if st.open_handles > 0 || !st.ever_opened {
            return false;
        }
        st.last_close
            .is_some_and(|closed| now.duration_since(closed) >= self.grace_period)
    }
}

/// Returns `true` if `/dev/fuse` is accessible on this Linux host.
pub fn is_fuse_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new("/dev/fuse").exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Deterministically normalizes and deduplicates dragged virtual entry filenames for both
/// `text/uri-list` generation and ephemeral FUSE directory entries.
#[must_use]
pub fn normalize_drag_entry_names(entries: &[VirtualDragEntry]) -> Vec<String> {
    let mut used_lower: HashSet<String> = HashSet::with_capacity(entries.len());
    let mut out = Vec::with_capacity(entries.len());

    for (idx, entry) in entries.iter().enumerate() {
        let fallback_inode = if entry.inode < 2 {
            (idx as u64) + 2
        } else {
            entry.inode
        };
        let trimmed = entry.name.trim_end_matches(['/', '\\']);
        let raw_leaf = trimmed.rsplit(['/', '\\']).next().unwrap_or("");
        let clean_leaf = raw_leaf.replace('\0', "");
        let base = if clean_leaf.is_empty() || clean_leaf == "." || clean_leaf == ".." {
            format!("entry_{fallback_inode}")
        } else {
            clean_leaf
        };

        let base_lower = base.to_lowercase();
        let chosen = if used_lower.insert(base_lower) {
            base
        } else {
            let (stem, ext) = match base.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
                _ => (base.as_str(), String::new()),
            };
            let mut n = 2u64;
            loop {
                let candidate = format!("{stem} ({n}){ext}");
                if used_lower.insert(candidate.to_lowercase()) {
                    break candidate;
                }
                n = n.saturating_add(1);
            }
        };
        out.push(chosen);
    }

    out
}

/// Builds an RFC 2483 `\r\n`-terminated `text/uri-list` payload for dragged entries.
pub fn build_uri_list(mount_point: &Path, entries: &[VirtualDragEntry]) -> String {
    let base = mount_point.to_string_lossy();
    let base_trimmed = base.trim_end_matches('/');
    let names = normalize_drag_entry_names(entries);
    let mut out = String::new();
    for safe_name in names {
        let full = format!("{base_trimmed}/{safe_name}");
        out.push_str("file://");
        percent_encode_uri_path(&full, &mut out);
        out.push_str("\r\n");
    }
    out
}

pub(crate) fn percent_encode_uri_path(input: &str, out: &mut String) {
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
}

#[cfg(target_os = "linux")]
pub mod linux_mount {
    use std::collections::HashMap;
    use std::collections::hash_map::RandomState;
    use std::ffi::OsStr;
    use std::fs::{File, OpenOptions};
    use std::hash::BuildHasher;
    use std::io::Write as _;
    use std::os::unix::fs::{FileExt, OpenOptionsExt};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use bytes::Bytes;
    use fuser::{
        BackgroundSession, Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags,
        INodeNo, LockOwner, OpenFlags, ReplyAttr, ReplyData, ReplyDirectory, ReplyEmpty,
        ReplyEntry, ReplyOpen, Request,
    };
    use lru::LruCache;
    use parking_lot::Mutex;
    use rsrar_core::CoreError;

    use super::{FuseGraceTracker, FuseMountConfig, VirtualDragEntry, normalize_drag_entry_names};

    const TTL: Duration = Duration::from_secs(1);
    const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
    static SPILL_SEQ: AtomicU64 = AtomicU64::new(1);

    fn create_unlinked_spill_file(data: &[u8]) -> std::io::Result<File> {
        let tmp_dir = std::env::temp_dir();
        for _ in 0..8 {
            let seq = SPILL_SEQ.fetch_add(1, Ordering::Relaxed);
            let r1 = RandomState::new().hash_one(seq);
            let r2 = RandomState::new().hash_one(std::process::id());
            let path = tmp_dir.join(format!(".rsrar-fuse-spill-{r1:016x}{r2:016x}"));
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(mut file) => {
                    // Unlink immediately so kernel reclaims the backing file on close/crash.
                    let _ = std::fs::remove_file(&path);
                    file.write_all(data)?;
                    return Ok(file);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to create private FUSE spill file",
        ))
    }

    struct ByteBoundedCache {
        lru: LruCache<u64, Bytes>,
        bytes_used: usize,
    }

    impl ByteBoundedCache {
        fn new() -> Self {
            Self {
                lru: LruCache::unbounded(),
                bytes_used: 0,
            }
        }

        fn get(&mut self, key: &u64) -> Option<Bytes> {
            self.lru.get(key).cloned()
        }

        fn put(&mut self, key: u64, val: Bytes) {
            let new_len = val.len();
            if new_len > MAX_CACHE_BYTES {
                return;
            }
            if let Some(prev) = self.lru.put(key, val) {
                self.bytes_used = self.bytes_used.saturating_sub(prev.len());
            }
            self.bytes_used = self.bytes_used.saturating_add(new_len);
            while self.bytes_used > MAX_CACHE_BYTES {
                let Some((_, evicted)) = self.lru.pop_lru() else {
                    break;
                };
                self.bytes_used = self.bytes_used.saturating_sub(evicted.len());
            }
        }
    }

    /// Lazy reader closure decoding an archive entry into memory on first `read()`.
    pub type LazyEntryReader = Arc<dyn Fn(u32) -> Result<Bytes, CoreError> + Send + Sync>;

    /// Ephemeral read-only FUSE filesystem serving dragged archive entries on demand.
    pub struct EphemeralArchiveFuse {
        by_inode: HashMap<u64, VirtualDragEntry>,
        by_name: HashMap<String, u64>,
        ordered: Vec<VirtualDragEntry>,
        reader: LazyEntryReader,
        cache: Mutex<ByteBoundedCache>,
        large_files: Mutex<HashMap<u64, Arc<File>>>,
        tracker: Arc<FuseGraceTracker>,
        uid: u32,
        gid: u32,
    }

    impl std::fmt::Debug for EphemeralArchiveFuse {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("EphemeralArchiveFuse")
                .field("entry_count", &self.ordered.len())
                .finish_non_exhaustive()
        }
    }

    impl EphemeralArchiveFuse {
        fn root_attr(&self) -> FileAttr {
            let now = SystemTime::now();
            FileAttr {
                ino: INodeNo::ROOT,
                size: 0,
                blocks: 0,
                atime: now,
                mtime: now,
                ctime: now,
                crtime: now,
                kind: FileType::Directory,
                perm: 0o555,
                nlink: 2,
                uid: self.uid,
                gid: self.gid,
                rdev: 0,
                blksize: 4096,
                flags: 0,
            }
        }

        fn entry_attr(&self, entry: &VirtualDragEntry) -> FileAttr {
            let mtime = if entry.mtime_unix >= 0 {
                UNIX_EPOCH + Duration::from_secs(entry.mtime_unix.unsigned_abs())
            } else {
                UNIX_EPOCH
            };
            FileAttr {
                ino: INodeNo(entry.inode),
                size: entry.size,
                blocks: entry.size.div_ceil(512),
                atime: mtime,
                mtime,
                ctime: mtime,
                crtime: mtime,
                kind: FileType::RegularFile,
                perm: entry.mode & 0o555,
                nlink: 1,
                uid: self.uid,
                gid: self.gid,
                rdev: 0,
                blksize: 4096,
                flags: 0,
            }
        }
    }

    impl Filesystem for EphemeralArchiveFuse {
        fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
            if parent != INodeNo::ROOT {
                reply.error(Errno::ENOENT);
                return;
            }
            let Some(name_str) = name.to_str() else {
                reply.error(Errno::ENOENT);
                return;
            };
            if let Some(&ino) = self.by_name.get(name_str)
                && let Some(entry) = self.by_inode.get(&ino)
            {
                reply.entry(&TTL, &self.entry_attr(entry), fuser::Generation(0));
                return;
            }
            reply.error(Errno::ENOENT);
        }

        fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
            if ino == INodeNo::ROOT {
                reply.attr(&TTL, &self.root_attr());
                return;
            }
            if let Some(entry) = self.by_inode.get(&u64::from(ino)) {
                reply.attr(&TTL, &self.entry_attr(entry));
                return;
            }
            reply.error(Errno::ENOENT);
        }

        fn readdir(
            &self,
            _req: &Request,
            ino: INodeNo,
            _fh: FileHandle,
            offset: u64,
            mut reply: ReplyDirectory,
        ) {
            if ino != INodeNo::ROOT {
                reply.error(Errno::ENOENT);
                return;
            }
            let mut idx = 0u64;
            let static_items = [
                (INodeNo::ROOT, FileType::Directory, "."),
                (INodeNo::ROOT, FileType::Directory, ".."),
            ];
            for (node_ino, kind, name) in static_items {
                if idx >= offset && reply.add(node_ino, idx + 1, kind, name) {
                    reply.ok();
                    return;
                }
                idx += 1;
            }
            for entry in &self.ordered {
                if idx >= offset
                    && reply.add(
                        INodeNo(entry.inode),
                        idx + 1,
                        FileType::RegularFile,
                        &entry.name,
                    )
                {
                    break;
                }
                idx += 1;
            }
            reply.ok();
        }

        fn open(
            &self,
            _req: &Request,
            ino: INodeNo,
            _flags: OpenFlags,
            _kill_suid_gid: bool,
            reply: ReplyOpen,
        ) {
            if self.by_inode.contains_key(&u64::from(ino)) {
                self.tracker.on_open();
                reply.opened(FileHandle(1), FopenFlags::empty());
            } else {
                reply.error(Errno::ENOENT);
            }
        }

        fn read(
            &self,
            _req: &Request,
            ino: INodeNo,
            _fh: FileHandle,
            offset: u64,
            size: u32,
            _flags: OpenFlags,
            _lock_owner: Option<LockOwner>,
            reply: ReplyData,
        ) {
            let ino_num = u64::from(ino);
            let Some(entry) = self.by_inode.get(&ino_num) else {
                reply.error(Errno::ENOENT);
                return;
            };
            if let Some(file) = self.large_files.lock().get(&ino_num).cloned() {
                let mut buf = vec![0u8; size as usize];
                match file.read_at(&mut buf, offset) {
                    Ok(n) => reply.data(buf.get(..n).unwrap_or(&[])),
                    Err(_) => reply.error(Errno::EIO),
                }
                return;
            }
            let cached = self.cache.lock().get(&ino_num);
            let data = if let Some(hit) = cached {
                hit
            } else if let Ok(bytes) = (self.reader)(entry.entry_index) {
                if bytes.len() > MAX_CACHE_BYTES {
                    if let Ok(spill) = create_unlinked_spill_file(&bytes) {
                        self.large_files.lock().insert(ino_num, Arc::new(spill));
                    }
                } else {
                    self.cache.lock().put(ino_num, bytes.clone());
                }
                bytes
            } else {
                reply.error(Errno::EIO);
                return;
            };
            let Ok(start) = usize::try_from(offset) else {
                reply.data(&[]);
                return;
            };
            if start >= data.len() {
                reply.data(&[]);
                return;
            }
            let end = start.saturating_add(size as usize).min(data.len());
            reply.data(data.get(start..end).unwrap_or(&[]));
        }

        fn release(
            &self,
            _req: &Request,
            _ino: INodeNo,
            _fh: FileHandle,
            _flags: OpenFlags,
            _lock_owner: Option<LockOwner>,
            _flush: bool,
            reply: ReplyEmpty,
        ) {
            self.tracker.on_release();
            reply.ok();
        }
    }

    /// Live handle keeping an ephemeral FUSE drag mount alive until dropped.
    pub struct FuseDragSession {
        pub mount_point: std::path::PathBuf,
        pub tracker: Arc<FuseGraceTracker>,
        _session: BackgroundSession,
    }

    impl std::fmt::Debug for FuseDragSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("FuseDragSession")
                .field("mount_point", &self.mount_point)
                .finish_non_exhaustive()
        }
    }

    /// Mounts an ephemeral read-only FUSE filesystem for lazy Wayland/X11 Drag-Out.
    pub fn mount_ephemeral_drag_fs(
        config: &FuseMountConfig,
        entries: Vec<VirtualDragEntry>,
        reader: LazyEntryReader,
    ) -> Result<FuseDragSession, CoreError> {
        std::fs::create_dir_all(&config.mount_point)?;
        let normalized_names = normalize_drag_entry_names(&entries);
        let mut by_inode = HashMap::with_capacity(entries.len());
        let mut by_name = HashMap::with_capacity(entries.len());
        let mut ordered = Vec::with_capacity(entries.len());
        for ((i, mut e), norm_name) in entries.into_iter().enumerate().zip(normalized_names) {
            if e.inode < 2 {
                e.inode = (i as u64) + 2;
            }
            e.name = norm_name;
            by_name.insert(e.name.clone(), e.inode);
            by_inode.insert(e.inode, e.clone());
            ordered.push(e);
        }
        let tracker = Arc::new(FuseGraceTracker::new(Duration::from_secs(
            config.grace_period_secs,
        )));
        #[allow(unsafe_code)]
        // SAFETY: `getuid` and `getgid` are trivial POSIX getters with no preconditions.
        let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
        let fs = EphemeralArchiveFuse {
            by_inode,
            by_name,
            ordered,
            reader,
            cache: Mutex::new(ByteBoundedCache::new()),
            large_files: Mutex::new(HashMap::new()),
            tracker: Arc::clone(&tracker),
            uid,
            gid,
        };
        let session = fuser::spawn_mount(fs, &config.mount_point, &Config::default())
            .map_err(|e| CoreError::Io(std::io::Error::other(format!("fuser spawn_mount: {e}"))))?;
        Ok(FuseDragSession {
            mount_point: config.mount_point.clone(),
            tracker,
            _session: session,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_percent_encodes_spaces_and_uses_crlf() {
        let entries = vec![
            VirtualDragEntry {
                inode: 2,
                name: "My Report (Final).pdf".to_owned(),
                entry_index: 0,
                size: 123,
                mtime_unix: 0,
                mode: 0o444,
            },
            VirtualDragEntry {
                inode: 3,
                name: "notes.txt".to_owned(),
                entry_index: 1,
                size: 5,
                mtime_unix: 0,
                mode: 0o444,
            },
        ];
        let list = build_uri_list(Path::new("/run/user/1000/rsrar-dnd/abc"), &entries);
        assert_eq!(
            list,
            "file:///run/user/1000/rsrar-dnd/abc/My%20Report%20%28Final%29.pdf\r\n\
             file:///run/user/1000/rsrar-dnd/abc/notes.txt\r\n"
        );
    }

    #[test]
    fn grace_tracker_waits_full_30_seconds_after_last_release() {
        let tracker = FuseGraceTracker::new(Duration::from_secs(30));
        let t0 = Instant::now();
        assert!(!tracker.should_unmount(t0));

        tracker.on_open();
        tracker.on_open();
        assert_eq!(tracker.open_count(), 2);
        tracker.on_release_at(t0);
        assert_eq!(tracker.open_count(), 1);
        assert!(!tracker.should_unmount(t0 + Duration::from_secs(60)));

        tracker.on_release_at(t0 + Duration::from_secs(2));
        assert_eq!(tracker.open_count(), 0);
        assert!(!tracker.should_unmount(t0 + Duration::from_secs(31)));
        assert!(tracker.should_unmount(t0 + Duration::from_secs(32)));
    }

    #[test]
    fn normalize_drag_entry_names_dedups_collisions_and_sanitizes_invalid_names() {
        let entries = vec![
            VirtualDragEntry {
                inode: 2,
                name: "a/index.ts".to_owned(),
                entry_index: 0,
                size: 1,
                mtime_unix: 0,
                mode: 0o444,
            },
            VirtualDragEntry {
                inode: 3,
                name: "b/index.ts".to_owned(),
                entry_index: 1,
                size: 1,
                mtime_unix: 0,
                mode: 0o444,
            },
            VirtualDragEntry {
                inode: 4,
                name: "c/INDEX.TS".to_owned(),
                entry_index: 2,
                size: 1,
                mtime_unix: 0,
                mode: 0o444,
            },
            VirtualDragEntry {
                inode: 5,
                name: "..".to_owned(),
                entry_index: 3,
                size: 1,
                mtime_unix: 0,
                mode: 0o444,
            },
            VirtualDragEntry {
                inode: 0,
                name: "/".to_owned(),
                entry_index: 4,
                size: 1,
                mtime_unix: 0,
                mode: 0o444,
            },
        ];
        let names = normalize_drag_entry_names(&entries);
        assert_eq!(
            names,
            vec![
                "index.ts",
                "index (2).ts",
                "INDEX (3).TS",
                "entry_5",
                "entry_6"
            ]
        );
        let uri_list = build_uri_list(Path::new("/tmp/dnd"), &entries);
        assert!(uri_list.contains("/tmp/dnd/index.ts\r\n"));
        assert!(uri_list.contains("/tmp/dnd/index%20%282%29.ts\r\n"));
        assert!(uri_list.contains("/tmp/dnd/entry_5\r\n"));
    }
}
