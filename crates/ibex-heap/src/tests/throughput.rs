//! Tests for the policies behind `GcProfile::Throughput`.

use super::*;

#[test]
fn pretenure_credit_survives_transient_minor_gc_and_major_reports_all_live_shapes() {
    struct ShapeRoots {
        vals: Vec<Value>,
        shapes: Vec<u32>,
    }
    impl RootVisitor for ShapeRoots {
        fn visit_native_cursors(&mut self, _f: &mut dyn FnMut(&mut HeapPtr32, &mut u32)) {}
        fn for_each_active_cursor_col(&self, _f: &mut dyn FnMut(HeapPtr32)) {}
        fn visit_roots(&mut self, visitor: &mut dyn SlotVisitor) {
            for val in &mut self.vals {
                visitor.visit_value(val);
            }
        }
        fn on_live_object_shape(&mut self, shape_id: u32) {
            self.shapes.push(shape_id);
        }
    }

    let mut heap = Heap::new_with_profile(16 * 1024 * 1024, false, GcProfile::Throughput).unwrap();
    heap.gc_stress = false;
    let mut roots = ShapeRoots {
        vals: Vec::new(),
        shapes: Vec::new(),
    };

    // Fill > half the nursery with rooted objects of shapes 5 (repeated), 700, and 1500 (>= 1024)
    // so the first minor GC grants pretenure_credit.
    let nursery_bytes = (heap.nursery_end - heap.nursery_start) as usize;
    let count = (nursery_bytes / 2) / object_size(0) + 64;
    for i in 0..count {
        let p = heap.alloc_gc(object_size(0), &mut roots).unwrap();
        let sid = match i {
            0 => 700,
            1 => 1500,
            _ => 5,
        };
        unsafe {
            let obj = heap.ptr_to_raw(p) as *mut ObjectCell;
            (*obj).header = CellHeader::new(CellKind::Object, 0, 0, sid);
            (*obj).overflow = HeapPtr32::NULL;
            (*obj).proto = HeapPtr32::NULL;
        }
        roots.vals.push(Value::from_object(p));
    }
    heap.collect_minor(&mut roots).unwrap();
    let credit_after_first = heap.pretenure_credit;
    assert!(credit_after_first > 0, "high-survival minor GC must grant pretenure_credit");

    // Pretenure a group directly in old-gen, then run a minor GC whose nursery holds only
    // short-lived garbage: pretenure_credit must be preserved (no oscillation to 0).
    let grp = heap.try_pretenure_group(4096).expect("pretenure group should succeed");
    unsafe {
        let s = heap.ptr_to_raw(grp) as *mut StringInlineCell;
        (*s).header = CellHeader::new(CellKind::StringInline, 0, 0, 4096 - 16);
        (*s).hash = 0;
        (*s).byte_len = 4096 - 16;
    }
    let junk = heap.alloc_gc(object_size(0), &mut roots).unwrap();
    unsafe {
        let obj = heap.ptr_to_raw(junk) as *mut ObjectCell;
        (*obj).header = CellHeader::new(CellKind::Object, 0, 0, 9);
        (*obj).overflow = HeapPtr32::NULL;
        (*obj).proto = HeapPtr32::NULL;
    }
    heap.collect_minor(&mut roots).unwrap();
    assert!(
        heap.pretenure_credit > 0,
        "minor GC after pretenuring must not wipe pretenure_credit"
    );

    // Major GC must reset pretenure_credit to 0 and report every distinct live shape
    // (deduping repeated shape 5 while still reporting shapes >= 1024).
    roots.shapes.clear();
    heap.collect_major(&mut roots).unwrap();
    assert_eq!(heap.pretenure_credit, 0, "major GC must clear pretenure_credit");
    assert!(roots.shapes.contains(&5));
    assert!(roots.shapes.contains(&700));
    assert!(roots.shapes.contains(&1500));
    assert_eq!(
        roots.shapes.iter().filter(|&&s| s == 5).count(),
        1,
        "shape 5 (< 1024) must be deduplicated in scan_major_cheney"
    );
}

