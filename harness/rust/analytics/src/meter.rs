use std::{
    alloc::{GlobalAlloc, Layout, System},
    ffi::c_void,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
compile_error!("usable allocation census requires Linux/glibc");
unsafe extern "C" {
    fn malloc_usable_size(ptr: *mut c_void) -> usize;
}
pub struct Meter;
static ENABLED: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static USABLE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static USABLE_PEAK: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
fn add(requested: usize, usable: usize) {
    PEAK.fetch_max(LIVE.fetch_add(requested, Relaxed) + requested, Relaxed);
    USABLE_PEAK.fetch_max(USABLE.fetch_add(usable, Relaxed) + usable, Relaxed);
    CALLS.fetch_add(1, Relaxed);
}
fn remove(requested: usize, usable: usize) {
    LIVE.fetch_sub(requested, Relaxed);
    USABLE.fetch_sub(usable, Relaxed);
}
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() && ENABLED.load(Relaxed) {
            add(layout.size(), unsafe { malloc_usable_size(ptr.cast()) });
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() && ENABLED.load(Relaxed) {
            add(layout.size(), unsafe { malloc_usable_size(ptr.cast()) });
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ENABLED.load(Relaxed) {
            remove(layout.size(), unsafe { malloc_usable_size(ptr.cast()) });
        }
        unsafe { System.dealloc(ptr, layout) };
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let enabled = ENABLED.load(Relaxed);
        let old_usable = if enabled {
            unsafe { malloc_usable_size(ptr.cast()) }
        } else {
            0
        };
        let new = unsafe { System.realloc(ptr, layout, size) };
        if enabled && !new.is_null() {
            // Allocator-internal old/new overlap is not observable here.
            remove(layout.size(), old_usable);
            add(size, unsafe { malloc_usable_size(new.cast()) });
        }
        new
    }
}
#[global_allocator]
static ALLOCATOR: Meter = Meter;
pub fn begin() {
    assert!(!ENABLED.load(Relaxed));
    LIVE.store(0, Relaxed);
    USABLE.store(0, Relaxed);
    checkpoint();
    ENABLED.store(true, Relaxed);
}
pub fn checkpoint() {
    PEAK.store(LIVE.load(Relaxed), Relaxed);
    USABLE_PEAK.store(USABLE.load(Relaxed), Relaxed);
    CALLS.store(0, Relaxed);
}
pub fn stats() -> [usize; 5] {
    [
        LIVE.load(Relaxed),
        USABLE.load(Relaxed),
        PEAK.load(Relaxed),
        USABLE_PEAK.load(Relaxed),
        CALLS.load(Relaxed),
    ]
}
pub fn end() {
    ENABLED.store(false, Relaxed);
    assert_eq!((LIVE.load(Relaxed), USABLE.load(Relaxed)), (0, 0));
}
