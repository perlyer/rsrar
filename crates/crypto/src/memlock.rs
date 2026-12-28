//! Best-effort reference-counted memory locking (`mlock` on Unix, `VirtualLock` on Windows)
//! for symmetric keys.

#[cfg(any(unix, windows))]
use std::collections::HashMap;
#[cfg(any(unix, windows))]
use std::sync::{LazyLock, Mutex};

use zeroize::Zeroize;

#[cfg(any(unix, windows))]
static PAGE_LOCKS: LazyLock<Mutex<HashMap<usize, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 32-byte-aligned key buffer guaranteed never to straddle a power-of-two OS page boundary.
#[repr(C, align(32))]
struct AlignedKey([u8; 32]);

impl Zeroize for AlignedKey {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

/// Fixed 32-byte symmetric key with automatic zeroization and best-effort single-page lock.
pub struct LockedKey {
    bytes: Box<AlignedKey>,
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
    /// Stores a 32-byte aligned key on the heap and attempts to pin its page in RAM.
    #[must_use]
    pub fn new(raw: [u8; 32]) -> Self {
        let bytes = Box::new(AlignedKey(raw));
        let locked_page = try_lock(bytes.0.as_ptr(), bytes.0.len());
        Self { bytes, locked_page }
    }

    /// Borrows the key bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes.0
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
    usize::try_from(sz)
        .ok()
        .filter(|&v| v >= 32 && v.is_power_of_two())
        .unwrap_or(4096)
}

#[cfg(windows)]
fn os_page_size() -> usize {
    4096
}

#[cfg(windows)]
#[allow(unsafe_code)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualLock(lp_address: *const core::ffi::c_void, dw_size: usize) -> i32;
    fn VirtualUnlock(lp_address: *const core::ffi::c_void, dw_size: usize) -> i32;
}

#[cfg(any(unix, windows))]
fn try_lock(ptr: *const u8, len: usize) -> Option<usize> {
    let page_size = os_page_size();
    let addr = ptr as usize;
    let page_start = addr & !(page_size - 1);
    let page_end = (addr.saturating_add(len).saturating_add(page_size - 1)) & !(page_size - 1);
    // `AlignedKey` has 32-byte alignment and size, so it always fits inside one OS page.
    let lock_len = page_end.saturating_sub(page_start).max(page_size);
    if lock_len != page_size {
        return None;
    }
    let mut map = PAGE_LOCKS.lock().ok()?;
    if let Some(count) = map.get_mut(&page_start) {
        *count = count.saturating_add(1);
        return Some(page_start);
    }
    #[cfg(unix)]
    let ok = {
        #[allow(unsafe_code)]
        // SAFETY: `page_start` is page-aligned and covers the live single-page `Box<AlignedKey>` allocation.
        unsafe {
            libc::mlock((page_start as *const u8).cast::<libc::c_void>(), page_size) == 0
        }
    };
    #[cfg(windows)]
    let ok = {
        #[allow(unsafe_code)]
        // SAFETY: `page_start` is page-aligned and covers the live single-page `Box<AlignedKey>` allocation.
        unsafe {
            VirtualLock(
                (page_start as *const u8).cast::<core::ffi::c_void>(),
                page_size,
            ) != 0
        }
    };
    if ok {
        map.insert(page_start, 1);
        Some(page_start)
    } else {
        None
    }
}

#[cfg(any(unix, windows))]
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
            #[cfg(unix)]
            #[allow(unsafe_code)]
            // SAFETY: `page_start` matches the exact single page locked by `mlock`.
            unsafe {
                let _ = libc::munlock((page_start as *const u8).cast::<libc::c_void>(), page_size);
            }
            #[cfg(windows)]
            #[allow(unsafe_code)]
            // SAFETY: `page_start` matches the exact single page locked by `VirtualLock`.
            unsafe {
                let _ = VirtualUnlock(
                    (page_start as *const u8).cast::<core::ffi::c_void>(),
                    page_size,
                );
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn try_lock(_ptr: *const u8, _len: usize) -> Option<usize> {
    None
}

#[cfg(not(any(unix, windows)))]
fn try_unlock(_page_start: usize) {}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn locked_key_is_32_byte_aligned_and_single_page() {
        assert_eq!(std::mem::align_of::<AlignedKey>(), 32);
        assert_eq!(std::mem::size_of::<AlignedKey>(), 32);

        let keys: Vec<LockedKey> = (0u8..128).map(|i| LockedKey::new([i; 32])).collect();
        for key in &keys {
            let addr = key.as_bytes().as_ptr() as usize;
            assert_eq!(addr % 32, 0);
            // Must never cross a 4096-byte page boundary.
            assert_eq!(addr / 4096, (addr + 31) / 4096);
        }
        drop(keys);
    }
}