#[test]
fn adaptive_nursery_grows_on_transient_workloads_and_resets_on_high_survival() {
    let mut heap = Heap::new_with_profile(128 * 1024 * 1024, false, GcProfile::Throughput).unwrap();
    heap.gc_stress = false;
    let mut roots = VecRoots(Vec::new());
    let init_cap = heap.nursery_end - heap.nursery_start;
    assert_eq!(init_cap, DEFAULT_NURSERY_BYTES);
    assert!(heap.old_a_start - heap.nursery_start > init_cap);

    // 3 near-empty minors (< NURSERY_GROWTH_MIN_PROMOTED) must keep default nursery size.
    for _ in 0..3 {
        heap.collect_minor(&mut roots).unwrap();
    }
    assert_eq!(heap.nursery_end - heap.nursery_start, init_cap);

    // 3 consecutive low-survival minor GCs that promote >= NURSERY_GROWTH_MIN_PROMOTED grow it.
    let keep_len = (gc::layout::NURSERY_GROWTH_MIN_PROMOTED as usize / 8) + 64;
    for _ in 0..3 {
        let p = heap
            .alloc_gc(crate::cell::double_array_size(keep_len as u32), &mut roots)
            .unwrap();
        unsafe {
            let da = heap.ptr_to_raw(p) as *mut crate::cell::DoubleArrayCell;
            (*da).header = CellHeader::new(CellKind::DoubleArray, 0, 0, keep_len as u32);
            (*da).len = keep_len as u32;
        }
        roots.0.push(Value::from_object(p));
        heap.collect_minor(&mut roots).unwrap();
        roots.0.clear();
    }
    let grown = heap.nursery_end - heap.nursery_start;
    assert_eq!(grown, init_cap * 2, "3 low-survival minors must double active nursery");

    // Major GC resets the active nursery limit back to DEFAULT_NURSERY_BYTES.
    heap.collect_major(&mut roots).unwrap();
    assert_eq!(heap.nursery_end - heap.nursery_start, DEFAULT_NURSERY_BYTES);
}

