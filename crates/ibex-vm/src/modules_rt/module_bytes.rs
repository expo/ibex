//! Zero-copy immutable `.ibc` module byte backing (`ModuleBytes`, `WeakModuleBytes`).
//!
//! Supports both Rust-owned `Arc<[u8]>` buffers and externally owned read-only
//! buffers (such as `mmap`'d `facebook::jsi::Buffer` slices passed by React Native),
//! with O(1) zero-copy sub-slicing so multi-chunk `IBXB` bundles share a single
//! backing buffer without copying bytecode into dirty anonymous heap pages.
//!
//! @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch -- zero-copy ModuleBytes immutability contract

use ibex_bc::{IbcHeader, ModuleView, VerifyError, verify_module_header};
use std::ffi::c_void;
use std::fmt;
use std::ops::{Deref, Range};
use std::sync::{Arc, Weak};

struct ExternalModuleBuffer {
    ptr: *const u8,
    len: usize,
    drop_fn: unsafe extern "C" fn(*mut c_void),
    drop_ctx: *mut c_void,
}

// SAFETY: External buffers backing immutable `.ibc` / `IBXB` modules are strictly
// read-only for the lifetime of `ExternalModuleBuffer`, and callers provide a
// thread-safe, non-unwinding destructor (`drop_fn(drop_ctx)`).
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

#[derive(Clone)]
enum WeakModuleBytesInner {
    Owned {
        buf: Weak<[u8]>,
        offset: usize,
        len: usize,
    },
    External {
        owner: Weak<ExternalModuleBuffer>,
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

/// Non-owning weak reference to a [`ModuleBytes`] backing slice.
///
/// Used by runtime JIT caches to validate module identity without extending the lifetime
/// of unloaded or replaced bytecode buffers.
#[derive(Clone)]
pub struct WeakModuleBytes {
    inner: WeakModuleBytesInner,
}

impl fmt::Debug for ModuleBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.inner {
            ModuleBytesInner::Owned { offset, len, .. } => f
                .debug_struct("ModuleBytes::Owned")
                .field("offset", offset)
                .field("len", len)
                .finish(),
            ModuleBytesInner::External { offset, len, .. } => f
                .debug_struct("ModuleBytes::External")
                .field("offset", offset)
                .field("len", len)
                .finish(),
        }
    }
}

impl fmt::Debug for WeakModuleBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.inner {
            WeakModuleBytesInner::Owned { buf, offset, len } => f
                .debug_struct("WeakModuleBytes::Owned")
                .field("strong_count", &buf.strong_count())
                .field("offset", offset)
                .field("len", len)
                .finish(),
            WeakModuleBytesInner::External { owner, offset, len } => f
                .debug_struct("WeakModuleBytes::External")
                .field("strong_count", &owner.strong_count())
                .field("offset", offset)
                .field("len", len)
                .finish(),
        }
    }
}

impl WeakModuleBytes {
    /// Attempt to upgrade this weak handle back to a live [`ModuleBytes`] slice.
    #[inline]
    pub fn upgrade(&self) -> Option<ModuleBytes> {
        let inner = match &self.inner {
            WeakModuleBytesInner::Owned { buf, offset, len } => ModuleBytesInner::Owned {
                buf: buf.upgrade()?,
                offset: *offset,
                len: *len,
            },
            WeakModuleBytesInner::External { owner, offset, len } => ModuleBytesInner::External {
                owner: owner.upgrade()?,
                offset: *offset,
                len: *len,
            },
        };
        Some(ModuleBytes { inner })
    }

    /// Number of live strong [`ModuleBytes`] owners sharing the underlying allocation.
    #[inline]
    pub fn strong_count(&self) -> usize {
        match &self.inner {
            WeakModuleBytesInner::Owned { buf, .. } => buf.strong_count(),
            WeakModuleBytesInner::External { owner, .. } => owner.strong_count(),
        }
    }
}

impl ModuleBytes {
    /// Wrap an externally owned immutable byte buffer without copying.
    ///
    /// # Safety
    /// - When `len > 0`, `ptr` must be non-null and valid for immutable reads across
    ///   `[ptr, ptr + len)` until `drop_fn(drop_ctx)` runs.
    /// - `len` must not exceed `isize::MAX as usize`.
    /// - The backing bytes (for example an `mmap`'d file) must never be mutated, truncated,
    ///   or unmapped while any clone or slice is alive, because Ibex verifies bytecode lazily
    ///   and executes directly out of this memory.
    /// - `drop_fn(drop_ctx)` must be safe to invoke from any thread and must not unwind.
    ///
    /// # Panics
    /// Panics (after invoking `drop_fn(drop_ctx)` so `drop_ctx` is never leaked) if
    /// `len > 0 && ptr.is_null()` or `len > isize::MAX as usize`.
    pub unsafe fn from_external(
        ptr: *const u8,
        len: usize,
        drop_fn: unsafe extern "C" fn(*mut c_void),
        drop_ctx: *mut c_void,
    ) -> Self {
        // Construct `owner` before validating so any panic cleanly invokes `drop_fn(drop_ctx)`.
        let owner = Arc::new(ExternalModuleBuffer {
            ptr: if len == 0 {
                std::ptr::NonNull::dangling().as_ptr()
            } else {
                ptr
            },
            len,
            drop_fn,
            drop_ctx,
        });
        assert!(
            len == 0 || !ptr.is_null(),
            "ModuleBytes::from_external received null pointer with non-zero length {len}"
        );
        assert!(
            len <= isize::MAX as usize,
            "ModuleBytes::from_external length {len} exceeds isize::MAX"
        );
        Self {
            inner: ModuleBytesInner::External {
                owner,
                offset: 0,
                len,
            },
        }
    }

