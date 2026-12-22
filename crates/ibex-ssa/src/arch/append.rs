//! @ref LLP 0032.003#2.3 — resolve the live method for a verified array walk.
use crate::snapshot::{IcHint, classify_live_pic};
use ibex_heap::{CellHeader, CellKind};
#[cfg(target_arch = "x86_64")]
pub(crate) use ibex_vm::modules_rt::append::{MethodLoop, unit_step};
pub(crate) use ibex_vm::modules_rt::append::{Step, accumulator, select};
use ibex_vm::vm::Vm;

pub(crate) fn method_id(vm: &Vm, module: u32, id: u32, recv: u8, ic: u8) -> Option<u32> {
    let pic = vm
        .modules
        .get(module as usize)?
        .ics_storage
        .get(id as usize)?
        .get(ic as usize)?;
    let IcHint::MonoOwnInline { shape_id, slot } = classify_live_pic(
        vm,
        pic,
        vm.shapes.proto_epoch & 0x00ff_ffff,
        vm.shapes.proto_mutation_epoch,
    )?
    else {
        return None;
    };
    let fp = crate::snapshot::compiling_frame(vm, module, id)?;
    if vm.active_module != module || u32::from(recv) >= fp.argc || u16::from(recv) >= fp.num_regs {
        return None;
    }
    let base = (fp.regs as usize).checked_sub(vm.roots.reg_stack.as_ptr() as usize)? / 8;
    let receiver = *vm.roots.reg_stack.get(base + usize::from(recv))?;
    let ptr = receiver.as_ptr().filter(|_| receiver.is_object())?;
    // SAFETY: this live argument is rooted throughout compilation on the mutator.
    let header = unsafe { &*vm.heap.ptr_to_raw(ptr).cast::<CellHeader>() };
    if header.kind() != Some(CellKind::Object) || header.extra != shape_id || slot >= header.aux() {
        return None;
    }
    let method = ibex_vm::object::read_own_slot(vm, ptr, u32::from(slot));
    Some(super::leaf::closure(vm, module, method)?.header.extra)
}

#[cfg(all(test, target_arch = "aarch64", target_os = "macos"))]
#[test]
fn append_resumes_before_changed_method_and_non_string_input() {
    // Cross a sampling boundary in one walk. A conversion can replace
    // the method, so the following iteration must reload it. The final
    // calls also exercise retirement with and without stress collection.
    let src = r#"
        function emit(dst, items) {
            let i = 0;
            for (; i < items.length - 1; ++i) dst.add(items[i]);
            dst.add(items[i]);
            return i;
        }
        function writer() {
            let text = "";
            return {
                add(x) { if (x !== null) text += x; return true; },
                get() { return text; }
            };
        }
        const w = writer();
        const pieces = new Array(17003).fill("a");
        pieces[16000] = "春";
        pieces[16600] = null;
        delete pieces[16601];
        pieces[16990] = { toString() {
            print(w.get().length);
            w.add = x => print("new", x);
            return "!";
        }};
        print(emit(w, pieces), w.get().length, w.get().slice(-410));
    "#;
    let enabled = [
        "IBEX_JIT_NO_APPEND",
        "IBEX_JIT_NO_REGIONS",
        "IBEX_JIT_NO_BASELINE",
    ]
    .iter()
    .all(|key| std::env::var_os(key).is_none());
    super::region_tests::compare_refill(src, enabled.then_some(true), 2, 16_399);
}
