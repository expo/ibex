//! ES2024 `%TypedArray%.prototype` methods:
//! `at`, `indexOf`, `lastIndexOf`, `includes`, `join`/`toString`, `copyWithin`, `reverse`,
//! `sort`, `forEach`, `map`, `filter`, `every`, `some`, `find`, `findIndex`, `findLast`,
//! `findLastIndex`, `reduce`, and `reduceRight`.

use crate::array::{call_iter_cb, resolve_fast_closure};
use crate::builtin_ids::BuiltinId;
use crate::coerce::{to_number, to_string_val};
use crate::string::value_to_bool;
use crate::proxy::is_callable;
use crate::typed_array::elements;
use crate::typed_array::{
    is_typed_array_detached, require_typed_array, typed_array_effective_len,
    typed_array_elem_size, typed_array_get_val, typed_array_set_val,
};
use crate::vm::Vm;
use ibex_heap::{TypedArrayCell, TypedArrayKind};
use ibex_value::Value;

pub fn dispatch(
    vm: &mut Vm,
    id: BuiltinId,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    match id {
        BuiltinId::TypedArrayAt => ta_at(vm, this_val, args),
        BuiltinId::TypedArrayIndexOf => ta_index_of(vm, this_val, args),
        BuiltinId::TypedArrayLastIndexOf => ta_last_index_of(vm, this_val, args),
        BuiltinId::TypedArrayIncludes => ta_includes(vm, this_val, args),
        BuiltinId::TypedArrayJoin => ta_join(vm, this_val, args),
        BuiltinId::TypedArrayCopyWithin => ta_copy_within(vm, this_val, args),
        BuiltinId::TypedArrayReverse => ta_reverse(vm, this_val),
        BuiltinId::TypedArraySort => ta_sort(vm, this_val, args),
        BuiltinId::TypedArrayForEach => ta_for_each(vm, this_val, args),
        BuiltinId::TypedArrayMap => ta_map(vm, this_val, args),
        BuiltinId::TypedArrayFilter => ta_filter(vm, this_val, args),
        BuiltinId::TypedArrayEvery => ta_every(vm, this_val, args),
        BuiltinId::TypedArraySome => ta_some(vm, this_val, args),
        BuiltinId::TypedArrayFind => ta_find(vm, this_val, args, false, false),
        BuiltinId::TypedArrayFindIndex => ta_find(vm, this_val, args, false, true),
        BuiltinId::TypedArrayFindLast => ta_find(vm, this_val, args, true, false),
        BuiltinId::TypedArrayFindLastIndex => ta_find(vm, this_val, args, true, true),
        BuiltinId::TypedArrayReduce => ta_reduce(vm, this_val, args, false),
        BuiltinId::TypedArrayReduceRight => ta_reduce(vm, this_val, args, true),
        _ => Ok(Value::UNDEFINED),
    }
}

fn is_truthy(vm: &Vm, v: Value) -> bool {
    unsafe { value_to_bool(vm.heap.cage_base(), v) }
}

fn to_int_or_inf(vm: &mut Vm, v: Value) -> Result<f64, Value> {
    let n = to_number(vm, v)?;
    if n.is_nan() || n == 0.0 {
        Ok(0.0)
    } else if n.is_infinite() {
        Ok(n)
    } else {
        Ok(n.trunc())
    }
}

fn ta_at(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, _, len) = require_typed_array(vm, this_val, "at")?;
    let saved = vm.push_root(this_val);
    let rel = to_int_or_inf(vm, args.first().copied().unwrap_or(Value::UNDEFINED))
        .inspect_err(|_| vm.pop_roots(saved))?;
    let ptr = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    let k = if rel >= 0.0 { rel } else { (len as f64) + rel };
    if k < 0.0 || k >= len as f64 || !k.is_finite() {
        return Ok(Value::UNDEFINED);
    }
    typed_array_get_val(vm, ptr, k as usize)
}

