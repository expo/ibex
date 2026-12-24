//! Generic ES2024 `Array.prototype.sort` and `Array.prototype.toSorted`.

use super::*;
use crate::abi::VmState;
use crate::root::{Handle, VmScratch};
use ibex_heap::{Heap, OutOfMemory};

/// Charge host scratch memory for large C `Array.prototype.sort` fast paths (`alen > 1024`)
/// against `Heap::max_heap_bytes`. Returns `1` on success, `0` if over budget (so C bails
/// cleanly to Rust's `sort_scratch` without latching OOM).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_sort_scratch_charge(state: *mut VmState, bytes: usize) -> i32 {
    if state.is_null() {
        return 0;
    }
    let vm = unsafe { &mut *((*state).vm_ptr as *mut Vm) };
    vm.sync_heap_from_state();
    i32::from(vm.heap.charge_aux(bytes).is_ok())
}

/// Release host scratch memory charged by [`ibex_sort_scratch_charge`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_sort_scratch_release(state: *mut VmState, bytes: usize) {
    if state.is_null() || bytes == 0 {
        return;
    }
    let vm = unsafe { &mut *((*state).vm_ptr as *mut Vm) };
    vm.heap.release_aux(bytes);
}

pub fn builtin_array_to_sorted(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !arg0.is_undefined() && !crate::proxy::is_callable(vm, arg0) {
        return Err(
            vm.make_type_error("The comparison function must be either a function or undefined")
        );
    }
    let mut scope = vm.root_scope();
    let h_cmp = scope.root(arg0);
    let this_val = require_coercible(scope.vm(), this_val, "toSorted")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if len > u32::MAX as u64 {
        return Err(scope.vm().make_range_error("Invalid array length"));
    }
    let out = alloc_array(
        scope.vm(),
        (len as usize).min(1024),
        ElementsKind::PackedValues,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..len {
        charge_loop_fuel(scope.vm(), i)?;
        let tv = scope.get(h_this);
        let v = elem_get(scope.vm(), tv, i)?;
        let o = scope.get_ptr(h_out);
        array_push(scope.vm(), o, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    let cloned = scope.get(h_out);
    let cmp = scope.get(h_cmp);
    sort(scope.vm(), cloned, cmp, true)
}

enum SortKey<'vm> {
    Vm(Handle<'vm>),
    Text(Vec<u16>),
}

fn sort_key_of<'vm>(
    scope: &mut crate::root::RootScope<'vm>,
    prim: Value,
) -> Result<SortKey<'vm>, Value> {
    if prim.is_string() {
        return Ok(SortKey::Vm(scope.root(prim)));
    }
    if prim.is_symbol() {
        return Err(scope
            .vm()
            .make_type_error("Cannot convert a Symbol value to a string"));
    }
    let text = scope.vm().format_primitive(prim);
    if !prim.is_bigint() {
        return Ok(SortKey::Text(text.encode_utf16().collect()));
    }
    let ptr = scope
        .vm()
        .alloc_str(&text)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(SortKey::Vm(scope.root(Value::from_string(ptr))))
}

fn sort_key_cmp(
    scope: &crate::root::RootScope<'_>,
    a: &SortKey<'_>,
    b: &SortKey<'_>,
) -> core::cmp::Ordering {
    use crate::string::{heap_string_cmp_units, heap_strings_cmp};
    let heap = &scope.vm_ref().heap;
    unsafe {
        match (a, b) {
            (SortKey::Vm(x), SortKey::Vm(y)) => {
                heap_strings_cmp(heap, scope.get_ptr(*x), scope.get_ptr(*y))
            }
            (SortKey::Vm(x), SortKey::Text(y)) => heap_string_cmp_units(heap, scope.get_ptr(*x), y),
            (SortKey::Text(x), SortKey::Vm(y)) => {
                heap_string_cmp_units(heap, scope.get_ptr(*y), x).reverse()
            }
            (SortKey::Text(x), SortKey::Text(y)) => x.cmp(y),
        }
    }
}

pub fn builtin_array_sort(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let cmp = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !cmp.is_undefined() && !crate::proxy::is_callable(vm, cmp) {
        return Err(
            vm.make_type_error("The comparison function must be either a function or undefined")
        );
    }
    sort(vm, this_val, cmp, false)
}

// @ref LLP 0019.003#34-array-sorting — at these reservations all values are
// handles or owned text. Collecting cannot repeat a getter or comparison.
// VmScratch itself can hold unrooted values and must never implicitly collect.
fn sort_scratch<T>(
    vm: &mut Vm,
    count: usize,
    reserve: impl FnOnce(&mut Heap, usize) -> Result<VmScratch<T>, OutOfMemory>,
) -> Result<VmScratch<T>, OutOfMemory> {
    let bytes = count.saturating_mul(core::mem::size_of::<T>());
    let limit = vm.heap.max_heap_bytes;
    if bytes <= limit
        && bytes > limit.saturating_sub(vm.heap.charged_bytes())
        && !vm.memory_exhausted()
    {
        vm.collect_for_aux()?;
    }
    let scratch = reserve(&mut vm.heap, count)?;
    vm.clamp_nursery_to_heap_limit();
    Ok(scratch)
}

// Release any earlier scratch before allocating a catchable exception.
// A failed collection already stopped dispatch.
fn scratch_error(vm: &mut Vm) -> Value {
    if vm.memory_exhausted() {
        Value::UNDEFINED
    } else {
        vm.make_range_error("Out of memory")
    }
}

fn sort(vm: &mut Vm, this_val: Value, cmp: Value, to_sorted: bool) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_cmp = scope.root(cmp);
    let this_val = require_coercible(scope.vm(), this_val, "sort")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if len <= 1 {
        return Ok(scope.get(h_this));
    }
    let len_usize = len.min(10_000_000) as usize;
    let mut elem_handles = Vec::with_capacity(len_usize.min(1024));
    let mut undef_count = 0usize;
    let mut sparse_indices: Option<Vec<u64>> = None;
    if len > 65_536
        && let Some(arr_ptr) = is_array_cell(scope.vm_ref(), scope.get(h_this))
    {
        // Fast sparse collection for huge sparse ArrayCell (avoids O(2^32) scan).
        let (dense_len, props_ptr) = unsafe {
            let arr = &*(scope.vm_ref().heap.ptr_to_raw(arr_ptr) as *const ibex_heap::ArrayCell);
            let dlen = if arr.storage.is_null() {
                0usize
            } else if arr.header.aux() == (ElementsKind::PackedDouble as u16) {
                (*(scope.vm_ref().heap.ptr_to_raw(arr.storage)
                    as *const ibex_heap::DoubleArrayCell))
                    .len as usize
            } else {
                (*(scope.vm_ref().heap.ptr_to_raw(arr.storage)
                    as *const ibex_heap::SmallValueArrayCell))
                    .len as usize
            };
            (dlen.min(len as usize), arr.props)
        };
        let mut present = Vec::new();
        for i in 0..dense_len {
            if array_has(scope.vm_ref(), arr_ptr, i) {
                present.push(i as u64);
            }
        }
        if !props_ptr.is_null() {
            let ps = unsafe {
                (*(scope.vm_ref().heap.ptr_to_raw(props_ptr) as *const ibex_heap::ObjectCell))
                    .header
                    .extra
            };
            for (atom, _) in scope.vm_ref().shapes.own_keys_in_order(ps) {
                if let Some(i) = crate::descriptor::parse_array_index_str(
                    scope.vm_ref().roots.atoms.get_str(atom),
                ) && (i as u64) < len
                    && (i as usize) >= dense_len
                {
                    present.push(i as u64);
                }
            }
            present.sort_unstable();
            present.dedup();
        }
        for &i in &present {
            let tv = scope.get(h_this);
            let v = elem_get(scope.vm(), tv, i)?;
            if v.is_undefined() {
                undef_count += 1;
            } else {
                elem_handles.push(scope.root(v));
            }
        }
        sparse_indices = Some(present);
    } else {
        for i in 0..len {
            charge_loop_fuel(scope.vm(), i)?;
            let tv = scope.get(h_this);
            if !elem_has(scope.vm(), tv, i)? {
                continue;
            }
            let tv = scope.get(h_this);
            let v = elem_get(scope.vm(), tv, i)?;
            if v.is_undefined() {
                undef_count += 1;
            } else {
                elem_handles.push(scope.root(v));
            }
        }
    }
    let item_count = elem_handles.len();
    if item_count > 1 {
        if scope.get(h_cmp).is_undefined() {
            let mut keys = sort_scratch(scope.vm(), item_count, VmScratch::try_with_capacity)
                .map_err(|_| scratch_error(scope.vm()))?;
            for &h in &elem_handles {
                let v = scope.get(h);
                let key = if v.is_string() {
                    SortKey::Vm(h)
                } else {
                    let prim = match crate::coerce::to_primitive(
                        scope.vm(),
                        v,
                        crate::coerce::PrimHint::String,
                    ) {
                        Ok(p) => p,
                        Err(e) => {
                            keys.release(&mut scope.vm().heap);
                            return Err(e);
                        }
                    };
                    match sort_key_of(&mut scope, prim) {
                        Ok(k) => k,
                        Err(e) => {
                            keys.release(&mut scope.vm().heap);
                            return Err(e);
                        }
                    }
                };
                if keys.try_push(&mut scope.vm().heap, key).is_err() {
                    keys.release(&mut scope.vm().heap);
                    return Err(scope.vm().make_range_error("Out of memory"));
                }
            }
            // @ref LLP 0015#42-honest-crust-kernel-tcb--sound-short-borrow-locala-api-piloted-first — Local<'a> + VmScratch 3-file pilot (array_generic)
            let mut order = match sort_scratch(scope.vm(), item_count, VmScratch::try_with_capacity)
            {
                Ok(o) => o,
                Err(_) => {
                    keys.release(&mut scope.vm().heap);
                    return Err(scratch_error(scope.vm()));
                }
            };
            for i in 0..item_count {
                let _ = order.try_push(&mut scope.vm().heap, i);
            }
            order.sort_by(|&a, &b| sort_key_cmp(&scope, &keys[a], &keys[b]));
            keys.release(&mut scope.vm().heap);
            let mut reordered =
                match sort_scratch(scope.vm(), item_count, VmScratch::try_with_capacity) {
                    Ok(r) => r,
                    Err(_) => {
                        order.release(&mut scope.vm().heap);
                        return Err(scratch_error(scope.vm()));
                    }
                };
            for idx in order.into_iter_releasing(&mut scope.vm().heap) {
                let _ = reordered.try_push(&mut scope.vm().heap, elem_handles[idx]);
            }
            elem_handles.clear();
            elem_handles.extend(reordered.into_iter_releasing(&mut scope.vm().heap));
        } else {
            let mut scratch = if item_count > RUN {
                sort_scratch(scope.vm(), item_count, |heap, len| {
                    VmScratch::try_from_elem(heap, elem_handles[0], len)
                })
                .map_err(|_| scratch_error(scope.vm()))?
            } else {
                VmScratch::new()
            };
            let result = sort_handles(&mut elem_handles, &mut scratch, to_sorted, |left, right| {
                let a = scope.get_local(left).value();
                let b = scope.get_local(right).value();
                let cb = scope.get_local(h_cmp).value();
                let result = scope.vm().call_value(cb, Value::UNDEFINED, &[a, b])?;
                Ok(crate::coerce::to_number(scope.vm(), result)? < 0.0)
            });
            scratch.release(&mut scope.vm().heap);
            result?;
        }
    }
    for (i, &h) in elem_handles.iter().enumerate() {
        let tv = scope.get(h_this);
        let v = scope.get(h);
        elem_set(scope.vm(), tv, i as u64, v)?;
    }
    for i in item_count..(item_count + undef_count) {
        let tv = scope.get(h_this);
        elem_set(scope.vm(), tv, i as u64, Value::UNDEFINED)?;
    }
    let total_defined = (item_count + undef_count) as u64;
    if let Some(present) = sparse_indices {
        for idx in present {
            if idx >= total_defined {
                let tv = scope.get(h_this);
                elem_delete(scope.vm(), tv, idx)?;
            }
        }
    } else {
        for i in total_defined..len {
            charge_loop_fuel(scope.vm(), i)?;
            let tv = scope.get(h_this);
            elem_delete(scope.vm(), tv, i)?;
        }
    }
    Ok(scope.get(h_this))
}

