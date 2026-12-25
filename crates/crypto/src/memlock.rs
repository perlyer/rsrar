//! Best-effort memory locking (`mlock` on Unix) for symmetric keys.

use zeroize::Zeroize;

/// Fixed 32-byte symmetric key with automatic zeroization and best-effort page lock.
pub struct LockedKey {
    bytes: Box<[u8; 32]>,
    locked: bool,
}

impl std::fmt::Debug for LockedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LockedKey")
            .field("locked", &self.locked)
            .finish_non_exhaustive()
    }
}

impl LockedKey {
    /// Stores a 32-byte key on the heap and attempts to pin its page in RAM.
    #[must_use]
    pub fn new(raw: [u8; 32]) -> Self {
        let bytes = Box::new(raw);
        let locked = try_lock(bytes.as_ptr(), bytes.len());
        Self { bytes, locked }
    }

    /// Borrows the key bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }

    /// Returns whether OS page locking succeeded.
    #[must_use]
    pub const fn is_locked(&self) -> bool {
        self.locked
    }
}

impl Drop for LockedKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
        if self.locked {
            try_unlock(self.bytes.as_ptr(), self.bytes.len());
        }
    }
}

#[cfg(unix)]
fn try_lock(ptr: *const u8, len: usize) -> bool {
    #[allow(unsafe_code)]
    // SAFETY: `ptr` points to a valid heap allocation of `len` bytes for the lifetime of `LockedKey`.
    unsafe {
        libc::mlock(ptr.cast::<libc::c_void>(), len) == 0
    }
}

#[cfg(unix)]
fn try_unlock(ptr: *const u8, len: usize) {
    #[allow(unsafe_code)]
    // SAFETY: `ptr` matches the exact allocation passed to `mlock`.
    unsafe {
        let _ = libc::munlock(ptr.cast::<libc::c_void>(), len);
    }
}

#[cfg(not(unix))]
fn try_lock(_ptr: *const u8, _len: usize) -> bool {
    false
}

#[cfg(not(unix))]
fn try_unlock(_ptr: *const u8, _len: usize) {}