fn ta_index_of(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, kind, len) = require_typed_array(vm, this_val, "indexOf")?;
    if len == 0 {
        return Ok(Value::from_f64(-1.0));
    }
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(this_val);
    let r_search = vm.push_root(search);
    let from = if let Some(&fi) = args.get(1) {
        to_int_or_inf(vm, fi).inspect_err(|_| vm.pop_roots(saved))?
    } else {
        0.0
    };
    let ptr = vm.root_at(saved).as_ptr().unwrap();
    let search_live = vm.root_at(r_search);
    if from >= len as f64 {
        vm.pop_roots(saved);
        return Ok(Value::from_f64(-1.0));
    }
    let start = if from >= 0.0 {
        from as usize
    } else {
        ((len as f64) + from).max(0.0) as usize
    };
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
    // Converting `fromIndex` can shrink or detach the buffer. Elements that are gone never match.
    let end = len.min(typed_array_effective_len(vm, ta));
    if start >= end {
        vm.pop_roots(saved);
        return Ok(Value::from_f64(-1.0));
    }
    if matches!(kind, ibex_heap::TypedArrayKind::BigInt64 | ibex_heap::TypedArrayKind::BigUint64) {
        if !search_live.is_bigint() {
            vm.pop_roots(saved);
            return Ok(Value::from_f64(-1.0));
        }
        for i in start..end {
            let p_live = vm.root_at(saved).as_ptr().unwrap();
            let v = typed_array_get_val(vm, p_live, i).inspect_err(|_| vm.pop_roots(saved))?;
            let s_live = vm.root_at(r_search);
            if crate::bigint::bigint_cmp(vm, v.as_ptr().unwrap(), s_live.as_ptr().unwrap()) == std::cmp::Ordering::Equal {
                vm.pop_roots(saved);
                return Ok(Value::from_f64(i as f64));
            }
        }
        vm.pop_roots(saved);
        return Ok(Value::from_f64(-1.0));
    }
    vm.pop_roots(saved);
    if !search_live.is_number() {
        return Ok(Value::from_f64(-1.0));
    }
    let target = search_live.as_f64().unwrap();
    if target.is_nan() {
        return Ok(Value::from_f64(-1.0));
    }
    let at = elements::index_of(vm, ptr, start..end, false, target);
    Ok(Value::from_f64(at.map_or(-1.0, |i| i as f64)))
}

fn ta_last_index_of(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, kind, len) = require_typed_array(vm, this_val, "lastIndexOf")?;
    if len == 0 {
        return Ok(Value::from_f64(-1.0));
    }
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(this_val);
    let r_search = vm.push_root(search);
    let from = if let Some(&fi) = args.get(1) {
        to_int_or_inf(vm, fi).inspect_err(|_| vm.pop_roots(saved))?
    } else {
        (len as f64) - 1.0
    };
    let ptr = vm.root_at(saved).as_ptr().unwrap();
    let search_live = vm.root_at(r_search);
    let k = if from >= 0.0 {
        from.min((len - 1) as f64)
    } else {
        (len as f64) + from
    };
    if k < 0.0 {
        vm.pop_roots(saved);
        return Ok(Value::from_f64(-1.0));
    }
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
    // Converting `fromIndex` can shrink or detach the buffer. Elements that are gone never match.
    let end = (k as usize + 1).min(typed_array_effective_len(vm, ta));
    if end == 0 {
        vm.pop_roots(saved);
        return Ok(Value::from_f64(-1.0));
    }
    if matches!(kind, ibex_heap::TypedArrayKind::BigInt64 | ibex_heap::TypedArrayKind::BigUint64) {
        if !search_live.is_bigint() {
            vm.pop_roots(saved);
            return Ok(Value::from_f64(-1.0));
        }
        for i in (0..end).rev() {
            let p_live = vm.root_at(saved).as_ptr().unwrap();
            let v = typed_array_get_val(vm, p_live, i).inspect_err(|_| vm.pop_roots(saved))?;
            let s_live = vm.root_at(r_search);
            if crate::bigint::bigint_cmp(vm, v.as_ptr().unwrap(), s_live.as_ptr().unwrap()) == std::cmp::Ordering::Equal {
                vm.pop_roots(saved);
                return Ok(Value::from_f64(i as f64));
            }
        }
        vm.pop_roots(saved);
        return Ok(Value::from_f64(-1.0));
    }
    vm.pop_roots(saved);
    if !search_live.is_number() {
        return Ok(Value::from_f64(-1.0));
    }
    let target = search_live.as_f64().unwrap();
    if target.is_nan() {
        return Ok(Value::from_f64(-1.0));
    }
    let at = elements::index_of(vm, ptr, 0..end, true, target);
    Ok(Value::from_f64(at.map_or(-1.0, |i| i as f64)))
}

fn ta_includes(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, kind, len) = require_typed_array(vm, this_val, "includes")?;
    if len == 0 {
        return Ok(Value::FALSE);
    }
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(this_val);
    let r_search = vm.push_root(search);
    let from = if let Some(&fi) = args.get(1) {
        to_int_or_inf(vm, fi).inspect_err(|_| vm.pop_roots(saved))?
    } else {
        0.0
    };
    let ptr = vm.root_at(saved).as_ptr().unwrap();
    let search_live = vm.root_at(r_search);
    if from >= len as f64 {
        vm.pop_roots(saved);
        return Ok(Value::FALSE);
    }
    let start = if from >= 0.0 {
        from as usize
    } else {
        ((len as f64) + from).max(0.0) as usize
    };
    let (detached, cur_len) = unsafe {
        let ta = &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell);
        (is_typed_array_detached(vm, ta), typed_array_effective_len(vm, ta))
    };
    if detached {
        vm.pop_roots(saved);
        return Ok(Value::from_bool(search_live.is_undefined() && start < len));
    }
    if search_live.is_undefined() {
        vm.pop_roots(saved);
        // Any index in `start..len` past `cur_len` reads as `undefined`.
        return Ok(Value::from_bool(start < len && len > cur_len));
    }
    let scan_end = len.min(cur_len);
    if matches!(kind, ibex_heap::TypedArrayKind::BigInt64 | ibex_heap::TypedArrayKind::BigUint64) {
        if !search_live.is_bigint() {
            vm.pop_roots(saved);
            return Ok(Value::FALSE);
        }
        for i in start..scan_end {
            let p_live = vm.root_at(saved).as_ptr().unwrap();
            let v = typed_array_get_val(vm, p_live, i).inspect_err(|_| vm.pop_roots(saved))?;
            let s_live = vm.root_at(r_search);
            if crate::bigint::bigint_cmp(vm, v.as_ptr().unwrap(), s_live.as_ptr().unwrap()) == std::cmp::Ordering::Equal {
                vm.pop_roots(saved);
                return Ok(Value::TRUE);
            }
        }
        vm.pop_roots(saved);
        return Ok(Value::FALSE);
    }
    vm.pop_roots(saved);
    if !search_live.is_number() {
        return Ok(Value::FALSE);
    }
    let target = search_live.as_f64().unwrap();
    let range = start..scan_end.max(start);
    Ok(Value::from_bool(elements::index_of(vm, ptr, range, false, target).is_some()))
}

