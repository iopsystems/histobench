//! Requested-byte allocation census shared by the Rust global allocator hook
//! (`memory.rs` in the binary) and OpenHistogram's C allocator hook (`oh.rs`).
//! Counts requested bytes, including spare capacity; not RSS or malloc metadata.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub static ENABLED: AtomicBool = AtomicBool::new(false);
pub static CURRENT: AtomicUsize = AtomicUsize::new(0);
pub static PEAK: AtomicUsize = AtomicUsize::new(0);
pub static CALLS: AtomicUsize = AtomicUsize::new(0);
pub static REQUESTED: AtomicUsize = AtomicUsize::new(0);

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Relaxed)
}
#[inline]
pub fn grow(bytes: usize) {
    if ENABLED.load(Relaxed) {
        let current = CURRENT.fetch_add(bytes, Relaxed) + bytes;
        PEAK.fetch_max(current, Relaxed);
        CALLS.fetch_add(1, Relaxed);
        REQUESTED.fetch_add(bytes, Relaxed);
    }
}
#[inline]
pub fn shrink(bytes: usize) {
    if ENABLED.load(Relaxed) {
        CURRENT.fetch_sub(bytes, Relaxed);
    }
}
pub fn reset() {
    CURRENT.store(0, Relaxed);
    PEAK.store(0, Relaxed);
    CALLS.store(0, Relaxed);
    REQUESTED.store(0, Relaxed);
}
