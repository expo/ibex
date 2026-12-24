//! @ref LLP 0037.000#12 — verify the exact value flow before skipping a method frame.
use ibex_bc::FunctionMeta;
use ibex_bc::decode::{DecodedInst, DecodedOp::*, decode_all};

// Each matched cache belongs to a single instruction. No caller or
// receiver identity is recorded.
use crate::abi::aot_kind::{
    ARRAY_RETURN, INDEXED, MEMO_READ, READ_ADVANCE, RELATIVE_GETTER, RELATIVE_INDEX,
    REST_APPLY, STORE_CAPTURE, WRITE_ADVANCE,
};

pub(super) fn classify(f: &FunctionMeta, code: &[u8]) -> Option<(u8, u32)> {
    let allowed = ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE;
    if f.num_params == 2
        && f.num_ics == 2
        && code.len() <= 80
        && f.flags & !(allowed | ibex_bc::FUNC_FLAG_NEEDS_ARGC) == 0
        && code.first() == Some(&(ibex_bc::Opcode::NewRestArray as u8))
    {
        return rest_apply(&decode_all(code).ok()?).map(|data| (REST_APPLY, data));
    }
    if f.flags & !allowed != 0
        || !matches!((f.num_params, f.num_ics), (0, 1 | 2 | 4 | 5) | (1, 0 | 6))
        || !(14..=56).contains(&code.len())
    {
        return None;
    }
    let ins = decode_all(code).ok()?;
    match ins.as_slice() {
        _ if f.num_ics == 0 && relative_index(&ins) => Some((RELATIVE_INDEX, 0)),
        _ if f.num_ics == 1 && ins.len() == 8 => relative_getter(&ins).map(|data| (RELATIVE_GETTER, data)),
        [load, field, index, read, ret] if f.num_ics == 2 => {
            let LoadThis(this) = load.op else { return None };
            let GetById { dst: array, obj, ic: 0, .. } = field.op else {
                return None;
            };
            let GetById { dst: key, obj: from, ic: 1, .. } = index.op else {
                return None;
            };
            let GetByVal { dst, obj: base, key: i } = read.op else {
                return None;
            };
            (this == obj
                && this == from
                && array != this
                && array != key
                && base == array
                && i == key
                && matches!(ret.op, Ret(r) if r == dst))
            .then_some((INDEXED, 0))
        }
        [capture, load, cell, store, ret] if f.num_ics == 1 => {
            let GetUpval { dst: up, idx } = capture.op else {
                return None;
            };
            let LoadThis(this) = load.op else { return None };
            let LoadCell { dst, cell } = cell.op else {
                return None;
            };
            (this != up
                && this != dst
                && cell == up
                && matches!(store.op, PutById { obj, val, ic: 0, .. } if obj == this && val == dst)
                && matches!(ret.op, RetUndef))
            .then_some((STORE_CAPTURE, u32::from(idx)))
        }
        _ if f.num_ics == 2 && ibex_bc::decode::distinct_inline_caches(code, &ins) => {
            array_return(&ins).map(|data| (ARRAY_RETURN, data))
        }
        _ if f.num_ics == 4 => memo_read(&ins).map(|idx| (MEMO_READ, idx)),
        _ if f.num_ics == 5 => advance(&ins, false).map(|step| (READ_ADVANCE, step)),
        _ if f.num_ics == 6 => advance(&ins, true).map(|step| (WRITE_ADVANCE, step)),
        _ => None,
    }
}

