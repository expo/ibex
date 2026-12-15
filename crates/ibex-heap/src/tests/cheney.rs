//! Regression tests for Cheney scanning and forwarding across collections.

use super::*;

#[test]
fn llp0028_001_cheney_scan_dedups_shapes_forwards_shared_cells_and_clears_remembered() {
    struct ShapeCounter {
        roots: Vec<Value>,
        seen: Vec<u32>,
    }
    impl RootVisitor for ShapeCounter {
        fn visit_roots(&mut self, v: &mut dyn SlotVisitor) {
            for r in &mut self.roots {
                v.visit_value(r);
            }
        }
        fn on_live_object_shape(&mut self, shape_id: u32) {
            self.seen.push(shape_id);
        }
    }

    let mut heap = Heap::new(8 * 1024 * 1024).unwrap();
    heap.gc_stress = false;
    let mut roots = ShapeCounter {
        roots: Vec::new(),
        seen: Vec::new(),
    };

    // Shared inline string & leaf cells (DoubleArray, BoxedDouble) referenced by multiple objects
    // to exercise the inline already-forwarded fast path and pointer-free leaf skips.
    let s_ptr = heap.alloc_gc(string_inline_size(5), &mut roots).unwrap();
    unsafe {
        let s = heap.ptr_to_raw(s_ptr) as *mut StringInlineCell;
        (*s).header = CellHeader::new(CellKind::StringInline, 0, 0, 0);
        (*s).hash = 123;
        (*s).byte_len = 5;
        core::ptr::copy_nonoverlapping(
            b"hello".as_ptr(),
            (s as *mut u8).add(core::mem::size_of::<StringInlineCell>()),
            5,
        );
    }
    let da_ptr = heap.alloc_gc(double_array_size(4), &mut roots).unwrap();
    unsafe {
        let d = heap.ptr_to_raw(da_ptr) as *mut DoubleArrayCell;
        (*d).header = CellHeader::new(CellKind::DoubleArray, 0, 0, 4);
        (*d).len = 2;
    }
    let bd_ptr = heap
        .alloc_gc(core::mem::size_of::<BoxedDoubleCell>(), &mut roots)
        .unwrap();
    unsafe {
        let b = heap.ptr_to_raw(bd_ptr) as *mut BoxedDoubleCell;
        (*b).header = CellHeader::new(CellKind::BoxedDouble, 0, 0, 0);
        (*b).value = 3.25;
    }

    // Template object with shape 5 (tests dedup across template + old-gen).
    let tpl_obj = heap.alloc_template(object_size(1)).unwrap();
    unsafe {
        let o = heap.ptr_to_raw(tpl_obj) as *mut ObjectCell;
        (*o).header = CellHeader::new(CellKind::Object, 0, 1, 5);
    }

    // Nursery objects sharing shapes 5, 1023 (< 1024, deduped) and 1024, 1500 (>= 1024, reported)
    // plus shared pointers to `s_ptr`, `da_ptr`, `bd_ptr`.
    let shapes = [5u32, 5, 1023, 1023, 1024, 1500, 1500];
    let mut arr_elems = Vec::new();
    for &shape in &shapes {
        let obj = heap.alloc_gc(object_size(3), &mut roots).unwrap();
        unsafe {
            let raw = heap.ptr_to_raw(obj);
            let o = raw as *mut ObjectCell;
            (*o).header = CellHeader::new(CellKind::Object, 0, 3, shape);
            (*o).overflow = HeapPtr32::NULL;
            (*o).proto = HeapPtr32::NULL;
            let slots = core::slice::from_raw_parts_mut(
                raw.add(core::mem::size_of::<ObjectCell>()) as *mut SmallValue,
                3,
            );
            slots[0] = SmallValue::from_string(s_ptr);
            slots[1] = SmallValue::from_object(da_ptr);
            slots[2] = SmallValue::from_boxed_double(bd_ptr);
        }
        arr_elems.push(obj);
    }
    let sv_arr = heap.alloc_gc(sv_array_size(8), &mut roots).unwrap();
    unsafe {
        let raw = heap.ptr_to_raw(sv_arr);
        let a = raw as *mut SmallValueArrayCell;
        (*a).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, 8);
        (*a).len = arr_elems.len() as u32;
        let elems = core::slice::from_raw_parts_mut(
            raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue,
            arr_elems.len(),
        );
        for (slot, &p) in elems.iter_mut().zip(&arr_elems) {
            *slot = SmallValue::from_object(p);
        }
    }
    let arr = heap
        .alloc_gc(core::mem::size_of::<ArrayCell>(), &mut roots)
        .unwrap();
    unsafe {
        let a = heap.ptr_to_raw(arr) as *mut ArrayCell;
        (*a).header = CellHeader::new(CellKind::Array, 0, 0, 0);
        (*a).proto = HeapPtr32::NULL;
        (*a).storage = sv_arr;
        (*a).props = HeapPtr32::NULL;
    }
    roots.roots.push(Value::from_object(arr));

    // Promote via minor GC (exercises `scan_cheney::<false>`), mark an old object remembered,
    // then compact via major GC (exercises `scan_cheney::<true>` + `record_live_shape`).
    heap.collect_minor(&mut roots).unwrap();
    let arr_after_minor = roots.roots[0].as_ptr().unwrap();
    let sv_after_minor =
        unsafe { (*(heap.ptr_to_raw(arr_after_minor) as *const ArrayCell)).storage };
    let first_obj = unsafe {
        let elems = core::slice::from_raw_parts(
            heap.ptr_to_raw(sv_after_minor)
                .add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue,
            shapes.len(),
        );
        elems[0].as_ptr().unwrap()
    };
    heap.remember_container(first_obj);
    let remembered = |heap: &Heap, ptr| unsafe {
        (*(heap.ptr_to_raw(ptr) as *const CellHeader)).meta & FLAG_REMEMBERED != 0
    };
    assert!(remembered(&heap, first_obj));

    heap.collect_major(&mut roots).unwrap();
    assert_eq!(
        roots.seen.iter().filter(|&&id| id == 5).count(),
        1,
        "shape 5 (< 1024) must be deduplicated across template and old-gen"
    );
    assert_eq!(
        roots.seen.iter().filter(|&&id| id == 1023).count(),
        1,
        "shape 1023 (bitset upper boundary) must be deduplicated"
    );
    assert!(
        roots.seen.contains(&1024) && roots.seen.contains(&1500),
        "shapes >= 1024 must still be reported at least once"
    );

    // Verify shared references still point to the exact same compacted cells after major GC.
    let arr_after_major = roots.roots[0].as_ptr().unwrap();
    let sv_after_major =
        unsafe { (*(heap.ptr_to_raw(arr_after_major) as *const ArrayCell)).storage };
    unsafe {
        let elems = core::slice::from_raw_parts(
            heap.ptr_to_raw(sv_after_major)
                .add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue,
            shapes.len(),
        );
        assert!(!remembered(&heap, elems[0].as_ptr().unwrap()));
        let s0 = *(heap
            .ptr_to_raw(elems[0].as_ptr().unwrap())
            .add(core::mem::size_of::<ObjectCell>()) as *const SmallValue);
        let s1 = *(heap
            .ptr_to_raw(elems[1].as_ptr().unwrap())
            .add(core::mem::size_of::<ObjectCell>()) as *const SmallValue);
        assert_eq!(
            s0, s1,
            "shared StringInline must forward to identical compacted address"
        );
        let str_raw = heap.ptr_to_raw(s0.as_ptr().unwrap());
        let bytes =
            core::slice::from_raw_parts(str_raw.add(core::mem::size_of::<StringInlineCell>()), 5);
        assert_eq!(bytes, b"hello");
    }
}

