//! Persistent L2 sparse disk page cache keyed by `BLAKE3(url + etag)`.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use bytes::Bytes;
use parking_lot::Mutex;

use rsrar_core::CoreError;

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
        std::fs::create_dir_all(&dir)?;

        let total_pages = usize::try_from(total_len.div_ceil(page_size.max(1))).unwrap_or(0);
        let bitmap_len = total_pages.div_ceil(8).max(1);
        let pages_path = dir.join("pages.bin");
        let bitmap_path = dir.join("bitmap.bin");

        let pages_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&pages_path)?;
        let mut bitmap = std::fs::read(&bitmap_path).unwrap_or_default();
        if bitmap.len() < bitmap_len {
            bitmap.resize(bitmap_len, 0);
        }

        Ok(Self {
            page_size,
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
        let tmp_path = guard.bitmap_path.with_extension("bin.tmp");
        if std::fs::write(&tmp_path, &guard.bitmap).is_ok() {
            let _ = std::fs::rename(&tmp_path, &guard.bitmap_path);
        }
    }
}
