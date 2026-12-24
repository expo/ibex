//! Zero-copy immutable `.ibc` module byte backing (`ModuleBytes`).
//!
//! Supports both Rust-owned `Arc<[u8]>` buffers and externally owned read-only
//! buffers (such as `mmap`'d `facebook::jsi::Buffer` slices passed by React Native),
//! with O(1) zero-copy sub-slicing so multi-chunk `IBXB` bundles share a single
//! backing buffer without copying bytecode into dirty anonymous heap pages.

use std::ffi::c_void;
use std::ops::{Deref, Range};
use std::sync::Arc;

struct ExternalModuleBuffer {
    ptr: *const u8,
    len: usize,
    drop_fn: unsafe extern "C" fn(*mut c_void),
    drop_ctx: *mut c_void,
}

// SAFETY: External buffers backing immutable `.ibc` / `IBXB` modules are strictly
// read-only for the lifetime of `ExternalModuleBuffer`, and callers provide a
// thread-safe destructor (`drop_fn(drop_ctx)`).
unsafe impl Send for ExternalModuleBuffer {}
unsafe impl Sync for ExternalModuleBuffer {}

impl Drop for ExternalModuleBuffer {
    fn drop(&mut self) {
        unsafe { (self.drop_fn)(self.drop_ctx) };
    }
}

#[derive(Clone)]
enum ModuleBytesInner {
    Owned {
        buf: Arc<[u8]>,
        offset: usize,
        len: usize,
    },
    External {
        owner: Arc<ExternalModuleBuffer>,
        offset: usize,
        len: usize,
    },
}

/// Immutable byte slice backing a loaded or verified `.ibc` module.
///
/// Cloning and sub-slicing are O(1) reference-count increments with zero copies.
#[derive(Clone)]
pub struct ModuleBytes {
    inner: ModuleBytesInner,
}

impl ModuleBytes {
    /// Wrap an externally owned immutable byte buffer without copying.
    ///
    /// # Safety
    /// - `ptr` must remain valid for immutable reads of `len` bytes until
    ///   `drop_fn(drop_ctx)` is invoked (when the last clone/slice drops).
    /// - `drop_fn(drop_ctx)` must be safe to call from any thread.
    pub unsafe fn from_external(
        ptr: *const u8,
        len: usize,
        drop_fn: unsafe extern "C" fn(*mut c_void),
        drop_ctx: *mut c_void,
    ) -> Self {
        let owner = Arc::new(ExternalModuleBuffer {
            ptr: if len == 0 { std::ptr::NonNull::dangling().as_ptr() } else { ptr },
            len,
            drop_fn,
            drop_ctx,
        });
        Self {
            inner: ModuleBytesInner::External {
                owner,
                offset: 0,
                len,
            },
        }
    }

    /// Return an O(1) zero-copy sub-slice sharing the same backing ownership.
    pub fn slice(&self, range: Range<usize>) -> Option<Self> {
        if range.start > range.end || range.end > self.len() {
            return None;
        }
        let sub_len = range.end - range.start;
        let inner = match &self.inner {
            ModuleBytesInner::Owned { buf, offset, .. } => ModuleBytesInner::Owned {
                buf: Arc::clone(buf),
                offset: *offset + range.start,
                len: sub_len,
            },
            ModuleBytesInner::External { owner, offset, .. } => ModuleBytesInner::External {
                owner: Arc::clone(owner),
                offset: *offset + range.start,
                len: sub_len,
            },
        };
        Some(Self { inner })
    }