fn ta_join(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, kind, len) = require_typed_array(vm, this_val, "join")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let sep = match args.first().copied() {
        None => ",".to_owned(),
        Some(v) if v.is_undefined() => ",".to_owned(),
        Some(v) => to_string_val(scope.vm(), v)?,
    };
    let mut out = String::with_capacity(len.saturating_mul(4));
    let ptr = scope.get_ptr(h_this);
    let covered = unsafe {
        typed_array_effective_len(scope.vm_ref(), &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const TypedArrayCell))
    };
    if !crate::typed_array::is_bigint_typed_array(kind) && covered >= len {
        let mut out = Vec::with_capacity(len.saturating_mul(4));
        elements::for_ranges(scope.vm_ref(), ptr, len, |at, chunk| {
            for (i, &n) in chunk.iter().enumerate() {
                if at + i > 0 {
                    out.extend_from_slice(sep.as_bytes());
                }
                let whole = n as i32;
                if f64::from(whole) == n {
                    crate::json::write_i64(&mut out, whole.into());
                } else {
                    out.extend_from_slice(crate::string::format_js_f64(n, &mut crate::string::F64FmtBuffer::new()).as_bytes());
                }
            }
        });
        // SAFETY: a separator and numbers are both UTF-8.
        let out = unsafe { String::from_utf8_unchecked(out) };
        let s = scope.vm().alloc_str(&out).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        return Ok(Value::from_string(s));
    }
    for i in 0..len {
        if i > 0 {
            out.push_str(&sep);
        }
        let ptr = scope.get_ptr(h_this);
        let (detached, cur_len) = unsafe {
            let ta = &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const TypedArrayCell);
            (
                is_typed_array_detached(scope.vm_ref(), ta),
                typed_array_effective_len(scope.vm_ref(), ta),
            )
        };
        if !detached && i < cur_len {
            let v = typed_array_get_val(scope.vm(), ptr, i)?;
            let s_item = scope.vm().format_value(v);
            out.push_str(&s_item);
        }
    }
    let s = scope
        .vm()
        .alloc_str(&out)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(Value::from_string(s))
}

fn ta_copy_within(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, kind, len) = require_typed_array(vm, this_val, "copyWithin")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_a0 = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_a1 = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let h_a2 = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
    let a0 = scope.get(h_a0);
    let to = crate::typed_array_es2024::ta_relative_index(scope.vm(), a0, 0, len as i64)? as usize;
    let a1 = scope.get(h_a1);
    let from = crate::typed_array_es2024::ta_relative_index(scope.vm(), a1, 0, len as i64)? as usize;
    let a2 = scope.get(h_a2);
    let end =
        crate::typed_array_es2024::ta_relative_index(scope.vm(), a2, len as i64, len as i64)? as usize;
    let ptr = scope.get_ptr(h_this);
    let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
    if is_typed_array_detached(scope.vm_ref(), ta) {
        return Err(scope
            .vm()
            .make_type_error("Cannot perform copyWithin on a detached ArrayBuffer"));
    }
    let count = end.saturating_sub(from).min(len.saturating_sub(to));
    if count > 0 && from != to {
        crate::typed_array::require_typed_array_writable(scope.vm(), ptr)?;
        let es = typed_array_elem_size(kind);
        let max_end = (from.max(to) + count) * es;
        let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
        if let Some(base_ptr) = crate::typed_array::ta_resolve_bytes_rw(scope.vm_ref(), ta, 0, max_end)
        {
            unsafe {
                core::ptr::copy(base_ptr.add(from * es), base_ptr.add(to * es), count * es);
            }
        } else {
            #[cfg(feature = "shared-memory")]
            crate::typed_array_shared::ta_shared_copy_within(
                scope.vm_ref(),
                ta,
                from * es,
                to * es,
                count * es,
            );
        }
    }
    Ok(scope.get(h_this))
}