// @ref LLP 0019.003#34-array-sorting — Node compares the incoming item to
// earlier ones. Keep the callback direction in sync with dispatch_fast_w21.c.
const RUN: usize = 64;

fn sort_handles<'a>(
    items: &mut [Handle<'a>],
    scratch: &mut [Handle<'a>],
    to_sorted: bool,
    mut less: impl FnMut(Handle<'a>, Handle<'a>) -> Result<bool, Value>,
) -> Result<(), Value> {
    for run in items.chunks_mut(RUN) {
        let mut sorted = 1;
        if run.len() >= 8 || (to_sorted && run.len() > 1) {
            let descending = less(run[1], run[0])?;
            sorted = 2;
            while sorted < run.len() && less(run[sorted], run[sorted - 1])? == descending {
                sorted += 1;
            }
            // Only reverse a strictly descending prefix, preserving ties.
            if descending {
                run[..sorted].reverse();
            }
        }
        for i in sorted..run.len() {
            let (mut lo, mut hi) = (0, i);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if less(run[i], run[mid])? {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            run[lo..=i].rotate_right(1);
        }
    }

    let mut width = RUN;
    while width < items.len() {
        for run in items.chunks_mut(2 * width) {
            if width >= run.len() || !less(run[width], run[width - 1])? {
                continue;
            }
            let (mut i, mut j) = (0, width);
            while i < width && j < run.len() {
                let out = i + j - width;
                if less(run[j], run[i])? {
                    scratch[out] = run[j];
                    j += 1;
                } else {
                    scratch[out] = run[i];
                    i += 1;
                }
            }
            // Any unmerged right suffix is already at its destination.
            scratch[i + j - width..j].copy_from_slice(&run[i..width]);
            run[..j].copy_from_slice(&scratch[..j]);
        }
        width *= 2;
    }
    Ok(())
}

#[test]
fn sort_scratch_reclaims_dead_cells_and_keeps_live_inputs() {
    const N: usize = RUN + 2;
    // Miss on the keys, on their index vector, or on the merge buffer.
    // Keeping the padding alive must still deny a buffer that will not fit.
    let key_bytes = N * core::mem::size_of::<SortKey>();
    for (cmp, room, keep) in [
        (false, 64, false),
        (false, key_bytes, false),
        (true, 64, false),
        (false, 64, true),
        (false, key_bytes, true),
    ] {
        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        let p = vm.alloc_str("zulu").unwrap();
        let z = vm.push_root(Value::from_string(p));
        let p = vm.alloc_str("alpha").unwrap();
        let a = vm.push_root(Value::from_string(p));
        let array = alloc_array(&mut vm, N, ElementsKind::PackedValues).unwrap();
        let receiver = vm.push_root(Value::from_object(array));
        for i in 0..N {
            let array = vm.root_at(receiver).as_ptr().unwrap();
            let value = vm.root_at(if i % 2 == 0 { z } else { a });
            array_push(&mut vm, array, value).unwrap();
        }
        // Reserve handle space separately so that only sort scratch is tight.
        let saved = vm.roots.handles.len();
        for _ in 0..N + 32 {
            vm.push_root(Value::UNDEFINED);
        }
        vm.pop_roots(saved);
        let p = vm.alloc_str(&"x".repeat(8192)).unwrap();
        let pad = vm.push_root(Value::from_string(p));
        vm.collect_major().unwrap();
        if !keep {
            vm.pop_roots(pad);
        }
        let before = vm.heap.major_gcs;
        let held = vm.heap.max_heap_bytes - vm.heap.charged_bytes() - room;
        vm.heap.charge_aux(held).unwrap();
        vm.sync_state_from_heap();
        let old = vm.root_at(receiver);
        // Boolean on these strings is always positive, so nothing moves.
        let callback = if cmp {
            Value::from_object(vm.roots.intrinsics.boolean_ctor)
        } else {
            Value::UNDEFINED
        };
        let result = builtin_array_sort(&mut vm, old, &[callback]);
        vm.heap.release_aux(held);
        assert!(vm.heap.major_gcs > before);
        let current = vm.root_at(receiver);
        if keep {
            let error = result.unwrap_err();
            if room == key_bytes {
                // The key vector must be released before constructing the RangeError.
                assert!(error.is_object() && !vm.memory_exhausted());
            }
        } else {
            assert_ne!(current, old);
            assert_eq!(result.unwrap(), current);
        }
        for i in 0..N {
            let first = if cmp || keep { i % 2 != 0 } else { i < N / 2 };
            assert_eq!(
                array_get(&vm, current.as_ptr().unwrap(), i),
                vm.root_at(if first { a } else { z })
            );
        }
    }
}

#[test]
fn specialized_sort_handles_large_arrays_and_clean_bailout() {
    let src = r#"
        const n = 5000;
        // Build via `[]` + `.push(...)` so the array stays PackedValues (ek == 1) and enters
        // the C Pattern 2 specialized object sort above 1,024 elements.
        const objs = [];
        for (let i = 0; i < n; i++) {
            objs.push({ id: i, score: ((i * 2654435761) >>> 0) % 100000 });
        }
        objs.sort((a, b) => a.score - b.score);
        for (let i = 1; i < n; i++) {
            if (objs[i - 1].score > objs[i].score) {
                throw new Error("object sort order broken at " + i);
            }
            if (objs[i - 1].score === objs[i].score && objs[i - 1].id > objs[i].id) {
                throw new Error("object sort stability broken at " + i);
            }
        }

        // PackedDouble (ek == 0) numeric sort above 1,024 elements.
        const nums = new Array(n);
        for (let i = 0; i < n; i++) {
            nums[i] = ((n - i) * 1.5) - 2500;
        }
        nums.sort((a, b) => a - b);
        for (let i = 1; i < n; i++) {
            if (nums[i - 1] > nums[i]) {
                throw new Error("numeric sort order broken at " + i);
            }
        }

        // PackedValues (ek == 1) finite-number sort above 1,024 elements.
        const pvNums = [null];
        pvNums.pop();
        for (let i = 0; i < n; i++) {
            pvNums.push(((n - i) * 1.25) - 1000);
        }
        pvNums.sort((a, b) => a - b);
        for (let i = 1; i < n; i++) {
            if (pvNums[i - 1] > pvNums[i]) {
                throw new Error("PackedValues numeric sort broken at " + i);
            }
        }

        // PackedDouble non-finite element near the tail must bail out cleanly to generic sort.
        const nonFinite = [];
        for (let i = 0; i < 1999; i++) {
            nonFinite.push(2000 - i);
        }
        nonFinite.push(Infinity);
        nonFinite.sort((a, b) => a - b);
        if (nonFinite[0] !== 2 || nonFinite[1999] !== Infinity) {
            throw new Error("non-finite tail bailout broken");
        }

        // PackedValues mixed-shape element near the tail must bail out cleanly to generic sort.
        const mixed = [];
        for (let i = 0; i < 1999; i++) {
            mixed.push({ score: 2000 - i });
        }
        mixed.push({ extra: 1, score: 0 });
        mixed.sort((a, b) => a.score - b.score);
        if (mixed[0].score !== 0 || mixed[1999].score !== 2000) {
            throw new Error("mixed shape sort broken");
        }
        objs[0].score + ":" + objs[n - 1].score + ":" + nums[0] + ":" + pvNums[0] + ":" + mixed[0].score
    "#;
    let ibc = ibex_compile::compile_source(src, &ibex_compile::CompileOptions::classic_script())
        .unwrap();
    for stress in [false, true] {
        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        vm.heap.gc_stress = stress;
        let val = vm.run_module(ibc.clone()).unwrap();
        assert!(val.is_string(), "stress={stress}");
    }

    // Verify large C sort respects Heap::max_heap_bytes: when aux scratch does not fit,
    // C bails cleanly without bypassing the cap, and Rust's sort_scratch enforces OOM.
    let oom_src = r#"
        const shared = { score: 1 };
        const arr = [];
        for (let i = 0; i < 10000; i++) arr.push(shared);
        arr.sort((a, b) => a.score - b.score);
        arr.length
    "#;
    let oom_ibc =
        ibex_compile::compile_source(oom_src, &ibex_compile::CompileOptions::classic_script())
            .unwrap();
    let mut tight_vm = Vm::new(crate::VmConfig::default()).unwrap();
    // Leave only 128 KiB free; 10,000 * 2 * 16 = 320 KiB C scratch must not bypass the cap.
    let held = tight_vm.heap.max_heap_bytes - tight_vm.heap.charged_bytes() - (128 << 10);
    tight_vm.heap.charge_aux(held).unwrap();
    tight_vm.sync_state_from_heap();
    let res = tight_vm.run_module(oom_ibc);
    tight_vm.heap.release_aux(held);
    assert!(res.is_err(), "large sort scratch must honor Heap::max_heap_bytes");
}

#[test]
fn large_specialized_sort_matches_metered_fuel_blocks() {
    for (label, src, expected) in [
        (
            "pattern2_objects",
            r#"
                const objs = [];
                for (let i = 0; i < 3000; i++) {
                    objs.push({ score: 3000 - i });
                }
                objs.sort((a, b) => a.score - b.score);
                objs[0].score + objs[2999].score
            "#,
            3001.0,
        ),
        (
            "pattern1_packed_values",
            r#"
                const arr = [null];
                arr.pop();
                for (let i = 0; i < 3000; i++) {
                    arr.push(3000 - i);
                }
                arr.sort((a, b) => a - b);
                arr[0] + arr[2999]
            "#,
            3001.0,
        ),
    ] {
        let ibc = ibex_compile::compile_source(src, &ibex_compile::CompileOptions::classic_script())
            .unwrap();
        let mut total = None;
        for budget in [u64::MAX, 1 << 40, 4096] {
            let mut vm = Vm::new(crate::VmConfig {
                fuel_budget: budget,
                ..Default::default()
            })
            .unwrap();
            let mut out = vm.run_module_stepped(ibc.clone()).unwrap();
            while matches!(out, crate::RunOutcome::OutOfFuel) {
                out = vm.resume_with_fuel(budget).unwrap();
            }
            let crate::RunOutcome::Completed(v) = out else {
                panic!("{label} budget={budget}: expected completion, got {out:?}");
            };
            assert_eq!(v.as_f64(), Some(expected), "{label} budget={budget}");
            let spent = vm.fuel_spent();
            assert_eq!(
                spent,
                *total.get_or_insert(spent),
                "{label}: fuel_spent must match across unlimited and finite budgets (budget={budget})"
            );
        }
    }
}