// @ref LLP 0037.000#16 — only defer a reader that appears to initialize
// a selector's captured slot. This is a cost prediction. The VM still
// resolves all four callees independently on each execution.
pub fn forwarded_indices(view: &ibex_bc::ModuleView<'_>) -> Vec<u32> {
    let (mut getter, mut wrapper) = (false, false);
    let mut selectors = Vec::new();
    let mut readers = Vec::new();
    for id in 0..view.header.num_functions {
        let Some(f) = view.function_meta(id) else { continue };
        if f.exc_count != 0 || !matches!((f.num_params, f.num_ics), (0, 1 | 2) | (1, 0) | (2, 2)) {
            continue;
        }
        let Some(code) = view.function_code(&f) else { continue };
        match classify(&f, code) {
            Some((RELATIVE_GETTER, _)) => getter = true,
            Some((REST_APPLY, _)) => wrapper = true,
            Some((ARRAY_RETURN, 0)) => selectors.push(id),
            Some((RELATIVE_INDEX, _)) => readers.push(id),
            _ => {}
        }
    }
    if !getter || !wrapper || selectors.is_empty() || readers.is_empty() {
        return Vec::new();
    }
    let mut targets = std::collections::BTreeSet::new();
    for owner in 0..view.header.num_functions {
        let Some(code) = view.function_meta(owner).and_then(|m| view.function_code(&m)) else { continue };
        if !code.contains(&(ibex_bc::Opcode::NewClosure1 as u8))
            && !code.contains(&(ibex_bc::Opcode::NewClosure1_8 as u8)) {
            continue;
        }
        let Ok(ins) = decode_all(code) else { continue };
        // A binding may be local or live in a nested array of module cells.
        // Match the same container path in the same enclosing function.
        let mut slots = std::collections::BTreeMap::new();
        for (i, inst) in ins.iter().enumerate() {
            match inst.op {
                NewClosure { dst, fn_id, nuv: 0 } if readers.binary_search(&u32::from(fn_id)).is_ok() => {
                    let tail = &ins[i+1..];
                    let n = tail.iter().take_while(|op|
                        matches!(op.op, GetByIdx { .. } | NewArray { .. })).count();
                    let array = match tail.get(n).map(|op| &op.op) {
                        Some(PutByIdx { obj, val, idx: 0 }) if *val == dst => *obj,
                        Some(ArrayPush { arr, val }) if *val == dst => *arr,
                        _ => continue,
                    };
                    slots.insert(container_path(&tail[..n], array), u32::from(fn_id));
                }
                NewClosure1 { fn_id, uv, .. } if selectors.binary_search(&u32::from(fn_id)).is_ok() => {
                    if let Some(&reader) = slots.get(&container_path(&ins[..i], uv)) {
                        targets.insert(reader);
                    }
                }
                _ => {}
            }
        }
    }
    targets.into_iter().collect()
}

fn container_path(prefix: &[DecodedInst], mut reg: u8) -> (u8, Vec<u16>) {
    let mut path = Vec::new();
    for op in prefix.iter().rev() {
        let GetByIdx { dst, obj, idx } = op.op else { break };
        if dst != reg { break }
        path.push(idx);
        reg = obj;
    }
    (reg, path)
}

// return this[i < 0 ? this.length + i : i]
fn relative_index(ins: &[DecodedInst]) -> bool {
    let [
        first,
        second,
        zero,
        test,
        nonneg,
        length,
        add,
        done,
        copy,
        read,
        ret,
    ] = ins
    else {
        return false;
    };
    let (LoadThis(a), LoadThis(b), LoadZero(z)) = (&first.op, &second.op, &zero.op) else {
        return false;
    };
    let GetLength { dst: len, obj } = length.op else {
        return false;
    };
    let Add { dst: i, a: l, b: 0 } = add.op else {
        return false;
    };
    let GetByVal {
        dst,
        obj: base,
        key,
    } = read.op
    else {
        return false;
    };
    ![*a, *b, *z, len, i].contains(&0)
        && z != a
        && z != b
        && len != *b
        && i != *b
        && test.op
            == (JLess {
                a: 0,
                b: *z,
                target: length.pc,
            })
        && nonneg.op == (Jmp { target: copy.pc })
        && (obj, l) == (*a, len)
        && done.op == (Jmp { target: read.pc })
        && copy.op == (Mov { dst: i, src: 0 })
        && (base, key) == (*b, i)
        && ret.op == Ret(dst)
}