fn ta_reverse(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let (ptr, _, len) = require_typed_array(vm, this_val, "reverse")?;
    if elements::reverse(vm, ptr, len) {
        return Ok(this_val);
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    for i in 0..(len / 2) {
        let j = len - 1 - i;
        let ptr = scope.get_ptr(h_this);
        let a = typed_array_get_val(scope.vm(), ptr, i)?;
        let h_a = scope.root(a);
        let ptr = scope.get_ptr(h_this);
        let b = typed_array_get_val(scope.vm(), ptr, j)?;
        let ptr = scope.get_ptr(h_this);
        typed_array_set_val(scope.vm(), ptr, i, b)?;
        let ptr = scope.get_ptr(h_this);
        let av = scope.get(h_a);
        typed_array_set_val(scope.vm(), ptr, j, av)?;
    }
    Ok(scope.get(h_this))
}

/// Sort by a comparison function, which sees the pairs in the order that V8 shows them.
fn sort_by<T: Copy>(
    items: &mut [T],
    mut in_order: impl FnMut(T, T) -> Result<bool, Value>,
) -> Result<(), Value> {
    fn merge<T: Copy>(
        source: &mut [T],
        target: &mut [T],
        in_order: &mut impl FnMut(T, T) -> Result<bool, Value>,
    ) -> Result<(), Value> {
        let (len, mid) = (source.len(), source.len() / 2);
        if mid > 1 {
            merge(&mut target[..mid], &mut source[..mid], in_order)?;
        }
        if len - mid > 1 {
            merge(&mut target[mid..], &mut source[mid..], in_order)?;
        }
        let (mut left, mut right) = (0, mid);
        for out in target {
            if left < mid && (right == len || in_order(source[left], source[right])?) {
                *out = source[left];
                left += 1;
            } else {
                *out = source[right];
                right += 1;
            }
        }
        Ok(())
    }
    if items.len() < 2 {
        return Ok(());
    }
    merge(&mut items.to_vec(), items, &mut in_order)
}

/// Whether a verified function only returns `a - b` (`false`) or `b - a` (`true`).
///
/// @ref LLP 0019.003#34-array-sorting — the same comparators as for arrays
fn subtracts(code: *const u8) -> Option<bool> {
    use ibex_bc::Opcode;
    // SAFETY: verified code holds whole instructions, and one always follows a subtraction.
    let at = |i: usize| unsafe { *code.add(i) };
    if at(0) != Opcode::Sub as u8 || at(4) != Opcode::Ret as u8 || at(1) != at(5) {
        return None;
    }
    match (at(2), at(3)) {
        (0, 1) => Some(false),
        (1, 0) => Some(true),
        _ => None,
    }
}

pub(crate) fn sort_numbers_by(vm: &mut Vm, items: &mut [f64], cmp_fn: Value) -> Result<(), Value> {
    let fast = resolve_fast_closure(vm, cmp_fn);
    if let Some(descending) = fast.and_then(|(_, _, code)| subtracts(code))
        // `-0` and `+0` are equal here, and have to keep their order.
        && !items.iter().any(|n| n.is_nan() || n.to_bits() == (-0.0f64).to_bits())
    {
        elements::sort_numbers(items);
        if descending {
            items.reverse();
        }
        return Ok(());
    }
    let mut scope = vm.root_scope();
    let h_cmp = scope.root(cmp_fn);
    sort_by(items, |a, b| {
        let cmp = scope.get(h_cmp);
        let res = call_iter_cb(scope.vm(), fast, cmp, Value::UNDEFINED, &[Value::from_f64(a), Value::from_f64(b)])?;
        let d = to_number(scope.vm(), res)?;
        Ok(d.is_nan() || d <= 0.0)
    })
}

pub(crate) fn sort_bigint_typed_array(
    vm: &mut Vm,
    src_val: Value,
    dst_val: Value,
    kind: TypedArrayKind,
    len: usize,
    cmp_fn: Value,
) -> Result<Value, Value> {
    let signed = kind == TypedArrayKind::BigInt64;
    let src_ptr = src_val.as_ptr().unwrap();
    let mut vals: Vec<u64> = {
        let ta = unsafe { &*(vm.heap.ptr_to_raw(src_ptr) as *const TypedArrayCell) };
        let eff = len.min(typed_array_effective_len(vm, ta));
        let mut v = Vec::with_capacity(eff);
        for i in 0..eff {
            let u = if let Some(p) = crate::typed_array::ta_resolve_bytes_ro(vm, ta, i * 8, 8) {
                unsafe { core::ptr::read_unaligned(p as *const u64) }
            } else {
                #[cfg(feature = "shared-memory")]
                {
                    crate::typed_array_shared::ta_shared_get_u64(vm, ta, i).unwrap_or(0)
                }
                #[cfg(not(feature = "shared-memory"))]
                {
                    0
                }
            };
            v.push(u);
        }
        v
    };
    let mut scope = vm.root_scope();
    let h_dst = scope.root(dst_val);
    let h_cmp = scope.root(cmp_fn);
    if cmp_fn.is_undefined() {
        if signed {
            vals.sort_by_key(|&a| a as i64);
        } else {
            vals.sort_unstable();
        }
    } else {
        let big = |bits: u64| {
            if signed {
                crate::bigint::BigIntVal::from_i64(bits as i64)
            } else {
                crate::bigint::BigIntVal::from_u64(bits)
            }
        };
        sort_by(&mut vals, |a, b| {
            let cmp_live = scope.get(h_cmp);
            let mut scope = scope.vm().root_scope();
            let h_cmp = scope.root(cmp_live);
            let a_val = crate::bigint::alloc_bigint(scope.vm(), &big(a))
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_a = scope.root(a_val);
            let b_val = crate::bigint::alloc_bigint(scope.vm(), &big(b))
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let (a_live, cmp_live) = (scope.get(h_a), scope.get(h_cmp));
            let res = scope.vm().call_value(cmp_live, Value::UNDEFINED, &[a_live, b_val])?;
            let d = to_number(scope.vm(), res)?;
            Ok(d.is_nan() || d <= 0.0)
        })?;
    }
    let live_dst = scope.get(h_dst);
    let dst_ptr = live_dst.as_ptr().unwrap();
    crate::typed_array::require_typed_array_writable(scope.vm(), dst_ptr)?;
    let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(dst_ptr) as *const TypedArrayCell) };
    if !is_typed_array_detached(scope.vm_ref(), ta) {
        let eff = vals.len().min(typed_array_effective_len(scope.vm_ref(), ta));
        for (i, &u) in vals.iter().take(eff).enumerate() {
            if let Some(p) = crate::typed_array::ta_resolve_bytes_rw(scope.vm_ref(), ta, i * 8, 8) {
                unsafe { core::ptr::write_unaligned(p as *mut u64, u) };
            } else {
                #[cfg(feature = "shared-memory")]
                crate::typed_array_shared::ta_shared_set_u64(scope.vm_ref(), ta, i, u);
            }
        }
    }
    Ok(live_dst)
}

