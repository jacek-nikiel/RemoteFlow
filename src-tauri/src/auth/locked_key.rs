//! The unlocked master key in a memory page of its own that the operating system is asked to
//! keep in RAM (issue #15): `mlock` on Linux, `VirtualLock` on Windows. Without it the page could
//! be written to swap / the page file while the vault is unlocked, and wiping the key later would
//! not remove that copy from the disk. On Linux the page is also left out of core dumps.
//!
//! When the system refuses the lock (e.g. a low `RLIMIT_MEMLOCK`) the key still works, only
//! without that protection – as before. The page is wiped before it is unlocked and freed.
//! Not covered: hibernation (the whole RAM goes to disk) and short-lived copies of the key made
//! while data is encrypted or decrypted.

use crate::vault::cipher::SecretKey;
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::ptr::NonNull;

pub struct LockedKey {
    ptr: NonNull<SecretKey>,
    layout: Layout,
    locked: bool,
}

// SAFETY: the page is owned exclusively by this value (like a Box<SecretKey>) and only read
// through `&self`.
unsafe impl Send for LockedKey {}
unsafe impl Sync for LockedKey {}

impl LockedKey {
    pub fn new(key: SecretKey) -> Self {
        let page = page_size();
        let layout = Layout::from_size_align(page, page).expect("page layout");
        // SAFETY: the layout has a non-zero size.
        let raw = unsafe { alloc_zeroed(layout) };
        let Some(page_ptr) = NonNull::new(raw) else { handle_alloc_error(layout) };
        // Locked before the key is written into the page, so it never sits there unlocked
        let locked = lock_page(raw, page);
        let ptr = page_ptr.cast::<SecretKey>();
        // SAFETY: the page is large enough and suitably aligned for a SecretKey ([u8; 32]);
        // `key` is moved in, so it is not dropped (wiped) twice.
        unsafe { ptr.as_ptr().write(key) };
        Self { ptr, layout, locked }
    }

    /// Whether the system agreed to keep the page out of swap.
    pub fn is_locked(&self) -> bool {
        self.locked
    }
}

impl std::ops::Deref for LockedKey {
    type Target = SecretKey;
    fn deref(&self) -> &SecretKey {
        // SAFETY: written in `new`, valid until `drop`.
        unsafe { self.ptr.as_ref() }
    }
}

impl Drop for LockedKey {
    fn drop(&mut self) {
        let raw = self.ptr.as_ptr().cast::<u8>();
        // SAFETY: the SecretKey written in `new` is dropped exactly once (Zeroizing wipes it);
        // the whole page is then wiped as well, unlocked and freed with the layout it came from.
        unsafe {
            std::ptr::drop_in_place(self.ptr.as_ptr());
            zeroize::Zeroize::zeroize(std::slice::from_raw_parts_mut(raw, self.layout.size()));
            if self.locked {
                unlock_page(raw, self.layout.size());
            }
            dealloc(raw, self.layout);
        }
    }
}

#[cfg(target_os = "linux")]
fn page_size() -> usize {
    // SAFETY: sysconf has no preconditions.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if size > 0 { size as usize } else { 4096 }
}

#[cfg(not(target_os = "linux"))]
fn page_size() -> usize {
    // Windows (x86, x64, ARM64) and macOS on Intel use 4 KiB pages; Apple Silicon uses 16 KiB
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) { 16384 } else { 4096 }
}

#[cfg(target_os = "linux")]
fn lock_page(ptr: *mut u8, len: usize) -> bool {
    // SAFETY: `ptr..ptr+len` is one page owned by the caller.
    unsafe {
        // Also keep the key out of core dumps (best effort)
        let _ = libc::madvise(ptr.cast(), len, libc::MADV_DONTDUMP);
        libc::mlock(ptr.cast(), len) == 0
    }
}

#[cfg(target_os = "linux")]
fn unlock_page(ptr: *mut u8, len: usize) {
    // SAFETY: the same page that was locked.
    unsafe {
        libc::munlock(ptr.cast(), len);
        let _ = libc::madvise(ptr.cast(), len, libc::MADV_DODUMP);
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualLock(address: *mut core::ffi::c_void, size: usize) -> i32;
    fn VirtualUnlock(address: *mut core::ffi::c_void, size: usize) -> i32;
}

#[cfg(windows)]
fn lock_page(ptr: *mut u8, len: usize) -> bool {
    // SAFETY: `ptr..ptr+len` is one committed page owned by the caller.
    unsafe { VirtualLock(ptr.cast(), len) != 0 }
}

#[cfg(windows)]
fn unlock_page(ptr: *mut u8, len: usize) {
    // SAFETY: the same page that was locked.
    unsafe {
        VirtualUnlock(ptr.cast(), len);
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn lock_page(_ptr: *mut u8, _len: usize) -> bool {
    false
}

#[cfg(not(any(target_os = "linux", windows)))]
fn unlock_page(_ptr: *mut u8, _len: usize) {}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroizing;

    #[test]
    fn key_is_kept_and_page_is_page_aligned() {
        let key = LockedKey::new(Zeroizing::new([7u8; 32]));
        assert_eq!(**key, [7u8; 32]);
        assert_eq!(key.ptr.as_ptr() as usize % page_size(), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn page_is_locked_in_ram_while_the_key_lives() {
        // Containers may have RLIMIT_MEMLOCK = 0; then the key still works unlocked
        let key = LockedKey::new(Zeroizing::new([1u8; 32]));
        if !key.is_locked() {
            eprintln!("mlock refused here (RLIMIT_MEMLOCK) – skipped");
            return;
        }
        let addr = key.ptr.as_ptr() as usize;
        let mut vec = [0u8; 1];
        // SAFETY: mincore on our own, mapped page
        let rc = unsafe { libc::mincore(addr as *mut _, page_size(), vec.as_mut_ptr()) };
        assert_eq!(rc, 0);
        assert_eq!(vec[0] & 1, 1, "page resident");
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let locked_kb: u64 = status
            .lines()
            .find(|l| l.starts_with("VmLck:"))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap();
        assert!(locked_kb >= (page_size() / 1024) as u64, "VmLck {locked_kb} kB");
    }
}