// return captured(0, this.field, offset)
fn relative_getter(ins: &[DecodedInst]) -> Option<u32> {
    let [up, load, zero, this, field, offset, call, ret] = ins else {
        return None;
    };
    let GetUpval { dst: capture, idx } = up.op else {
        return None;
    };
    let LoadCell { dst: f, cell } = load.op else {
        return None;
    };
    let LoadZero(z) = zero.op else { return None };
    let LoadThis(base) = this.op else { return None };
    let GetById {
        dst: array,
        obj,
        ic: 0,
        ..
    } = field.op
    else {
        return None;
    };
    let LoadI8 { dst: i, imm } = offset.op else {
        return None;
    };
    let Call3 {
        dst,
        callee,
        a0,
        a1,
        a2,
    } = call.op
    else {
        return None;
    };
    (capture == cell
        && f != z
        && ![f, z].contains(&base)
        && obj == base
        && ![f, z].contains(&array)
        && ![f, z, array].contains(&i)
        && (callee, a0, a1, a2) == (f, z, array, i)
        && ret.op == Ret(dst))
    .then_some(u32::from(idx) | (u32::from(imm as u8) << 8))
}

// Follow the two forward branches taken for a non-null receiver and a
// non-null selected target. Only the apply intrinsic observes the rest array.
fn rest_apply(ins: &[DecodedInst]) -> Option<u32> {
    let [rest, captures, copy, one, or, test, present, undef, exit, call, found, fallback, apply, ret] = ins
    else {
        return None;
    };
    let NewRestArray { dst: list, start: 2 } = rest.op else {
        return None;
    };
    let GetUpvals { dst: base, start, count: 2 } = captures.op else {
        return None;
    };
    let Mov { dst: args, src } = copy.op else {
        return None;
    };
    let LoadI8 { dst: literal, imm: 1 } = one.op else {
        return None;
    };
    let BitOr { dst: cond, a: 0, b } = or.op else {
        return None;
    };
    let CallProp1 { dst: target, obj, a0: 1, ic: 0, .. } = call.op else {
        return None;
    };
    let CallProp2 { dst, obj: callee, a0: 1, a1, ic: 1, .. } = apply.op else {
        return None;
    };
    let selector = base.checked_add(1)?;
    if list < 2
        || base < 2
        || [base, selector].contains(&list)
        || src != list
        || args < 2
        || args == selector
        || literal == 0
        || [1, selector, args].contains(&literal)
        || [1, selector, args].contains(&cond)
        || b != literal
        || obj != selector
        || [1, args].contains(&target)
        || callee != target
        || a1 != args
        || !matches!(test.op, JFalse { cond: r, target } if r == cond && target == call.pc)
        || !matches!(present.op, JNotNullish { cond: 1, target } if target == call.pc)
        || !matches!(undef.op, LoadUndef(_))
        || exit.op != (Jmp { target: ret.pc })
        || !matches!(found.op, JNotNullish { cond, target: pc } if cond == target && pc == apply.pc)
        || !matches!(fallback.op, GetByVal { .. })
        || ret.op != Ret(dst)
    {
        return None;
    }
    Some((apply.pc as u32) << 8 | u32::from(start.checked_add(1)?))
}

// A positive test on this jumps to a return from a captured array.
// Ignore the negative arm. It is never skipped for a non-array receiver.
fn array_return(ins: &[DecodedInst]) -> Option<u32> {
    let [load, capture, global, member, call, test, tail @ ..] = ins else {
        return None;
    };
    let LoadThis(this) = load.op else { return None };
    let GetUpval { dst: saved, idx } = capture.op else {
        return None;
    };
    let GetGlobalById { dst: owner, ic: 0, .. } = global.op else {
        return None;
    };
    let GetById { dst: get, obj, ic: 1, .. } = member.op else {
        return None;
    };
    let CallThis1 { dst, callee, this_r, a0 } = call.op else {
        return None;
    };
    let JTrue { cond, target } = test.op else {
        return None;
    };
    let pos = tail.iter().position(|di| di.pc == target)?;
    let GetByIdx { dst: value, obj: array, idx: index } = tail[pos].op else {
        return None;
    };
    (![saved, owner, get].contains(&this)
        && ![owner, get, dst].contains(&saved)
        && owner != get
        && (obj, callee, this_r, a0, cond) == (owner, get, owner, this, dst)
        && array == saved
        && tail.get(pos + 1)?.op == Ret(value))
    .then_some(u32::from(idx) | (u32::from(index) << 8))
}