#[test]
fn parallel_major_gc_preserves_large_graph_shapes_externals_and_ephemerons() {
    struct ShapeRoots {
        vals: Vec<Value>,
        shapes: Vec<u32>,
    }
    impl RootVisitor for ShapeRoots {
        fn visit_native_cursors(&mut self, _f: &mut dyn FnMut(&mut HeapPtr32, &mut u32)) {}
        fn for_each_active_cursor_col(&self, _f: &mut dyn FnMut(HeapPtr32)) {}
        fn visit_roots(&mut self, v: &mut dyn SlotVisitor) {
            for val in &mut self.vals {
                v.visit_value(val);
            }
        }
        fn on_live_object_shape(&mut self, shape_id: u32) {
            self.shapes.push(shape_id);
        }
    }

    let mut heap = Heap::new_with_profile(64 * 1024 * 1024, false, GcProfile::Throughput).unwrap();
    heap.gc_stress = false;
    let mut roots = ShapeRoots { vals: Vec::new(), shapes: Vec::new() };

    // Allocate >9 MiB in old-gen so parallel major GC activates (>= 8 MiB from-space):
    // a binary tree of 4,095 ObjectCells, each pointing to a 2 KiB DoubleArray leaf +
    // a StringInline leaf, plus an external StringExternal and a WeakMap ephemeron.
    let n_nodes = 4095usize;
    let arr_ptr = heap.alloc_old_raw(sv_array_size(n_nodes as u32)).unwrap();
    unsafe {
        let a = heap.ptr_to_raw(arr_ptr) as *mut SmallValueArrayCell;
        (*a).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, n_nodes as u32);
        (*a).len = n_nodes as u32;
        (*a).pad = 0;
    }
    let mut node_ptrs = Vec::with_capacity(n_nodes);
    for i in 0..n_nodes {
        let obj = heap.alloc_old_raw(object_size(4)).unwrap();
        let da = heap.alloc_old_raw(double_array_size(256)).unwrap();
        let st = heap.alloc_old_raw(string_inline_size(16)).unwrap();
        unsafe {
            let d = heap.ptr_to_raw(da) as *mut DoubleArrayCell;
            (*d).header = CellHeader::new(CellKind::DoubleArray, 0, 0, 256);
            (*d).len = 256;
            (*d).pad = 0;
            *(heap.ptr_to_raw(da).add(16) as *mut f64) = i as f64;

            let s = heap.ptr_to_raw(st) as *mut StringInlineCell;
            (*s).header = CellHeader::new(CellKind::StringInline, 0, 0, 8);
            (*s).hash = i as u32;
            (*s).byte_len = 8;

            let shape = if i == 0 { 1501 } else if (i & 1) == 0 { 42 } else { 77 };
            let o = heap.ptr_to_raw(obj) as *mut ObjectCell;
            (*o).header = CellHeader::new(CellKind::Object, 0, 4, shape);
            (*o).overflow = HeapPtr32::NULL;
            (*o).proto = HeapPtr32::NULL;
            let slots = heap.ptr_to_raw(obj).add(16) as *mut SmallValue;
            *slots.add(0) = SmallValue::from_cell(da);
            *slots.add(1) = SmallValue::from_string(st);
            *slots.add(2) = SmallValue::NULL;
            *slots.add(3) = SmallValue::NULL;
        }
        node_ptrs.push(obj);
    }
    // Link nodes into a binary tree and also populate the root array.
    unsafe {
        let elems = heap.ptr_to_raw(arr_ptr).add(16) as *mut SmallValue;
        for i in 0..n_nodes {
            *elems.add(i) = SmallValue::from_cell(node_ptrs[i]);
            let slots = heap.ptr_to_raw(node_ptrs[i]).add(16) as *mut SmallValue;
            if 2 * i + 1 < n_nodes {
                *slots.add(2) = SmallValue::from_cell(node_ptrs[2 * i + 1]);
            }
            if 2 * i + 2 < n_nodes {
                *slots.add(3) = SmallValue::from_cell(node_ptrs[2 * i + 2]);
            }
        }
    }
    // External payload cell linked from node 0's overflow slot.
    let (ext_id, ept_handle) = heap
        .alloc_external(vec![0x5Au8; 20_000].into_boxed_slice(), EPT_KIND_STRING)
        .unwrap();
    let ext_cell = heap.alloc_old_raw(core::mem::size_of::<StringExternalCell>()).unwrap();
    unsafe {
        let sc = heap.ptr_to_raw(ext_cell) as *mut StringExternalCell;
        (*sc).header = CellHeader::new(CellKind::StringExternal, FLAG_EXTERNAL, 0, 20_000);
        (*sc).hash = 123;
        (*sc).ext_id = ext_id;
        (*sc).ept_handle = ept_handle;
        (*sc).ept_pad = 0;
        (*sc).byte_len = 20_000;
        (*sc).pad = 0;
    }
    // WeakMap keeping a live value via live key node_ptrs[10], plus a dead key entry.
    let dead_key = heap.alloc_old_raw(object_size(0)).unwrap();
    let live_val = heap.alloc_old_raw(object_size(0)).unwrap();
    unsafe {
        for (ptr, sh) in [(dead_key, 999u32), (live_val, 888u32)] {
            let o = heap.ptr_to_raw(ptr) as *mut ObjectCell;
            (*o).header = CellHeader::new(CellKind::Object, 0, 0, sh);
            (*o).overflow = HeapPtr32::NULL;
            (*o).proto = HeapPtr32::NULL;
        }
    }
    let wm_entries = heap.alloc_old_raw(sv_array_size(4)).unwrap();
    unsafe {
        let a = heap.ptr_to_raw(wm_entries) as *mut SmallValueArrayCell;
        (*a).header = CellHeader::new(CellKind::SmallValueArray, FLAG_WEAK_ENTRIES, 0, 4);
        (*a).len = 4;
        (*a).pad = 0;
        let s = heap.ptr_to_raw(wm_entries).add(16) as *mut SmallValue;
        *s.add(0) = SmallValue::from_cell(node_ptrs[10]);
        *s.add(1) = SmallValue::from_cell(live_val);
        *s.add(2) = SmallValue::from_cell(dead_key);
        *s.add(3) = SmallValue::from_smi(77).unwrap();
    }
    let wm = heap.alloc_old_raw(core::mem::size_of::<CollectionCell>()).unwrap();
    unsafe {
        let c = heap.ptr_to_raw(wm) as *mut CollectionCell;
        (*c).header = CellHeader::new(CellKind::WeakMap, 0, 1, 2);
        (*c).proto = HeapPtr32::NULL;
        (*c).entries = wm_entries;
        (*c).props = HeapPtr32::NULL;
        (*c).reserved = 0;
        (*c).hash_table = HeapPtr32::NULL;
        (*c).pad = 0;
    }

    roots.vals.push(Value::from_cell(node_ptrs[0]));
    roots.vals.push(Value::from_string(ext_cell));
    roots.vals.push(Value::from_cell(wm));

    // Run two consecutive major GCs (flipping old A <-> old B); debug_assertions also runs
    // `verify_post_major_heap()` which linearly walks every cell including LAB fillers!
    for _ in 0..2 {
        roots.shapes.clear();
        heap.collect_major(&mut roots).unwrap();
        assert!(roots.shapes.contains(&42));
        assert!(roots.shapes.contains(&77));
        assert!(roots.shapes.contains(&1501));
        assert!(roots.shapes.contains(&888), "ephemeron value must survive");
        assert!(!roots.shapes.contains(&999), "dead WeakMap key must be collected");
        assert_eq!(heap.external_bytes(), 20_000, "live external must survive parallel GC");
        // Verify root tree integrity and leaf double values.
        let root_obj = roots.vals[0].as_ptr().unwrap();
        let slots0 = unsafe { heap.ptr_to_raw(root_obj).add(16) as *const SmallValue };
        let child1 = unsafe { (*slots0.add(2)).as_ptr().unwrap() };
        let slots1 = unsafe { heap.ptr_to_raw(child1).add(16) as *const SmallValue };
        let da1 = unsafe { (*slots1.add(0)).as_ptr().unwrap() };
        let v1 = unsafe { *(heap.ptr_to_raw(da1).add(16) as *const f64) };
        assert_eq!(v1, 1.0);
    }
}

