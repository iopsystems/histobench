//! Safe ownership wrapper around the unchanged canonical OpenHistogram C
//! implementation (libcircllhist). Integer observations use
//! `hist_insert_intscale(value, 0, count)`; every call crosses Rust to C.
use std::ffi::c_void;
use std::ptr::NonNull;

unsafe extern "C" {
    #[cfg(not(feature = "memory"))]
    fn hist_alloc() -> *mut c_void;
    #[cfg(not(feature = "memory"))]
    fn hist_fast_alloc() -> *mut c_void;
    fn hist_free(h: *mut c_void);
    fn hist_clear(h: *mut c_void);
    fn hist_insert_intscale(h: *mut c_void, v: i64, scale: i32, count: u64) -> u64;
    fn hist_sample_count(h: *const c_void) -> u64;
    fn hist_bucket_count(h: *const c_void) -> i32;
    fn hist_approx_mean(h: *const c_void) -> f64;
    fn hist_approx_quantile(h: *const c_void, q: *const f64, n: i32, out: *mut f64) -> i32;
    fn hist_accumulate(h: *mut c_void, src: *const *const c_void, n: i32) -> i32;
}

/// `fast` selects `hist_fast_alloc`, which adds a lookup index for faster
/// bucket location at extra memory cost. Geometry is fixed (90 bins per
/// decade), so no precision parameter exists.
pub struct OpenHistogram {
    ptr: NonNull<c_void>,
    pub fast: bool,
}
// The C object is only touched through `&mut self` for mutation and `&self`
// for reads, and libcircllhist keeps no thread-local or global state for a
// histogram, so moving it between threads and sharing it read-only is sound.
unsafe impl Send for OpenHistogram {}
unsafe impl Sync for OpenHistogram {}

impl OpenHistogram {
    pub fn new(fast: bool) -> Self {
        #[cfg(not(feature = "memory"))]
        let p = unsafe {
            if fast {
                hist_fast_alloc()
            } else {
                hist_alloc()
            }
        };
        #[cfg(feature = "memory")]
        let p = unsafe { metered::new(fast) };
        Self {
            ptr: NonNull::new(p).expect("OpenHistogram allocation failed"),
            fast,
        }
    }
    #[inline]
    pub fn add(&mut self, v: u64, count: u64) {
        debug_assert!(v <= i64::MAX as u64);
        let inserted = unsafe { hist_insert_intscale(self.ptr.as_ptr(), v as i64, 0, count) };
        debug_assert_eq!(inserted, count);
    }
    pub fn total(&self) -> u64 {
        unsafe { hist_sample_count(self.ptr.as_ptr()) }
    }
    pub fn buckets(&self) -> usize {
        unsafe { hist_bucket_count(self.ptr.as_ptr()) }.max(0) as usize
    }
    pub fn mean(&self) -> f64 {
        unsafe { hist_approx_mean(self.ptr.as_ptr()) }
    }
    pub fn quantiles(&self, qs: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; qs.len()];
        self.query_into(qs, &mut out);
        out
    }
    /// Batch Type-1 quantile estimates into a caller-owned buffer; `qs` must be
    /// sorted ascending within 0..=1 as the C API requires.
    pub fn query_into(&self, qs: &[f64], out: &mut [f64]) {
        assert_eq!(qs.len(), out.len());
        debug_assert!(qs.windows(2).all(|w| w[0] <= w[1]));
        debug_assert!(qs.iter().all(|q| (0.0..=1.0).contains(q)));
        let status = unsafe {
            hist_approx_quantile(
                self.ptr.as_ptr(),
                qs.as_ptr(),
                qs.len() as i32,
                out.as_mut_ptr(),
            )
        };
        assert_eq!(status, 0, "hist_approx_quantile failed");
    }
    pub fn merge(&mut self, src: &Self) {
        let ptr = src.ptr.as_ptr().cast_const();
        assert!(unsafe { hist_accumulate(self.ptr.as_ptr(), &ptr, 1) } >= 0);
    }
    pub fn clear(&mut self) {
        unsafe { hist_clear(self.ptr.as_ptr()) }
    }
}
impl Drop for OpenHistogram {
    fn drop(&mut self) {
        unsafe { hist_free(self.ptr.as_ptr()) }
    }
}
impl Clone for OpenHistogram {
    fn clone(&self) -> Self {
        let mut h = Self::new(self.fast);
        h.merge(self);
        h
    }
}

// Census-only allocator for the memory binary: libcircllhist allocates with
// its own malloc/calloc/free, which the Rust global-allocator hook never sees.
// A 16-byte header recovers the request size on free; it is excluded from the
// counted bytes. The timing binary uses C's default allocator with no header.
#[cfg(feature = "memory")]
mod metered {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    #[repr(C)]
    struct Allocator {
        malloc: unsafe extern "C" fn(usize) -> *mut c_void,
        calloc: unsafe extern "C" fn(usize, usize) -> *mut c_void,
        free: unsafe extern "C" fn(*mut c_void),
    }
    unsafe extern "C" {
        fn hist_alloc_with_allocator(a: *const Allocator) -> *mut c_void;
        fn hist_fast_alloc_with_allocator(a: *const Allocator) -> *mut c_void;
    }
    unsafe extern "C" fn malloc(n: usize) -> *mut c_void {
        let Some(size) = n.checked_add(16) else {
            return std::ptr::null_mut();
        };
        let Ok(layout) = Layout::from_size_align(size, 16) else {
            return std::ptr::null_mut();
        };
        let p = unsafe { System.alloc(layout) };
        if p.is_null() {
            return p.cast();
        }
        unsafe { p.cast::<usize>().write(n) };
        crate::census::grow(n);
        unsafe { p.add(16).cast() }
    }
    unsafe extern "C" fn calloc(n: usize, size: usize) -> *mut c_void {
        let Some(bytes) = n.checked_mul(size) else {
            return std::ptr::null_mut();
        };
        let p = unsafe { malloc(bytes) };
        if !p.is_null() {
            unsafe { p.cast::<u8>().write_bytes(0, bytes) };
        }
        p
    }
    unsafe extern "C" fn free(p: *mut c_void) {
        if p.is_null() {
            return;
        }
        let base = unsafe { p.cast::<u8>().sub(16) };
        let n = unsafe { base.cast::<usize>().read() };
        crate::census::shrink(n);
        unsafe { System.dealloc(base, Layout::from_size_align(n + 16, 16).unwrap()) };
    }
    static ALLOCATOR: Allocator = Allocator {
        malloc,
        calloc,
        free,
    };
    pub unsafe fn new(fast: bool) -> *mut c_void {
        unsafe {
            if fast {
                hist_fast_alloc_with_allocator(&ALLOCATOR)
            } else {
                hist_alloc_with_allocator(&ALLOCATOR)
            }
        }
    }
}
