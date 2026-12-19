//! String conversion of doubles in AOT code, through the native fast path.
use super::*;

pub(super) fn try_string_number(vm: &mut Vm, n: f64) -> Option<Value> {
    let mut out = Value::UNDEFINED.raw();
    let arg = Value::from_f64(n).raw();
    // SAFETY: the single argument and result are live through this non-collecting call.
    let hit = unsafe {
        ibex_try_call_native_fast(
            vm.state.as_ptr(),
            vm.state.cage_base,
            crate::builtin_ids::BuiltinId::StringCtor as u32,
            Value::UNDEFINED.raw(),
            &arg,
            1,
            &mut out,
        )
    };
    (hit != 0).then_some(Value(out))
}

#[test]
fn aot_decimal_checks_space_and_preserves_weak_offsets_on_retry() {
    let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
    let fraction = 1.0 / 3.0;
    assert_eq!(try_string_number(&mut vm, fraction), None);
    vm.state.aot_depth = 1;
    let base = vm.state.nursery_ptr;
    let end = vm.state.nursery_end;
    vm.state.concat_keys = [1, 2];
    vm.state.gc_stress = 1;
    assert_eq!(try_string_number(&mut vm, fraction), None);
    vm.state.gc_stress = 0;
    vm.state.str_append_ext_id = 0;
    assert_eq!(try_string_number(&mut vm, fraction), None);
    vm.state.str_append_ext_id = u32::MAX;
    let full = 1e-6_f64.next_up();
    assert_eq!(try_string_number(&mut vm, -full), None);
    vm.state.nursery_end = base + 39;
    assert_eq!(try_string_number(&mut vm, full), None);
    assert_eq!(vm.state.nursery_ptr, base);
    assert_eq!(vm.state.concat_keys, [1, 2]);
    vm.state.nursery_end = base + 40;
    let v = try_string_number(&mut vm, full).unwrap();
    assert_eq!(vm.state.concat_keys, [0; 2]);
    assert_eq!(vm.state.nursery_ptr, base + 40);
    vm.state.nursery_end = end;
    assert_eq!(vm.format_value(v), crate::string::js_f64_to_string(full));
    for n in [fraction, -fraction, 1e-9, 1e21, f64::MAX, f64::MIN_POSITIVE] {
        let v = try_string_number(&mut vm, n).unwrap();
        assert_eq!(vm.format_value(v), crate::string::js_f64_to_string(n));
    }
    vm.state.aot_depth = 0;
    let mut small = Vm::new(crate::VmConfig {
        max_heap_bytes: 32 * 1024 * 1024,
        ..Default::default()
    }).unwrap();
    small.state.aot_depth = 1;
    assert_eq!(try_string_number(&mut small, fraction), None);
}