#[test]
fn pages_of_a_shrunk_nursery_stay_accounted_until_the_next_major() {
    let mut heap = Heap::new_with_profile(128 * 1024 * 1024, false, GcProfile::Throughput).unwrap();
    heap.gc_stress = false;
    let mut roots = VecRoots(Vec::new());
    heap.nursery_end = heap.old_a_start;
    let (used, cap) = (3 * DEFAULT_NURSERY_BYTES, (256 * 1024 - 16) / 8);
    while heap.nursery_ptr - heap.nursery_start < used {
        let p = heap.alloc_gc(crate::cell::double_array_size(cap), &mut roots).unwrap();
        unsafe {
            (heap.ptr_to_raw(p) as *mut crate::cell::DoubleArrayCell).write(crate::cell::DoubleArrayCell {
                header: CellHeader::new(CellKind::DoubleArray, 0, 0, cap),
                len: 0,
                pad: 0,
            });
        }
        roots.0.push(Value::from_cell(p));
    }
    heap.collect_minor(&mut roots).unwrap();
    assert_eq!(heap.nursery_end - heap.nursery_start, DEFAULT_NURSERY_BYTES);
    assert!(heap.nursery_dirty_bytes() >= used as usize);
}

#[test]
fn pretenured_groups_require_survival_and_respect_the_cap() {
    let mut heap = Heap::new_with_profile(8 * 1024 * 1024, false, GcProfile::Throughput).unwrap();
    heap.gc_stress = false;
    let mut roots = VecRoots(Vec::new());
    assert!(heap.try_pretenure_group(1024).is_none());
    let init = |heap: &Heap, ptr, bytes| unsafe {
        let p = heap.ptr_to_raw(ptr) as *mut DoubleArrayCell;
        p.write(DoubleArrayCell {
            header: CellHeader::new(CellKind::DoubleArray, 0, 0, (bytes - 16u32) / 8),
            len: 0,
            pad: 0,
        });
    };
    let half = (heap.nursery_end - heap.nursery_start) / 2;
    let p = heap.try_alloc_nursery(half as usize).unwrap();
    init(&heap, p, half);
    roots.0.push(Value::from_cell(p));
    heap.collect_minor(&mut roots).unwrap();
    let before = heap.charged_bytes();
    let limit = (heap.max_heap_bytes / 4) as u32;
    assert!(heap.try_pretenure_group(limit + 8).is_none());
    let charge = heap.max_heap_bytes - before - 512;
    heap.charge_aux(charge).unwrap();
    assert!(heap.try_pretenure_group(1024).is_none());
    heap.release_aux(charge);
    let group = heap.try_pretenure_group(1024).unwrap();
    assert!(!heap.is_nursery(group));
    init(&heap, group, 1024);
    roots.0.push(Value::from_cell(group));
    assert_eq!(heap.charged_bytes(), before + 1024);
    // An exhausted credit renews three times without a new nursery sample, then stops.
    for _ in 0..3 {
        heap.pretenure_credit = 0;
        let g = heap.try_pretenure_group(1024).unwrap();
        init(&heap, g, 1024);
    }
    heap.pretenure_credit = 0;
    assert!(heap.try_pretenure_group(1024).is_none());
    heap.collect_major(&mut roots).unwrap();
    assert!(heap.try_pretenure_group(1024).is_none());
}

