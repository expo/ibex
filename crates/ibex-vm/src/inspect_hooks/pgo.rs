use super::Vm;

// @ref LLP 0037.000#33 — observe before entry, independently of stack sampling.
// SAFETY: dispatch owns the active VM. Only borrow its sink, and provide
// scalar IDs. No guest references or VM access cross the callback.
#[cfg(feature = "pgo-calls")]
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_profile_call(
    state: *mut crate::abi::VmState,
    caller: u32,
    last_pc: u32,
    target: u32,
) {
    let vm = unsafe { (*state).vm_ptr.cast::<Vm>() };
    let observer = unsafe { &mut (*vm).call_observer };
    if let Some(sink) = observer
        .as_mut()
        .or_else(|| unsafe { (*vm).profiler.as_mut() })
    {
        sink.on_resolved_call(caller, last_pc, (target != u32::MAX).then_some(target));
    }
}

// @ref LLP 0037.000#132 — the sink receives scalar feedback, never
// addresses, layout identifiers or guest values.
// SAFETY: dispatch has exclusive access to the active VM and the sink.
#[cfg(feature = "pgo-values")]
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_profile_values(
    state: *mut crate::abi::VmState,
    id: u32,
    pc: u32,
    masks: u64,
    native: u32,
) {
    let vm = unsafe { (*state).vm_ptr.cast::<Vm>() };
    let observer = unsafe { &mut (*vm).call_observer };
    if let Some(sink) = observer
        .as_mut()
        .or_else(|| unsafe { (*vm).profiler.as_mut() })
    {
        sink.on_values(id, pc, masks, native);
    }
}