    /// True if `self` and `other` point to the exact same backing slice.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        match (&self.inner, &other.inner) {
            (
                ModuleBytesInner::Owned {
                    buf: a,
                    offset: oa,
                    len: la,
                },
                ModuleBytesInner::Owned {
                    buf: b,
                    offset: ob,
                    len: lb,
                },
            ) => Arc::ptr_eq(a, b) && oa == ob && la == lb,
            (
                ModuleBytesInner::External {
                    owner: a,
                    offset: oa,
                    len: la,
                },
                ModuleBytesInner::External {
                    owner: b,
                    offset: ob,
                    len: lb,
                },
            ) => Arc::ptr_eq(a, b) && oa == ob && la == lb,
            _ => false,
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.inner {
            ModuleBytesInner::Owned { buf, offset, len } => &buf[*offset..*offset + *len],
            ModuleBytesInner::External { owner, offset, len } => {
                if *len == 0 {
                    &[]
                } else {
                    debug_assert!(*offset + *len <= owner.len);
                    // SAFETY: `owner` keeps `[owner.ptr .. owner.ptr + owner.len)` alive and immutable.
                    unsafe { std::slice::from_raw_parts(owner.ptr.add(*offset), *len) }
                }
            }
        }
    }
}

impl Deref for ModuleBytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for ModuleBytes {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl From<Vec<u8>> for ModuleBytes {
    fn from(v: Vec<u8>) -> Self {
        let buf: Arc<[u8]> = Arc::from(v.into_boxed_slice());
        let len = buf.len();
        Self {
            inner: ModuleBytesInner::Owned {
                buf,
                offset: 0,
                len,
            },
        }
    }
}

impl From<Arc<[u8]>> for ModuleBytes {
    fn from(buf: Arc<[u8]>) -> Self {
        let len = buf.len();
        Self {
            inner: ModuleBytesInner::Owned {
                buf,
                offset: 0,
                len,
            },
        }
    }
}

impl From<Box<[u8]>> for ModuleBytes {
    fn from(b: Box<[u8]>) -> Self {
        let buf: Arc<[u8]> = Arc::from(b);
        let len = buf.len();
        Self {
            inner: ModuleBytesInner::Owned {
                buf,
                offset: 0,
                len,
            },
        }
    }
}

impl From<&[u8]> for ModuleBytes {
    fn from(s: &[u8]) -> Self {
        let buf: Arc<[u8]> = Arc::from(s);
        let len = buf.len();
        Self {
            inner: ModuleBytesInner::Owned {
                buf,
                offset: 0,
                len,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct DropCtx {
        buf: Box<[u8]>,
        drops: *const AtomicUsize,
    }

    unsafe extern "C" fn drop_ctx(ctx: *mut c_void) {
        let boxed = unsafe { Box::from_raw(ctx.cast::<DropCtx>()) };
        unsafe { (*boxed.drops).fetch_add(1, Ordering::SeqCst) };
    }

    #[test]
    fn external_slice_is_zero_copy_and_drops_once() {
        let drops = AtomicUsize::new(0);
        let ctx = Box::new(DropCtx {
            buf: b"IBX3_PAYLOAD_0123456789".to_vec().into_boxed_slice(),
            drops: &drops as *const AtomicUsize,
        });
        let ptr = ctx.buf.as_ptr();
        let len = ctx.buf.len();
        let raw_ctx = Box::into_raw(ctx).cast::<c_void>();

        let root = unsafe { ModuleBytes::from_external(ptr, len, drop_ctx, raw_ctx) };
        let s1 = root.slice(0..4).expect("header slice");
        let s2 = root.slice(5..12).expect("payload slice");
        let s3 = s2.slice(3..7).expect("nested slice");
        assert!(root.slice(len + 1..len + 1).is_none());

        assert_eq!(&*s1, b"IBX3");
        assert_eq!(&*s2, b"PAYLOAD");
        assert_eq!(&*s3, b"LOAD");
        assert_eq!(s1.as_ptr(), ptr);
        assert_eq!(s2.as_ptr(), unsafe { ptr.add(5) });
        assert_eq!(s3.as_ptr(), unsafe { ptr.add(8) });
        assert!(root.ptr_eq(&root.clone()));
        assert!(!root.ptr_eq(&s1));
        assert!(s2.ptr_eq(&root.slice(5..12).unwrap()));

        drop(root);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(s1);
        drop(s2);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(s3);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