#[test]
fn busy_majors_keep_the_retired_semi_space_until_majors_slow_down() {
    let mut heap = Heap::new_with_profile(8 * 1024 * 1024, false, GcProfile::Throughput).unwrap();
    heap.retire_old_space(heap.old_b_start, 4096);
    assert_eq!(heap.retained_old, None);
    heap.retire_old_space(heap.old_a_start, 4096);
    assert_eq!(heap.retained_old, Some((heap.old_a_start, 4096)));
    heap.release_retained_old();
    assert!(heap.retained_old.is_some());
    heap.last_major_end = Some(std::time::Instant::now() - gc::layout::RETAIN_OLD_WINDOW);
    heap.release_retained_old();
    assert_eq!(heap.retained_old, None);

    // The survivors of the next major fill only a part of the space retained before.
    let (a, b) = (heap.old_a_start, heap.old_b_start);
    heap.last_major_end = Some(std::time::Instant::now());
    heap.retire_old_space(a, 65536);
    heap.old_ptr = a + 4096;
    heap.retire_old_space(b, 4096);
    assert_eq!((heap.retained_old, heap.old_tail), (Some((b, 4096)), a + 65536));
    heap.old_ptr = b + 4096;
    heap.retire_old_space(a, 8192);
    assert_eq!((heap.retained_old, heap.old_tail), (Some((a, 65536)), b + 4096));
    heap.last_major_end = Some(std::time::Instant::now() - gc::layout::RETAIN_OLD_WINDOW);
    heap.release_retained_old();
    assert_eq!((heap.retained_old, heap.old_tail), (None, 0));
}
