//! Persistent L2 sparse disk page cache keyed by `BLAKE3(url + etag)`.

use std::collections::hash_map::RandomState;
use std::fs::{File, OpenOptions};
use std::hash::BuildHasher;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use parking_lot::Mutex;

use rsrar_core::CoreError;

/// Maximum remote archive byte size supported by L2 sparse bitmap caching (`1 TiB`, <= 512 KiB bitmap).
pub const MAX_REMOTE_ARCHIVE_BYTES: u64 = 1u64 << 40;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn create_private_dir_all(dir: &Path) -> Result<(), CoreError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

fn random_hex_suffix() -> String {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let r1 = RandomState::new().hash_one(seq);
    let r2 = RandomState::new().hash_one(std::process::id());
    format!("{r1:016x}{r2:016x}")
}

fn write_atomic_private(dest: &Path, data: &[u8]) -> std::io::Result<()> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let base = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("bitmap.bin");

    for _ in 0..8 {
        let tmp_path = parent.join(format!(".{base}.tmp-{}", random_hex_suffix()));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&tmp_path) {
            Ok(mut f) => {
                let res = f.write_all(data).and_then(|()| f.sync_data());
                drop(f);
                if let Err(e) = res {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(e);
                }
                if let Err(e) = std::fs::rename(&tmp_path, dest) {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(e);
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "failed to allocate unique temporary bitmap file",
    ))
}

#[derive(Debug)]
/// Persistent L2 sparse disk page cache keyed by `BLAKE3(url + etag + total_len)`.
pub struct SparseDiskPageCache {
    page_size: u64,
    total_pages: usize,
    inner: Mutex<DiskCacheInner>,
}

#[derive(Debug)]
struct DiskCacheInner {
    pages_file: File,
    bitmap: Vec<u8>,
    bitmap_path: PathBuf,
}

impl SparseDiskPageCache {
    /// Opens or initializes an L2 sparse cache under `base_dir/{blake3(url+etag)}`.
    pub fn open_for_resource(
        base_dir: &Path,
        url: &str,
        etag: Option<&str>,
        total_len: u64,
        page_size: u64,
    ) -> Result<Self, CoreError> {
        if total_len > MAX_REMOTE_ARCHIVE_BYTES {
            return Err(CoreError::Unsupported(format!(
                "remote archive length {total_len} exceeds maximum cacheable size ({MAX_REMOTE_ARCHIVE_BYTES} bytes)"
            )));
        }
        let effective_page_size = page_size.max(1);
        let total_pages =
            usize::try_from(total_len.div_ceil(effective_page_size)).map_err(|_| {
                CoreError::Unsupported(
                    "remote archive page count exceeds addressable memory".to_owned(),
                )
            })?;
        let bitmap_len = total_pages.div_ceil(8).max(1);

        create_private_dir_all(base_dir)?;

        let mut hasher = blake3::Hasher::new();
        hasher.update(url.as_bytes());
        hasher.update(b"\x00");
        if let Some(e) = etag {
            hasher.update(e.as_bytes());
        }
        hasher.update(b"\x00");
        hasher.update(&total_len.to_le_bytes());
        let key_hex = hasher.finalize().to_hex().to_string();
        let dir = base_dir.join(key_hex);
        create_private_dir_all(&dir)?;

        let pages_path = dir.join("pages.bin");
        let bitmap_path = dir.join("bitmap.bin");

        let mut page_opts = OpenOptions::new();
        page_opts
            .read(true)
            .write(true)
            .create(true)
            .truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            page_opts.mode(0o600);
        }
        let pages_file = page_opts.open(&pages_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = pages_file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }

        let bitmap = match std::fs::read(&bitmap_path) {
            Ok(existing) if existing.len() == bitmap_len => existing,
            _ => vec![0u8; bitmap_len],
        };

        Ok(Self {
            page_size: effective_page_size,
            total_pages,
            inner: Mutex::new(DiskCacheInner {
                pages_file,
                bitmap,
                bitmap_path,
            }),
        })
    }

    /// Reads a resident page from L2 disk cache, returning `None` on cache miss.
    pub fn read_page(&self, page_idx: u64, expected_len: usize) -> Option<Bytes> {
        let idx = usize::try_from(page_idx).ok()?;
        if idx >= self.total_pages {
            return None;
        }
        let mut guard = self.inner.lock();
        let bit = guard.bitmap.get(idx / 8).copied()?;
        if (bit & (1u8 << (idx % 8))) == 0 {
            return None;
        }
        let off = page_idx.checked_mul(self.page_size)?;
        guard.pages_file.seek(SeekFrom::Start(off)).ok()?;
        let mut buf = vec![0u8; expected_len];
        guard.pages_file.read_exact(&mut buf).ok()?;
        Some(Bytes::from(buf))
    }

    /// Persists a fetched page into the L2 sparse cache file and atomically updates `bitmap.bin`.
    pub fn write_page(&self, page_idx: u64, expected_len: usize, data: &[u8]) {
        if data.len() != expected_len {
            return;
        }
        let Ok(idx) = usize::try_from(page_idx) else {
            return;
        };
        if idx >= self.total_pages {
            return;
        }
        let mut guard = self.inner.lock();
        let Some(off) = page_idx.checked_mul(self.page_size) else {
            return;
        };
        if guard.pages_file.seek(SeekFrom::Start(off)).is_err() {
            return;
        }
        if guard.pages_file.write_all(data).is_err() {
            return;
        }
        if guard.pages_file.sync_data().is_err() {
            return;
        }
        if let Some(byte) = guard.bitmap.get_mut(idx / 8) {
            *byte |= 1u8 << (idx % 8);
        }
        let _ = write_atomic_private(&guard.bitmap_path, &guard.bitmap);
    }
}