fn ta_sort(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let cmp_fn = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !cmp_fn.is_undefined() && !is_callable(vm, cmp_fn) {
        return Err(vm.make_type_error("TypedArray.prototype.sort comparator is not a function"));
    }
    let (ptr, kind, len) = require_typed_array(vm, this_val, "sort")?;
    crate::typed_array::require_typed_array_writable(vm, ptr)?;
    if matches!(kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64) {
        return sort_bigint_typed_array(vm, this_val, this_val, kind, len, cmp_fn);
    }
    if cmp_fn.is_undefined() && elements::sort(vm, ptr, len) {
        return Ok(this_val);
    }
    let mut vals = elements::numbers(vm, ptr, len);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    if cmp_fn.is_undefined() {
        // Only a shared buffer gets here. Sort a private copy.
        elements::sort_numbers(&mut vals);
    } else {
        sort_numbers_by(scope.vm(), &mut vals, cmp_fn)?;
    }
    let live_this = scope.get(h_this);
    elements::store_numbers(scope.vm_ref(), live_this.as_ptr().unwrap(), 0, &vals);
    Ok(live_this)
}

fn require_callback(vm: &mut Vm, args: &[Value], method: &str) -> Result<(Value, Value), Value> {
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !is_callable(vm, cb) {
        return Err(vm.make_type_error(&format!(
            "TypedArray.prototype.{method} callback is not a function"
        )));
    }
    let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    Ok((cb, this_arg))
}

fn ta_for_each(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, _, len) = require_typed_array(vm, this_val, "forEach")?;
    let (cb, this_arg) = require_callback(vm, args, "forEach")?;
    let fast = resolve_fast_closure(vm, cb);
    let saved = vm.push_root(this_val);
    let r_cb = vm.push_root(cb);
    let r_this = vm.push_root(this_arg);
    for i in 0..len {
        let ta_val = vm.root_at(saved);
        let elem = typed_array_get_val(vm, ta_val.as_ptr().unwrap(), i)
            .inspect_err(|_| vm.pop_roots(saved))?;
        let ta_val = vm.root_at(saved);
        let cb_live = vm.root_at(r_cb);
        let th_live = vm.root_at(r_this);
        call_iter_cb(vm, fast, cb_live, th_live, &[elem, Value::from_f64(i as f64), ta_val])
            .inspect_err(|_| vm.pop_roots(saved))?;
    }
    vm.pop_roots(saved);
    Ok(Value::UNDEFINED)
}

fn ta_map(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, kind, len) = require_typed_array(vm, this_val, "map")?;
    let (cb, this_arg) = require_callback(vm, args, "map")?;
    let fast = resolve_fast_closure(vm, cb);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_cb = scope.root(cb);
    let h_ta = scope.root(this_arg);
    let tv = scope.get(h_this);
    let out = crate::typed_array_es2024::typed_array_species_create(
        scope.vm(),
        tv,
        kind,
        &[Value::from_f64(len as f64)],
        Some(len),
    )?;
    let h_out = scope.root(out);
    for i in 0..len {
        let ta_val = scope.get(h_this);
        let elem = typed_array_get_val(scope.vm(), ta_val.as_ptr().unwrap(), i)?;
        let ta_val = scope.get(h_this);
        let cb_live = scope.get(h_cb);
        let th_live = scope.get(h_ta);
        let mapped = call_iter_cb(scope.vm(), fast, cb_live, th_live, &[elem, Value::from_f64(i as f64), ta_val])?;
        let out_ptr = scope.get_ptr(h_out);
        typed_array_set_val(scope.vm(), out_ptr, i, mapped)?;
    }
    Ok(scope.get(h_out))
}

