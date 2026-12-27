//! Best-effort reference-counted memory locking (`mlock` on Unix) for symmetric keys.

#[cfg(unix)]
use std::collections::HashMap;
#[cfg(unix)]
use std::sync::{LazyLock, Mutex};

use zeroize::Zeroize;

#[cfg(unix)]
static PAGE_LOCKS: LazyLock<Mutex<HashMap<usize, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Fixed 32-byte symmetric key with automatic zeroization and best-effort page lock.
pub struct LockedKey {
    bytes: Box<[u8; 32]>,
    locked_page: Option<usize>,
}

impl std::fmt::Debug for LockedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LockedKey")
            .field("locked", &self.locked_page.is_some())
            .finish_non_exhaustive()
    }
}

impl LockedKey {
    /// Stores a 32-byte key on the heap and attempts to pin its page in RAM.
    #[must_use]
    pub fn new(raw: [u8; 32]) -> Self {
        let bytes = Box::new(raw);
        let locked_page = try_lock(bytes.as_ptr(), bytes.len());
        Self { bytes, locked_page }
    }

    /// Borrows the key bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

impl Drop for LockedKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
        if let Some(page) = self.locked_page.take() {
            try_unlock(page);
        }
    }
}

#[cfg(unix)]
fn os_page_size() -> usize {
    #[allow(unsafe_code)]
    // SAFETY: `sysconf(_SC_PAGESIZE)` takes no pointers and returns page size or -1.
    let sz = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(sz).ok().filter(|&v| v > 0).unwrap_or(4096)
}

#[cfg(unix)]
fn try_lock(ptr: *const u8, len: usize) -> Option<usize> {
    let page_size = os_page_size();
    let addr = ptr as usize;
    let page_start = addr & !(page_size - 1);
    let page_end = (addr.saturating_add(len).saturating_add(page_size - 1)) & !(page_size - 1);
    // Single 32-byte key could span two pages only if unaligned across boundary; lock start page cleanly.
    let lock_len = page_end.saturating_sub(page_start).max(page_size);
    let mut map = PAGE_LOCKS.lock().ok()?;
    if let Some(count) = map.get_mut(&page_start) {
        *count = count.saturating_add(1);
        return Some(page_start);
    }
    #[allow(unsafe_code)]
    // SAFETY: `page_start` is page-aligned and covers the live `Box<[u8; 32]>` allocation.
    let rc = unsafe { libc::mlock((page_start as *const u8).cast::<libc::c_void>(), lock_len) };
    if rc == 0 {
        map.insert(page_start, 1);
        Some(page_start)
    } else {
        None
    }
}

#[cfg(unix)]
fn try_unlock(page_start: usize) {
    let page_size = os_page_size();
    if let Ok(mut map) = PAGE_LOCKS.lock() {
        let should_unlock = match map.get_mut(&page_start) {
            Some(count) if *count > 1 => {
                *count -= 1;
                false
            }
            Some(_) => {
                map.remove(&page_start);
                true
            }
            None => false,
        };
        if should_unlock {
            #[allow(unsafe_code)]
            // SAFETY: `page_start` matches the exact page-aligned address locked by `mlock`.
            unsafe {
                let _ = libc::munlock((page_start as *const u8).cast::<libc::c_void>(), page_size);
            }
        }
    }
}

#[cfg(not(unix))]
fn try_lock(_ptr: *const u8, _len: usize) -> Option<usize> {
    None
}

#[cfg(not(unix))]
fn try_unlock(_page_start: usize) {}