fn run_corrupt_forwarding_case(corrupt_extra: impl FnOnce(&Heap, HeapPtr32) -> u32) {
    let mut heap = Heap::new(8 * 1024 * 1024).unwrap();
    heap.gc_stress = false;
    let mut roots = VecRoots(Vec::new());
    let obj = heap.alloc_gc(object_size(0), &mut roots).unwrap();
    unsafe {
        let o = heap.ptr_to_raw(obj) as *mut ObjectCell;
        (*o).header = CellHeader::new(CellKind::Object, 0, 0, 1);
        (*o).overflow = HeapPtr32::NULL;
        (*o).proto = HeapPtr32::NULL;
    }
    roots.0.push(Value::from_object(obj));
    // Promote to old-space first so major GC's `Evac<true>` inspects the cell in from-space.
    heap.collect_minor(&mut roots).unwrap();
    let old_obj = roots.0[0].as_ptr().unwrap();
    let bad_extra = corrupt_extra(&heap, old_obj);
    unsafe {
        let hdr = heap.cage_base().add(old_obj.raw() as usize) as *mut CellHeader;
        (*hdr).meta |= FLAG_FORWARDED;
        (*hdr).extra = bad_extra;
    }
    let res = heap.collect_major(&mut roots);
    assert!(res.is_err(), "corrupt forwarding pointer must fail GC");
    assert!(
        heap.is_poisoned(),
        "corrupt forwarding pointer must terminally poison heap"
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "corrupt/poisoned forwarding ptr")
)]
fn llp0028_001_corrupt_forwarding_null_poisons_heap() {
    run_corrupt_forwarding_case(|_, _| 0);
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "corrupt/poisoned forwarding ptr")
)]
fn llp0028_001_corrupt_forwarding_unaligned_to_space_poisons_heap() {
    run_corrupt_forwarding_case(|heap, _| heap.old_start_for(!heap.old_in_b) + 4);
}

#[test]
#[cfg_attr(debug_assertions, should_panic(expected = "self-forwarding cycle"))]
fn llp0028_001_corrupt_forwarding_self_cycle_poisons_heap() {
    run_corrupt_forwarding_case(|_, old_obj| old_obj.raw());
}