// if (this.field === sentinel) this.field = this.read(); return this.field
fn memo_read(ins: &[DecodedInst]) -> Option<u32> {
    let [load, capture, field, cell, check, call, store, again, ret] = ins else {
        return None;
    };
    let LoadThis(this) = load.op else { return None };
    let GetUpval { dst: up, idx } = capture.op else {
        return None;
    };
    let GetById { dst: value, obj, atom, ic: 0 } = field.op else {
        return None;
    };
    let LoadCell { dst: token, cell } = cell.op else {
        return None;
    };
    let CallProp0 { dst, obj: base, ic: 1, .. } = call.op else {
        return None;
    };
    let PutById { obj: target, val, atom: key, ic: 2 } = store.op else {
        return None;
    };
    let GetById { dst: result, obj: from, atom: read, ic: 3 } = again.op else {
        return None;
    };
    (![up, value, token, dst].contains(&this)
        && up != value
        && value != token
        && up == cell
        && [obj, base, target, from].iter().all(|&r| r == this)
        && atom == key
        && atom == read
        && val == dst
        && matches!(check.op, JStrictNeq { a, b, target } if (a, b, target) == (value, token, again.pc))
        && matches!(ret.op, Ret(r) if r == result))
    .then_some(u32::from(idx))
}

// A write first calls a capacity guard with a constant, then passes
// parameter zero to the setter. A read returns the native call result.
fn advance(ins: &[DecodedInst], write: bool) -> Option<u32> {
    let [load, rest @ ..] = ins else { return None };
    let LoadThis(this) = load.op else { return None };
    let (rest, needed) = if write {
        let [lit, check, tail @ ..] = rest else {
            return None;
        };
        let LoadI8 { dst: size, imm } = lit.op else {
            return None;
        };
        let CallProp1 { dst, obj, a0, ic: 0, .. } = check.op else {
            return None;
        };
        if this == 0
            || [this, 0].contains(&size)
            || [this, 0].contains(&dst)
            || a0 != size
            || obj != this
            || imm <= 0
        {
            return None;
        }
        (tail, Some(imm as u32))
    } else {
        (rest, None)
    };
    let [field, method, position, call, again, arithmetic @ .., store, ret] = rest else {
        return None;
    };
    let GetById { dst: view, obj, ic: i, .. } = field.op else {
        return None;
    };
    let GetById { dst: get, obj: from, ic: j, .. } = method.op else {
        return None;
    };
    let GetById { dst: offset, obj: base, atom, ic: k } = position.op else {
        return None;
    };
    let GetById { dst: old, obj: source, atom: key, ic: l } = again.op else {
        return None;
    };
    let PutById { obj: target, val, atom: out, ic: m } = store.op else {
        return None;
    };
    if [i, j, k, l, m] != (if write { [1, 2, 3, 4, 5] } else { [0, 1, 2, 3, 4] })
        || [obj, base, source, target].iter().any(|&r| r != this)
        || [view, get, offset, old, val].contains(&this)
        || view == get
        || view == offset
        || get == offset
        || from != view
        || atom != key
        || atom != out
    {
        return None;
    }
    let live = match call.op {
        CallThis1 { dst, callee, this_r, a0 }
            if !write
                && (callee, this_r, a0) == (get, view, offset)
                && ![this, old, val].contains(&dst)
                && ret.op == Ret(dst) =>
        {
            dst
        }
        CallThis2 { dst, callee, this_r, a0, a1: 0 }
            if write
                && (callee, this_r, a0) == (get, view, offset)
                && ![view, get, offset].contains(&0)
                && dst != this
                && ret.op == RetUndef =>
        {
            this
        }
        _ => return None,
    };
    let step = match arithmetic {
        [inc] if matches!(inc.op, IncDec { dst, old: r, delta: 1 } if dst == val && r == old) => 1,
        [constant, add] => {
            let LoadI8 { dst, imm } = constant.op else {
                return None;
            };
            (imm > 0
                && ![this, live, old].contains(&dst)
                && matches!(add.op, Add { dst: d, a, b } if (d,a,b) == (val,old,dst)))
            .then_some(imm as u32)?
        }
        _ => return None,
    };
    needed.is_none_or(|n| n == step).then_some(step)
}

#[cfg(all(test, not(feature = "jit"), target_arch = "aarch64", target_vendor = "apple"))]
mod tests {
    use super::*;
    use crate::{RunOutcome, Vm, VmConfig};