    /// Create a non-owning [`WeakModuleBytes`] handle for this exact slice.
    #[inline]
    pub fn downgrade(&self) -> WeakModuleBytes {
        let inner = match &self.inner {
            ModuleBytesInner::Owned { buf, offset, len } => WeakModuleBytesInner::Owned {
                buf: Arc::downgrade(buf),
                offset: *offset,
                len: *len,
            },
            ModuleBytesInner::External { owner, offset, len } => WeakModuleBytesInner::External {
                owner: Arc::downgrade(owner),
                offset: *offset,
                len: *len,
            },
        };
        WeakModuleBytes { inner }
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
                    // SAFETY: `owner` keeps `[owner.ptr .. owner.ptr + owner.len)` alive, non-null,
                    // <= `isize::MAX`, and immutable.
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

/// Immutable `.ibc` bytes whose Stage-1 header and section tables have already passed
/// [`ibex_bc::verify_module_header`].
///
/// Carrying this token from upfront validation (such as `IBXB` chunk validation in `ibex-jsi`
/// or `Vm::run_bundle`) into module loading avoids running Stage-1 verification twice on the
/// same immutable buffer without weakening admission checks.
///
/// @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch -- single-pass Stage-1 header verification
#[derive(Clone, Debug)]
pub struct HeaderVerifiedModule {
    bytes: ModuleBytes,
    header: IbcHeader,
}

impl HeaderVerifiedModule {
    /// Run Stage-1 header and section-table verification once on `bytes`.
    pub fn verify(bytes: ModuleBytes) -> Result<Self, VerifyError> {
        let header = verify_module_header(&bytes)?.header;
        Ok(Self { bytes, header })
    }

    /// Borrow an O(1) [`ModuleView`] over the already header-verified module bytes.
    #[inline]
    pub fn view(&self) -> ModuleView<'_> {
        ModuleView {
            bytes: &self.bytes,
            header: self.header,
        }
    }

    /// Borrow the underlying immutable [`ModuleBytes`].
    #[inline]
    pub fn bytes(&self) -> &ModuleBytes {
        &self.bytes
    }

    #[inline]
    pub(crate) fn into_parts(self) -> (ModuleBytes, IbcHeader) {
        (self.bytes, self.header)
    }
}

/// A Stage-1 [`HeaderVerifiedModule`] paired with a private whole-module Stage-2 completion
/// flag. Calling [`Self::verify`] eagerly Stage-2 verifies the exact same immutable module bytes
/// and publishes completion so any `LoadedModule` running lazily from a clone can upgrade to
/// `preverified = true` without blocking or `unsafe`.
///
/// @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch -- safe async Stage-2 verification handoff
#[derive(Clone, Debug)]
pub struct BgVerifiedModule {
    hv: HeaderVerifiedModule,
    verified: Arc<std::sync::atomic::AtomicBool>,
}

impl BgVerifiedModule {
    pub fn new(hv: HeaderVerifiedModule) -> Self {
        Self {
            hv,
            verified: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    #[inline]
    pub fn header_verified(&self) -> &HeaderVerifiedModule {
        &self.hv
    }

    #[inline]
    pub fn is_verified(&self) -> bool {
        self.verified.load(std::sync::atomic::Ordering::Acquire)
    }

    #[cfg(feature = "host-source-text")]
    #[inline]
    pub(crate) fn into_parts(
        self,
    ) -> (HeaderVerifiedModule, Arc<std::sync::atomic::AtomicBool>) {
        (self.hv, self.verified)
    }

    /// Eagerly Stage-2 verify every function in this module and publish completion to any
    /// `LoadedModule` holding a clone of this handle.
    pub fn verify(&self) -> Result<crate::VerifiedModule, crate::vm::VmError> {
        let vm_mod = crate::VerifiedModule::from_header_verified(self.hv.clone())?;
        self.verified
            .store(true, std::sync::atomic::Ordering::Release);
        Ok(vm_mod)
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
    use crate::{VerifiedModule, Vm, VmConfig};
    use ibex_bc::{Emitter, FuncBuild, ModuleBuilder, Opcode};

    struct DropCtx {
        buf: Box<[u8]>,
        drops: *const AtomicUsize,
    }

    unsafe extern "C" fn drop_ctx(ctx: *mut c_void) {
        let boxed = unsafe { Box::from_raw(ctx.cast::<DropCtx>()) };
        unsafe { (*boxed.drops).fetch_add(1, Ordering::SeqCst) };
    }

    fn build_return_42_module() -> Vec<u8> {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("main");
        let mut e = Emitter::new();
        e.emit_u8_i32(Opcode::LoadI32, 0, 42);
        e.emit_u8(Opcode::Ret, 0);
        mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(0);
        mb.finish()
    }

    #[test]
    fn external_slice_and_weak_handle_are_zero_copy_and_drop_once() {
        let drops = AtomicUsize::new(0);
        let ctx = Box::new(DropCtx {
            buf: b"IBC0_PAYLOAD_0123456789".to_vec().into_boxed_slice(),
            drops: &drops as *const AtomicUsize,
        });
        let ptr = ctx.buf.as_ptr();
        let len = ctx.buf.len();
        let raw_ctx = Box::into_raw(ctx).cast::<c_void>();

        let root = unsafe { ModuleBytes::from_external(ptr, len, drop_ctx, raw_ctx) };
        let weak_root = root.downgrade();
        let s1 = root.slice(0..4).expect("header slice");
        let s2 = root.slice(5..12).expect("payload slice");
        let weak_s2 = s2.downgrade();
        let s3 = s2.slice(3..7).expect("nested slice");
        assert!(root.slice(len + 1..len + 1).is_none());

        assert_eq!(&*s1, b"IBC0");
        assert_eq!(&*s2, b"PAYLOAD");
        assert_eq!(&*s3, b"LOAD");
        assert_eq!(s1.as_ptr(), ptr);
        assert_eq!(s2.as_ptr(), unsafe { ptr.add(5) });
        assert_eq!(s3.as_ptr(), unsafe { ptr.add(8) });
        assert!(root.ptr_eq(&root.clone()));
        assert!(!root.ptr_eq(&s1));
        assert!(s2.ptr_eq(&root.slice(5..12).unwrap()));
        assert!(weak_root.upgrade().unwrap().ptr_eq(&root));
        assert!(weak_s2.upgrade().unwrap().ptr_eq(&s2));
        assert_eq!(weak_root.strong_count(), 4);

        drop(root);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(s1);
        drop(s2);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(s3);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(weak_root.strong_count(), 0);
        assert!(weak_root.upgrade().is_none());
        assert!(weak_s2.upgrade().is_none());

        // Owned variant weak handle round-trip.
        let owned = ModuleBytes::from(b"0123456789".as_slice());
        let owned_sub = owned.slice(2..7).unwrap();
        let weak_owned = owned_sub.downgrade();
        assert_eq!(weak_owned.strong_count(), 2);
        assert!(weak_owned.upgrade().unwrap().ptr_eq(&owned_sub));
        drop(owned);
        drop(owned_sub);
        assert_eq!(weak_owned.strong_count(), 0);
        assert!(weak_owned.upgrade().is_none());
    }

    #[test]
    fn external_from_null_nonempty_panics_without_leaking_ctx() {
        let drops = AtomicUsize::new(0);
        let ctx = Box::new(DropCtx {
            buf: Box::new([]),
            drops: &drops as *const AtomicUsize,
        });
        let raw_ctx = Box::into_raw(ctx).cast::<c_void>();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            let _ = ModuleBytes::from_external(std::ptr::null(), 16, drop_ctx, raw_ctx);
        }));
        assert!(res.is_err());
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn external_module_bytes_runs_end_to_end_and_drops_after_vm() {
        let raw_ibc = build_return_42_module();
        let drops = AtomicUsize::new(0);
        let ctx = Box::new(DropCtx {
            buf: raw_ibc.into_boxed_slice(),
            drops: &drops as *const AtomicUsize,
        });
        let ptr = ctx.buf.as_ptr();
        let len = ctx.buf.len();
        let raw_ctx = Box::into_raw(ctx).cast::<c_void>();

        let bytes = unsafe { ModuleBytes::from_external(ptr, len, drop_ctx, raw_ctx) };
        let verified = VerifiedModule::from_module_bytes(bytes.clone()).expect("verify external");

        let mut vm1 = Vm::new(VmConfig::default()).expect("vm1");
        let v1 = vm1.run_verified_module(&verified).expect("run verified external");
        assert_eq!(vm1.format_value(v1), "42");
        assert_eq!(vm1.modules[0].bytes.as_ptr(), ptr);

        let mut vm2 = Vm::new(VmConfig::default()).expect("vm2");
        let v2 = vm2
            .run_module_once(|vm| vm.run_module_bytes_stepped_with(bytes, true, None, |_| {}))
            .expect("run external via load_module_bytes_id");
        assert_eq!(vm2.format_value(v2), "42");
        assert_eq!(vm2.modules[0].bytes.as_ptr(), ptr);

        drop(verified);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(vm1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(vm2);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