// @ref LLP 0024#31-splay-collections-2026-12-15 — skip a minor that cannot refill the budget
#[test]
fn exhausted_budget_collects_major_only_when_allocation_paid_for_it() {
    struct Roots(Vec<Value>);
    impl RootVisitor for Roots {
        fn visit_roots(&mut self, v: &mut dyn SlotVisitor) {
            for r in &mut self.0 {
                v.visit_value(r);
            }
        }
    }
    let alloc = |heap: &mut Heap, roots: &mut Roots, cap: u32| {
        let p = heap.alloc_gc(double_array_size(cap), roots).unwrap();
        unsafe {
            (heap.ptr_to_raw(p) as *mut DoubleArrayCell).write(DoubleArrayCell {
                header: CellHeader::new(CellKind::DoubleArray, 0, 0, cap),
                len: 0,
                pad: 0,
            });
        }
        p
    };
    for live in [false, true] {
        let mut heap = Heap::new(64 * 1024 * 1024).unwrap();
        heap.set_gc_profile(GcProfile::Throughput);
        heap.gc_stress = false;
        let mut roots = Roots(Vec::new());
        // Arrays above a quarter of the nursery go to the old generation. Leave 2 to 4 MiB of budget.
        while heap.max_heap_bytes - heap.charged_bytes() > 4 * 1024 * 1024 {
            let p = alloc(&mut heap, &mut roots, 256 * 1024);
            if live {
                roots.0.push(Value::from_cell(p));
            }
        }
        if live {
            heap.collect_major(&mut roots).unwrap();
        }
        let before = (heap.minor_gcs, heap.major_gcs);
        while (heap.minor_gcs, heap.major_gcs) == before {
            alloc(&mut heap, &mut roots, 1024);
        }
        let expected = if live { (before.0 + 1, before.1) } else { (before.0, before.1 + 1) };
        assert_eq!((heap.minor_gcs, heap.major_gcs), expected, "live={live}");
    }
}

#[test]
fn nursery_grows_while_groups_bypass_it_until_the_next_major() {
    struct NoRoots;
    impl RootVisitor for NoRoots {
        fn visit_roots(&mut self, _: &mut dyn SlotVisitor) {}
    }
    let mut heap = Heap::new(64 * 1024 * 1024).unwrap();
    heap.set_gc_profile(GcProfile::Throughput);
    heap.gc_stress = false;
    let size = |heap: &Heap| heap.nursery_alloc_end - heap.nursery_start;
    assert_eq!(size(&heap), DEFAULT_NURSERY_BYTES);
    heap.pretenure_credit = 1024;
    let p = heap.try_pretenure_group(1024).unwrap();
    unsafe {
        (heap.ptr_to_raw(p) as *mut DoubleArrayCell).write(DoubleArrayCell {
            header: CellHeader::new(CellKind::DoubleArray, 0, 0, (1024 - 16) / 8),
            len: 0,
            pad: 0,
        });
    }
    assert_eq!(size(&heap), heap.nursery_end - heap.nursery_start);
    heap.collect_major(&mut NoRoots).unwrap();
    assert_eq!(size(&heap), DEFAULT_NURSERY_BYTES);
}

#[test]
fn compact_profile_keeps_fixed_nursery_and_immediate_old_release() {
    struct Roots(Vec<Value>);
    impl RootVisitor for Roots {
        fn visit_roots(&mut self, v: &mut dyn SlotVisitor) {
            for r in &mut self.0 {
                v.visit_value(r);
            }
        }
    }
    let mut heap = Heap::new(128 * 1024 * 1024).unwrap();
    assert_eq!(heap.gc_profile, GcProfile::Compact);
    heap.gc_stress = false;
    let mut roots = Roots(Vec::new());

    // Compact profile never retains retired old semi-space even on back-to-back majors.
    heap.retire_old_space(heap.old_b_start, 4096);
    heap.retire_old_space(heap.old_a_start, 4096);
    assert_eq!(heap.retained_old, None);

    // Compact profile never grows nursery or grants pretenure_credit across low- or high-survival minors.
    let keep_len = (gc::NURSERY_GROWTH_MIN_PROMOTED as usize / 8) + 64;
    for _ in 0..4 {
        let p = heap.alloc_gc(double_array_size(keep_len as u32), &mut roots).unwrap();
        unsafe {
            (heap.ptr_to_raw(p) as *mut DoubleArrayCell).write(DoubleArrayCell {
                header: CellHeader::new(CellKind::DoubleArray, 0, 0, keep_len as u32),
                len: keep_len as u32,
                pad: 0,
            });
        }
        roots.0.push(Value::from_object(p));
        heap.collect_minor(&mut roots).unwrap();
        roots.0.clear();
    }
    assert_eq!(heap.nursery_alloc_end - heap.nursery_start, DEFAULT_NURSERY_BYTES);
    assert_eq!(heap.pretenure_credit, 0);
    assert!(heap.try_pretenure_group(1024).is_none());
}