    const SOURCE: &str = r#"
        function test() {
            let token = -1, reads = 0;
            class Cursor {
                constructor() {
                    this.pos = 0;
                    this.view = new DataView(new ArrayBuffer(12), 2, 8);
                    this.cached = token;
                    this.values = [{x: 3}, {x: 8}];
                    this.index = 1;
                }
                get length() { return this.index + 1; }
                top() { return this.values[this.index]; }
                reset() { this.cached = token; }
                read() { const b = this.view.getUint8(this.pos); this.pos++; return b; }
                wide() { const b = this.view.getUint16(this.pos); this.pos += 2; return b; }
                peek() {
                    if (this.cached === token) this.cached = this.read();
                    return this.cached;
                }
                check(n) {
                    const end = this.pos + n;
                    if (this.view.byteLength < end) this.grow(end);
                }
                grow(end) { ++reads; this.pos = 0; }
                write(x) { this.check(1); this.view.setUint8(this.pos, x); this.pos++; }
            }
            const c = new Cursor();
            for (let i = 0; i < 25; ++i) {
                c.pos = 0; c.write(97); c.write(98);
                c.pos = 0; c.reset();
                if (c.peek() !== 97 || c.peek() !== 97 || c.pos !== 1 || c.read() !== 98) throw 1;
                c.pos = 0;
                if (c.wide() !== 24930 || c.pos !== 2) throw 2;
                if (c.length !== 2 || c.top().x !== 8) throw 3;
            }
            c.index = 0; if (c.top().x !== 3) throw 4;
            delete c.values[0];
            Object.defineProperty(c.values, "0", {get() { ++reads; return 21; }});
            if (c.top() !== 21 || reads !== 1) throw 5;
            c.index = {valueOf() { ++reads; return 5; }};
            if (c.length !== 6 || reads !== 2) throw 6;
            token = -7; c.reset(); c.pos = 8;
            try { c.peek(); throw 7; } catch (e) { if (!(e instanceof RangeError)) throw e; }
            if (c.pos !== 8 || c.cached !== -7) throw 8;
            c.write(96);
            if (c.pos !== 1 || c.view.getUint8(0) !== 96 || reads !== 3) throw 9;
            c.write({valueOf() { ++reads; c.pos = 3; return 25; }});
            if (c.view.getUint8(1) !== 25 || c.pos !== 4 || reads !== 4) throw 10;
            const old = DataView.prototype.getUint8;
            DataView.prototype.getUint8 = function(n) { ++reads; c.pos = 5; return n + 1; };
            if (c.peek() !== 5 || c.pos !== 6 || reads !== 5) throw 11;
            DataView.prototype.getUint8 = old;
            Cursor.prototype.read = function() { ++reads; return 55; };
            c.reset();
            if (c.peek() !== 55 || reads !== 6) throw 12;
            Object.defineProperty(c, "cached", {set(v) { if (v !== token) throw 13; ++reads; }});
            c.reset();
            return reads;
        }
        globalThis.answer = test();
    "#;

    fn fixture(step: u64, source: &str) -> Vm {
        // Match the CLI's standalone scripts. Shared page scripts resolve
        // global names via a builtin and must stay on ordinary dispatch.
        let opts = ibex_compile::CompileOptions { is_script: true, ..Default::default() };
        let code = ibex_compile::compile_source(source, &opts).unwrap();
        let mut vm = Vm::new(VmConfig { lockdown: false, fuel_budget: step, ..VmConfig::default() }).unwrap();
        vm.load_module(code).unwrap();
        vm.verify_all_modules().unwrap();
        vm
    }