fn ta_filter(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, kind, len) = require_typed_array(vm, this_val, "filter")?;
    let (cb, this_arg) = require_callback(vm, args, "filter")?;
    let fast = resolve_fast_closure(vm, cb);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_cb = scope.root(cb);
    let h_ta = scope.root(this_arg);
    let bigint = crate::typed_array::is_bigint_typed_array(kind);
    let (mut kept, mut numbers) = (Vec::new(), Vec::new());
    for i in 0..len {
        let ta_val = scope.get(h_this);
        let elem = typed_array_get_val(scope.vm(), ta_val.as_ptr().unwrap(), i)?;
        let h_el = bigint.then(|| scope.root(elem));
        let ta_val = scope.get(h_this);
        let cb_live = scope.get(h_cb);
        let th_live = scope.get(h_ta);
        let keep = call_iter_cb(scope.vm(), fast, cb_live, th_live, &[elem, Value::from_f64(i as f64), ta_val])?;
        if is_truthy(scope.vm_ref(), keep) {
            match h_el {
                Some(h) => kept.push(h),
                // An element that is gone reads as `undefined`, which converts to `NaN`.
                None => numbers.push(elem.as_f64().unwrap_or(f64::NAN)),
            }
        }
    }
    let count = kept.len() + numbers.len();
    let tv = scope.get(h_this);
    let out = crate::typed_array_es2024::typed_array_species_create(
        scope.vm(),
        tv,
        kind,
        &[Value::from_f64(count as f64)],
        Some(count),
    )?;
    let h_out = scope.root(out);
    if !numbers.is_empty() {
        let out_ptr = scope.get_ptr(h_out);
        crate::typed_array::require_typed_array_writable(scope.vm(), out_ptr)?;
        elements::store_numbers(scope.vm_ref(), out_ptr, 0, &numbers);
    }
    for (i, hv) in kept.into_iter().enumerate() {
        let v = scope.get(hv);
        let out_ptr = scope.get_ptr(h_out);
        typed_array_set_val(scope.vm(), out_ptr, i, v)?;
    }
    Ok(scope.get(h_out))
}

fn ta_every(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, _, len) = require_typed_array(vm, this_val, "every")?;
    let (cb, this_arg) = require_callback(vm, args, "every")?;
    let fast = resolve_fast_closure(vm, cb);
    let saved = vm.push_root(this_val);
    let r_cb = vm.push_root(cb);
    let r_this = vm.push_root(this_arg);
    for i in 0..len {
        let ta_val = vm.root_at(saved);
        let elem = typed_array_get_val(vm, ta_val.as_ptr().unwrap(), i)
            .inspect_err(|_| vm.pop_roots(saved))?;
        let ta_val = vm.root_at(saved);
        let cb_live = vm.root_at(r_cb);
        let th_live = vm.root_at(r_this);
        let ok = call_iter_cb(vm, fast, cb_live, th_live, &[elem, Value::from_f64(i as f64), ta_val])
            .inspect_err(|_| vm.pop_roots(saved))?;
        if !is_truthy(vm, ok) {
            vm.pop_roots(saved);
            return Ok(Value::FALSE);
        }
    }
    vm.pop_roots(saved);
    Ok(Value::TRUE)
}

fn ta_some(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let (_, _, len) = require_typed_array(vm, this_val, "some")?;
    let (cb, this_arg) = require_callback(vm, args, "some")?;
    let fast = resolve_fast_closure(vm, cb);
    let saved = vm.push_root(this_val);
    let r_cb = vm.push_root(cb);
    let r_this = vm.push_root(this_arg);
    for i in 0..len {
        let ta_val = vm.root_at(saved);
        let elem = typed_array_get_val(vm, ta_val.as_ptr().unwrap(), i)
            .inspect_err(|_| vm.pop_roots(saved))?;
        let ta_val = vm.root_at(saved);
        let cb_live = vm.root_at(r_cb);
        let th_live = vm.root_at(r_this);
        let ok = call_iter_cb(vm, fast, cb_live, th_live, &[elem, Value::from_f64(i as f64), ta_val])
            .inspect_err(|_| vm.pop_roots(saved))?;
        if is_truthy(vm, ok) {
            vm.pop_roots(saved);
            return Ok(Value::TRUE);
        }
    }
    vm.pop_roots(saved);
    Ok(Value::FALSE)
}

