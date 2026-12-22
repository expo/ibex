use super::*;
use ibex_bc::{Emitter, FUNC_FLAG_NEEDS_ARGC, FuncBuild, ModuleBuilder, Opcode};

// @ref LLP 0005.006#2-liveness-filtered-safepoint-spills-in-ibex-aot — rest reads the
// current frame even when the destination overlaps an extra argument.
#[test]
fn rest_reads_the_updated_argument_window() {
    let mut mb = ModuleBuilder::new();
    let main = mb.intern_string("main");
    let rest = mb.intern_string("rest");
    let fraction = mb.add_const_f64(1.0 / 3.0);
    let mut caller = Emitter::new();
    for case in 0..3 {
        let mut callee = Emitter::new();
        if case == 2 {
            // The first rest reads false. A backedge reaches pc 0 again with true in r1.
            callee.emit_u8_u8(Opcode::NewRestArray, 2, 1);
            let (done, patch) = callee.emit_jcond1(Opcode::JTrue, 1);
            callee.emit_u8(Opcode::LoadTrue, 1);
            let (back, offset) = callee.emit_jmp(Opcode::Jmp);
            callee.patch_i16(back, offset, 0);
            callee.patch_i16(done, patch, callee.pos());
            callee.emit_u8_u8_u8(Opcode::GetByIdx, 0, 2, 0);
        } else {
            // A boolean packs directly. A non-inline double needs the allocating fallback.
            if case == 0 {
                callee.emit_u8(Opcode::LoadTrue, 1);
            } else {
                callee.emit_u8_u16(Opcode::LoadConstF64, 1, fraction);
            }
            callee.emit_u8_u8(Opcode::NewRestArray, 1, 1);
            callee.emit_u8_u8_u8(Opcode::GetByIdx, 0, 1, 0);
        }
        callee.emit_u8(Opcode::Ret, 0);
        let fid = mb.add_function(FuncBuild {
            name_str: rest,
            num_regs: 3,
            num_params: 1,
            num_ics: 0,
            num_upvalues: 0,
            flags: FUNC_FLAG_NEEDS_ARGC,
            code: callee.finish(),
            handlers: vec![],
        });
        let [lo, hi] = fid.to_le_bytes();
        caller.emit_raw(&[Opcode::NewClosure as u8, 0, lo, hi, 0]);
        caller.emit_u8(Opcode::LoadFalse, 1);
        caller.emit_raw(&[Opcode::Call2 as u8, 2, 0, 1, 1]);
        if case == 1 {
            caller.emit_u8_u16(Opcode::LoadConstF64, 1, fraction);
        } else {
            caller.emit_u8(Opcode::LoadTrue, 1);
        }
        let (ok, patch) = caller.emit_jcond2(Opcode::JStrictEq, 1, 2);
        caller.emit_u8(Opcode::Throw, 2);
        caller.patch_i16(ok, patch, caller.pos());
    }
    caller.emit0(Opcode::RetUndef);
    let entry = mb.add_function(FuncBuild {
        name_str: main,
        num_regs: 3,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: caller.finish(),
        handlers: vec![],
    });
    mb.set_entry(u32::from(entry));
    let ibc = mb.finish();
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c.contains("ibex_try_new_rest_array_fast(vm, cage, fp, 1u"));
    check_stepped(&ibc, "rest-window", true);
}

// @ref LLP 0004#rest-forwarding — a proved callee can still have different captures
// or custom call properties. Always read the array again after a callback.
#[test]
fn rest_forwarding_rechecks_live_targets_and_the_index() {
    let ibc = compile_js(r#"
        function wrap(key, select) {
            return (flag, x, ...args) => (flag | 1) && x == null
                ? undefined : (select.call(x) ?? x[key]).apply(x, args);
        }
        function pick(fn) {
            return function () {
                if (Array.isArray(this) || typeof this === "string") return fn;
            };
        }
        function item(i) { return this[i < 0 ? this.length + i : i]; }
        const select = pick(item), read = wrap("at", select);
        const a = ["first", { n: 1 }];
        const path = { stack: a, get node() { return read(0, this.stack, -1); } };
        let sum = 0;
        for (let i = 0; i < 25; ++i) sum += path.node.n;
        function visit(alias, cb) { alias[1] = { n: 3 }; cb(); }
        visit(a, () => sum += path.node.n);
        const other = wrap("at", pick(function () { return 8; }));
        print(sum, other(0, a, 0), read(0, a, -2));
        function pickFrom(box) {
            return function () {
                if (Array.isArray(this) || typeof this === "string") return box[0];
            };
        }
        const box = [item], indirect = wrap("at", pickFrom(box));
        for (let i = 0; i < 25; ++i) sum += indirect(0, a, -1).n;
        box[0] = () => 17;
        print(sum, indirect(0, a, -1));
        Object.defineProperty(box, "0", { get() { return () => 21; } });
        print(indirect(0, a, -1));
        item.apply = (x, args) => args[0] + 10;
        print(read(0, a, -1));
        Object.defineProperty(select, "call", { get() { throw 42; } });
        try { read(0, a, -1); } catch (e) { print(e); }
    "#);
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c.contains("ibex_aot_rest_index(vm, fp, &item)"));
    check_stepped(&ibc, "rest-forward", true);
}