    const FORWARD: &str = r#"
        function probe() {
            "use strict";
            let calls = 0;
            const choices = [function(i) { if (i === 8) throw 12; return this[i]; }];
            function select() {
                if (Array.isArray(this) || typeof this === "string") return choices[0];
            }
            const wrap = (key, choose) => (flag, value, ...args) =>
                flag | 1 && value == null ? undefined : (choose.call(value) ?? value[key]).apply(value, args);
            const fn = wrap("at", select);
            const xs = [3, 7, 9];
            for (let i = 0; i < 40; ++i) {
                if (fn(0, xs, 1) !== 7 || select.call(xs) !== choices[0]) throw 1;
            }
            try { fn(0, xs, 8); throw 2; } catch (e) { if (e !== 12) throw e; }
            if (fn(0, null, 0) !== undefined) throw 3;
            const old = Array.isArray;
            Array.isArray = function() { ++calls; return false; };
            if (select.call(xs) !== undefined || calls !== 1) throw 4;
            if (fn(0, xs, 0) !== 3 || calls !== 2) throw 9;
            Array.isArray = old;
            choices[0].apply = function(obj, args) { ++calls; return args[0] + obj.length; };
            if (fn(0, xs, 2) !== 5 || calls !== 3) throw 5;
            choices[0] = function(i) { return this[i] + 1; };
            if (fn(0, xs, 2) !== 10) throw 6;
            const picked = choices[0];
            delete choices[0];
            const parent = Object.create(Array.prototype);
            Object.defineProperty(parent, "0", {get() { ++calls; return picked; }});
            Object.setPrototypeOf(choices, parent);
            if (fn(0, xs, 1) !== 8 || calls !== 4) throw 7;
            select.call = function() { ++calls; return function() { return 45; }; };
            if (fn(0, xs, 2) !== 45) throw 8;
            return calls;
        }
        globalThis.answer = probe();
    "#;

    const RELATIVE: &str = r#"
        function probe() {
            "use strict";
            let calls = 0;
            function read(i) { return this[i < 0 ? this.length + i : i]; }
            const choices = [read];
            function choose() {
                if (Array.isArray(this) || typeof this === "string") return choices[0];
            }
            const wrap = (key, select) => (flag, value, ...args) =>
                flag | 1 && value == null ? undefined : (select.call(value) ?? value[key]).apply(value, args);
            let fn = wrap("at", choose);
            class Cursor { get item() { return fn(0, this.values, -1); } }
            const c = new Cursor();
            const xs = c.values = [3, 7, 9];
            for (let k = 0; k < 32; ++k) {
                if (c.item !== 9 || fn(0, xs, -2) !== 7 || fn(0, xs, 0) !== 3) throw 1;
            }
            xs["-1"] = 11;
            if (fn(0, xs, -4) !== 11) throw 2;
            xs["2.5"] = 16;
            if (fn(0, xs, -0.5) !== 16) throw 3;
            if (fn(0, xs, {valueOf() { ++calls; return 1; }, toString() { ++calls; return "0"; }}) !== 3 || calls !== 2) throw 4;
            const old = Array.isArray;
            Array.isArray = function() { ++calls; return false; };
            if (c.item !== 9 || calls !== 3) throw 5;
            Array.isArray = old;
            read.apply = function() { ++calls; return 29; };
            if (c.item !== 29 || calls !== 4) throw 6;
            delete read.apply;
            choices[0] = function() { ++calls; return 17; };
            if (c.item !== 17 || calls !== 5) throw 7;
            choices[0] = read;
            delete xs[2];
            const parent = Object.create(Array.prototype);
            Object.defineProperty(parent, "2", {get() { ++calls; return 99; }});
            Object.setPrototypeOf(xs, parent);
            if (c.item !== 99 || calls !== 6) throw 8;
            c.values = [];
            c.values["-1"] = 88;
            if (c.item !== 88) throw 9;
            Object.defineProperty(c, "values", {get() { ++calls; return [13]; }});
            if (c.item !== 13 || calls !== 7) throw 10;
            fn = function() { ++calls; throw 42; };
            try { c.item; throw 11; } catch (e) { if (e !== 42) throw e; }
            return calls;
        }
        globalThis.answer = probe();
    "#;

    #[test]
    fn relative_calls_keep_receiver_effects_and_pauses() {
        compare(RELATIVE, 9.0, &[ARRAY_RETURN, REST_APPLY, RELATIVE_INDEX, RELATIVE_GETTER]);
    }

    #[test]
    fn cursor_effects_exceptions_replacements_and_fuel() {
        compare(SOURCE, 7.0, &[INDEXED, STORE_CAPTURE, READ_ADVANCE, READ_ADVANCE, MEMO_READ, WRITE_ADVANCE]);
    }

    #[test]
    fn selector_apply_and_live_capture_preserve_fuel() {
        compare(FORWARD, 5.0, &[ARRAY_RETURN, REST_APPLY]);
    }