fn ta_find(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
    reverse: bool,
    return_index: bool,
) -> Result<Value, Value> {
    let name = match (reverse, return_index) {
        (false, false) => "find",
        (false, true) => "findIndex",
        (true, false) => "findLast",
        (true, true) => "findLastIndex",
    };
    let (_, _, len) = require_typed_array(vm, this_val, name)?;
    let (cb, this_arg) = require_callback(vm, args, name)?;
    let fast = resolve_fast_closure(vm, cb);
    let saved = vm.push_root(this_val);
    let r_cb = vm.push_root(cb);
    let r_this = vm.push_root(this_arg);
    for step in 0..len {
        let i = if reverse { len - 1 - step } else { step };
        let ta_val = vm.root_at(saved);
        let elem = typed_array_get_val(vm, ta_val.as_ptr().unwrap(), i)
            .inspect_err(|_| vm.pop_roots(saved))?;
        let r_elem = vm.push_root(elem);
        let ta_val = vm.root_at(saved);
        let cb_live = vm.root_at(r_cb);
        let th_live = vm.root_at(r_this);
        let ok = call_iter_cb(vm, fast, cb_live, th_live, &[vm.root_at(r_elem), Value::from_f64(i as f64), ta_val])
            .inspect_err(|_| vm.pop_roots(saved))?;
        let found_val = vm.root_at(r_elem);
        vm.pop_roots(r_elem);
        if is_truthy(vm, ok) {
            vm.pop_roots(saved);
            return Ok(if return_index {
                Value::from_f64(i as f64)
            } else {
                found_val
            });
        }
    }
    vm.pop_roots(saved);
    Ok(if return_index {
        Value::from_f64(-1.0)
    } else {
        Value::UNDEFINED
    })
}

fn ta_reduce(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
    right: bool,
) -> Result<Value, Value> {
    let name = if right { "reduceRight" } else { "reduce" };
    let (_ptr, _, len) = require_typed_array(vm, this_val, name)?;
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !is_callable(vm, cb) {
        return Err(vm.make_type_error(&format!(
            "TypedArray.prototype.{name} callback is not a function"
        )));
    }
    let fast = resolve_fast_closure(vm, cb);
    let has_init = args.len() >= 2;
    if !has_init && len == 0 {
        return Err(vm.make_type_error("Reduce of empty typed array with no initial value"));
    }
    let saved = vm.push_root(this_val);
    let r_cb = vm.push_root(cb);
    let (init_acc, start_step) = if has_init {
        (args[1], 0usize)
    } else {
        let first_idx = if right { len - 1 } else { 0 };
        let first_v = typed_array_get_val(vm, vm.root_at(saved).as_ptr().unwrap(), first_idx)
            .inspect_err(|_| vm.pop_roots(saved))?;
        (first_v, 1usize)
    };
    let r_acc = vm.push_root(init_acc);
    for step in start_step..len {
        let i = if right { len - 1 - step } else { step };
        let ta_val = vm.root_at(saved);
        let elem = typed_array_get_val(vm, ta_val.as_ptr().unwrap(), i)
            .inspect_err(|_| vm.pop_roots(saved))?;
        let ta_val = vm.root_at(saved);
        let acc = vm.root_at(r_acc);
        let cb_live = vm.root_at(r_cb);
        let next = call_iter_cb(
                vm,
                fast,
                cb_live,
                Value::UNDEFINED,
                &[acc, elem, Value::from_f64(i as f64), ta_val],
            )
            .inspect_err(|_| vm.pop_roots(saved))?;
        vm.roots.handles[r_acc] = next;
    }
    let res = vm.root_at(r_acc);
    vm.pop_roots(saved);
    Ok(res)
}

pub const AB_OP_DETACHED: u32 = 1;
pub const AB_OP_RESIZABLE: u32 = 2;
pub const AB_OP_MAX_BYTE_LENGTH: u32 = 3;
pub const AB_OP_RESIZE: u32 = 4;
pub const AB_OP_TRANSFER: u32 = 5;
pub const AB_OP_TRANSFER_FIXED: u32 = 6;

