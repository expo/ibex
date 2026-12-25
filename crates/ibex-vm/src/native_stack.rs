//! How much native stack the calling thread has left.

use core::cell::Cell;

/// Free stack to keep for error construction, unwinding and the native code
/// between two checks: 2 MiB, or a quarter of a stack smaller than 8 MiB.
const RESERVE: usize = 2 << 20;

/// Low end of the calling thread's native stack, and how much of it to keep free. The reserve is
/// zero if the bounds are unknown, or if the thread runs on another stack, such as a coroutine's.
/// Then only the fixed limits apply.
// @ref LLP 0019.003#35-large-argument-lists — ask the running thread, since a host can create the VM on another.
#[inline]
pub(crate) fn reserve() -> (usize, usize) {
    thread_local! {
        static BOUNDS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }
    #[cold]
    #[inline(never)]
    fn read(cell: &Cell<(usize, usize)>) -> (usize, usize) {
        cell.set(bounds().unwrap_or((1, 1)));
        cell.get()
    }
    let marker = 0u8;
    let here = core::ptr::addr_of!(marker).addr();
    let (low, high) = BOUNDS.with(|cell| if cell.get().1 == 0 { read(cell) } else { cell.get() });
    if (low..high).contains(&here) { (low, RESERVE.min((high - low) / 4)) } else { (0, 0) }
}

/// Whether the calling thread's native stack is nearly used up, or `None` if that is unknown.
#[inline(never)]
pub(crate) fn low() -> Option<bool> {
    let marker = 0u8;
    let (low, reserve) = reserve();
    (reserve != 0).then(|| core::ptr::addr_of!(marker).addr().wrapping_sub(low) < reserve)
}

#[cfg(target_vendor = "apple")]
fn bounds() -> Option<(usize, usize)> {
    // SAFETY: both calls query the current, live pthread. The returned
    // address is the upper end of its downward-growing stack.
    unsafe {
        let thread = libc::pthread_self();
        let high = libc::pthread_get_stackaddr_np(thread).addr();
        Some((high.checked_sub(libc::pthread_get_stacksize_np(thread))?, high))
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn bounds() -> Option<(usize, usize)> {
    let mut attr = core::mem::MaybeUninit::uninit();
    let mut base = core::ptr::null_mut();
    let mut size = 0;
    // SAFETY: initialize the attributes for this thread before querying
    // their bounds. Destroy them on both success and failure.
    unsafe {
        if libc::pthread_getattr_np(libc::pthread_self(), attr.as_mut_ptr()) != 0 {
            return None;
        }
        let status = libc::pthread_attr_getstack(attr.as_ptr(), &mut base, &mut size);
        libc::pthread_attr_destroy(attr.as_mut_ptr());
        if status != 0 || base.is_null() {
            return None;
        }
    }
    Some((base.addr(), base.addr().checked_add(size)?))
}

#[cfg(windows)]
fn bounds() -> Option<(usize, usize)> {
    unsafe extern "system" {
        fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
    }
    let (mut low, mut high) = (0, 0);
    // SAFETY: the call only writes the two bounds of the calling thread's stack.
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    Some((low, high))
}

#[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android", windows)))]
fn bounds() -> Option<(usize, usize)> {
    None
}