    fn compare(source: &str, answer: f64, expected: &[u8]) {
        for step in [1, 2, 3, 4, 5, 9, u64::MAX] {
            let run = |alternate: Option<bool>| {
                let mut vm = fixture(step, source);
                if alternate.is_some() {
                    vm.select_alternate_methods();
                }
                let mut kinds = Vec::new();
                for f in &mut vm.modules[0].funcs {
                    if matches!(f.pad0, INDEXED..=RELATIVE_INDEX | RELATIVE_GETTER) {
                        kinds.push(f.pad0);
                        if alternate == Some(false) {
                            f.pad0 = 0;
                        }
                    }
                }
                kinds.sort_unstable();
                if alternate.is_some() {
                    assert_eq!(kinds, expected);
                }
                let mut status = vm.run_loaded_module_stepped().unwrap();
                let mut pauses = Vec::new();
                while matches!(status, RunOutcome::OutOfFuel) {
                    pauses.push(vm.fuel_spent());
                    status = vm.resume_with_fuel(step).unwrap();
                }
                assert!(matches!(status, RunOutcome::Completed(_)));
                assert_eq!(vm.get_global("answer").as_f64(), Some(answer));
                (pauses, vm.fuel_spent())
            };
            let plain = run(Some(false));
            assert_eq!(run(Some(true)), plain);
            assert_eq!(run(None), plain);
        }
    }

    #[test]
    fn reject_clobbered_operands_changed_keys_and_reused_caches() {
        let check = |kind: u8, edits: &[(usize, u8)]| {
            let source = match kind {
                RELATIVE_INDEX | RELATIVE_GETTER => RELATIVE,
                ARRAY_RETURN | REST_APPLY => FORWARD,
                _ => SOURCE,
            };
            let mut vm = fixture(u64::MAX, source);
            vm.select_alternate_methods();
            let module = &vm.modules[0];
            let (id, _) = module.funcs.iter().enumerate().find(|(_, f)| f.pad0 == kind).unwrap();
            let f = module.function_meta(id).unwrap();
            let code = module.view().function_code(&f).unwrap();
            assert!(classify(&f, code).is_some());
            for &(offset, value) in edits {
                let mut bad = code.to_vec();
                bad[offset] = value;
                assert!(classify(&f, &bad).is_none(), "kind {kind}, byte {offset}");
            }
        };
        check(INDEXED, &[(3, 4), (8, 1), (11, 0), (15, 1), (17, 2)]);
        check(STORE_CAPTURE, &[(1, 2), (6, 2), (9, 1), (10, 0)]);
        check(
            READ_ADVANCE,
            &[(3, 5), (8, 1), (13, 1), (18, 5), (20, 3), (25, 2), (26, 2), (28, 0), (30, 2), (34, 3)],
        );
        check(MEMO_READ, &[(3, 4), (6, 0), (11, 1), (16, 9), (18, 4), (25, 3), (30, 3)]);
        check(ARRAY_RETURN, &[(3, 5), (6, 0), (10, 2), (13, 0), (15, 0), (18, 1), (20, 5), (21, 13), (28, 3)]);
        check(
            REST_APPLY,
            &[
                (1, 1),
                (2, 1),
                (4, 2),
                (8, 5),
                (11, 3),
                (13, 1),
                (18, 1),
                (20, 0),
                (27, 1),
                (28, 4),
                (33, 3),
                (42, 0),
                (43, 7),
                (45, 0),
                (47, 2),
            ],
        );
        check(RELATIVE_INDEX, &[
            (1, 0), (3, 0), (5, 6), (7, 3), (9, 0), (11, 0), (13, 2), (14, 2),
            (16, 2), (17, 0), (18, 2), (20, 0), (22, 1), (23, 4), (26, 0), (27, 1), (29, 4),
        ]);
        check(RELATIVE_GETTER, &[
            (5, 1), (7, 2), (9, 3), (11, 3), (12, 3), (14, 1), (16, 2), (20, 1),
            (21, 0), (22, 5), (23, 0), (25, 0),
        ]);
        check(WRITE_ADVANCE, &[(1, 0), (3, 0), (5, 0), (11, 0), (16, 0), (21, 0), (30, 1), (34, 1), (43, 1)]);
    }
}