/// Dispatch ES2024 `ArrayBuffer.prototype.{detached,resizable,maxByteLength,resize,transfer,transferToFixedLength}`.
pub fn builtin_array_buffer_proto_op(
    vm: &mut Vm,
    op: u32,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    use crate::typed_array::{
        alloc_array_buffer, alloc_resizable_array_buffer, array_buffer_max_byte_len,
        is_array_buffer_resizable, parse_ta_index,
    };
    use ibex_heap::{
        ArrayBufferCell, CellHeader, CellKind, EPT_KIND_BUFFER, FLAG_AB_SHARED, FLAG_HOST_ARENA,
    };

    let Some(ptr) = this_val.as_ptr().filter(|_| this_val.is_object()) else {
        return Err(vm.make_type_error("Method called on non-ArrayBuffer"));
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::ArrayBuffer) || (hdr.flags() & FLAG_AB_SHARED) != 0 {
        return Err(vm.make_type_error("Method called on non-ArrayBuffer"));
    }
    let ab = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ArrayBufferCell) };
    let detached = !vm.heap.ept.is_live(ab.ept_handle, EPT_KIND_BUFFER);
    match op {
        AB_OP_DETACHED => Ok(Value::from_bool(detached)),
        AB_OP_RESIZABLE => Ok(Value::from_bool(is_array_buffer_resizable(ab))),
        AB_OP_MAX_BYTE_LENGTH => Ok(Value::from_f64(array_buffer_max_byte_len(ab) as f64)),
        AB_OP_RESIZE => {
            if (ab.header.flags() & FLAG_HOST_ARENA) != 0 {
                return Err(vm.make_type_error("Cannot resize a host-arena ArrayBuffer"));
            }
            if !is_array_buffer_resizable(ab) {
                return Err(vm.make_type_error("ArrayBuffer is not resizable"));
            }
            let saved = vm.push_root(this_val);
            let new_len = parse_ta_index(
                vm,
                args.first().copied().unwrap_or(Value::UNDEFINED),
                "Invalid ArrayBuffer resize length",
            )
            .inspect_err(|_| vm.pop_roots(saved))?;
            let p_live = vm.root_at(saved).as_ptr().unwrap();
            vm.pop_roots(saved);
            let ab_mut = unsafe { &mut *(vm.heap.ptr_to_raw(p_live) as *mut ArrayBufferCell) };
            let Some((ab_dp, ab_ept_len)) = vm.heap.ept.resolve_buffer_rw(ab_mut.ept_handle)
            else {
                if vm.heap.ept.is_readonly_buffer(ab_mut.ept_handle) {
                    return Err(vm.make_type_error("Cannot modify read-only shared ArrayBuffer"));
                }
                return Err(vm.make_type_error("Cannot resize a detached ArrayBuffer"));
            };
            let max_len = ab_mut.pad as usize;
            if new_len > max_len {
                return Err(vm.make_range_error("ArrayBuffer resize length exceeds maxByteLength"));
            }
            let old_len = (ab_mut.header.extra as usize).min(ab_ept_len);
            if new_len < old_len {
                unsafe {
                    core::ptr::write_bytes(ab_dp.add(new_len), 0, old_len - new_len);
                }
            }
            ab_mut.header.extra = new_len as u32;
            Ok(Value::UNDEFINED)
        }
        AB_OP_TRANSFER | AB_OP_TRANSFER_FIXED => {
            if (ab.header.flags() & FLAG_HOST_ARENA) != 0 {
                return Err(vm.make_type_error("Cannot transfer a host-arena ArrayBuffer"));
            }
            let preserve_resizable = op == AB_OP_TRANSFER;
            let saved = vm.push_root(this_val);
            let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
            let new_len_opt = if arg0.is_undefined() {
                None
            } else {
                Some(
                    parse_ta_index(vm, arg0, "Invalid ArrayBuffer transfer length")
                        .inspect_err(|_| vm.pop_roots(saved))?,
                )
            };
            let p_live = vm.root_at(saved).as_ptr().unwrap();
            let (is_det, old_len, was_resiz, old_max) = unsafe {
                let c = &*(vm.heap.ptr_to_raw(p_live) as *const ArrayBufferCell);
                (
                    !vm.heap.ept.is_live(c.ept_handle, EPT_KIND_BUFFER),
                    c.header.extra as usize,
                    is_array_buffer_resizable(c),
                    c.pad as usize,
                )
            };
            if is_det {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot transfer a detached ArrayBuffer"));
            }
            let new_len = new_len_opt.unwrap_or(old_len);
            let new_ab = if preserve_resizable && was_resiz {
                if new_len > old_max {
                    vm.pop_roots(saved);
                    return Err(vm.make_range_error("Transfer byte length exceeds maxByteLength"));
                }
                alloc_resizable_array_buffer(vm, new_len, old_max)
            } else {
                alloc_array_buffer(vm, new_len)
            }
            .map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("Out of memory")
            })?;
            let src_ptr = vm.root_at(saved).as_ptr().unwrap();
            vm.pop_roots(saved);
            let copy_len = old_len.min(new_len);
            if copy_len > 0 {
                unsafe {
                    let src_ab = &*(vm.heap.ptr_to_raw(src_ptr) as *const ArrayBufferCell);
                    let dst_ab = &*(vm.heap.ptr_to_raw(new_ab) as *const ArrayBufferCell);
                    if let (Some((sdp, slen)), Some((ddp, dlen))) = (
                        vm.heap.ept.resolve_buffer_ro(src_ab.ept_handle),
                        vm.heap.ept.resolve_buffer_rw(dst_ab.ept_handle),
                    ) && copy_len <= slen
                        && copy_len <= dlen
                    {
                        core::ptr::copy_nonoverlapping(sdp, ddp, copy_len);
                    }
                }
            }
            // @ref LLP 0016.004#24-product-path-flag_host_arena-buffer-safety-fix-cratesibex-vmsrctyped_arrayrs-hostrs — propagate detach errors
            if let Err(e) = vm.detach_array_buffer(Value::from_object(src_ptr)) {
                return Err(vm.make_type_error(&format!("Cannot transfer ArrayBuffer: {e}")));
            }
            Ok(Value::from_object(new_ab))
        }
        _ => Ok(Value::UNDEFINED),
    }
}
