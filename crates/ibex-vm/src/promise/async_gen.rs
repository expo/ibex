//! The request queue of an async generator.
//!
//! The compiler keeps it in an array (`async_gen.rs` of `ibex-compile`): the promise of the active
//! request, the first and the last queued request, the driver and its rejection callback. A queued
//! request is an array `[mode, value, promise, next]`. `ibex_try_async_gen_fast` in
//! `dispatch_fast_w18.c` handles the common cases.

use super::{PROMISE_REJECTED, alloc_promise, is_promise, resolve_promise, settle_promise};
use crate::array::{alloc_array_filled_undefined, array_get, array_len, array_set};
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, FLAG_FROZEN, OutOfMemory};
use ibex_value::{HeapPtr32, Value};

const ACTIVE: usize = 0;
const HEAD: usize = 1;
const TAIL: usize = 2;
const DRIVER: usize = 3;
const REJECTED: usize = 4;
const PROMISE: usize = 2;
const NEXT: usize = 3;

/// The array of at least `len` elements in `value`. Only the compiler makes these arrays, but
/// bytecode can pass any value. The checks keep the heap valid. They do not stop bytecode from
/// settling a promise that it can already reach, because one realm is one principal (`TCB.md`).
fn array(vm: &mut Vm, value: Option<&Value>, len: usize) -> Result<HeapPtr32, Value> {
    if let Some(ptr) = value.filter(|v| v.is_object()).and_then(|v| v.as_ptr()) {
        // SAFETY: an object value names a live cell.
        let header = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if header.kind() == Some(CellKind::Array)
            && header.flags() & FLAG_FROZEN == 0
            && array_len(vm, ptr) >= len
        {
            return Ok(ptr);
        }
    }
    Err(vm.make_type_error("Invalid async generator state"))
}

/// `(record, value, mode)`: return the promise of a new request. Queue the request if another one
/// is active.
pub(crate) fn request(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let record = array(vm, args.first(), REJECTED + 1)?;
    let value = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let mode = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    let (active, tail) = (array_get(vm, record, ACTIVE), array_get(vm, record, TAIL));
    if !active.is_undefined() && !tail.is_undefined() {
        array(vm, Some(&tail), NEXT + 1)?;
    }
    add_request(vm, record, value, mode).map_err(|_| vm.make_range_error("Out of memory"))
}

fn add_request(vm: &mut Vm, record: HeapPtr32, value: Value, mode: Value) -> Result<Value, OutOfMemory> {
    let mut scope = vm.root_scope();
    let h_record = scope.root(Value::from_object(record));
    let (h_value, h_mode) = (scope.root(value), scope.root(mode));
    let promise = alloc_promise(scope.vm())?;
    let h_promise = scope.root(Value::from_object(promise));
    let record = scope.get_ptr(h_record);
    if array_get(scope.vm_ref(), record, ACTIVE).is_undefined() {
        let promise = scope.get(h_promise);
        array_set(scope.vm(), record, ACTIVE, promise)?;
        return Ok(scope.get(h_promise));
    }
    let node = alloc_array_filled_undefined(scope.vm(), NEXT + 1)?;
    let h_node = scope.root(Value::from_object(node));
    for (index, handle) in [(0, h_mode), (1, h_value), (PROMISE, h_promise)] {
        let (node, value) = (scope.get_ptr(h_node), scope.get(handle));
        array_set(scope.vm(), node, index, value)?;
    }
    let (record, node) = (scope.get_ptr(h_record), scope.get(h_node));
    let tail = array_get(scope.vm_ref(), record, TAIL);
    match tail.as_ptr().filter(|_| tail.is_object()) {
        Some(tail) => array_set(scope.vm(), tail, NEXT, node)?,
        None => array_set(scope.vm(), record, HEAD, node)?,
    }
    let (record, node) = (scope.get_ptr(h_record), scope.get(h_node));
    array_set(scope.vm(), record, TAIL, node)?;
    Ok(scope.get(h_promise))
}

/// `(record, value)`: resume the driver with the result of `value`.
pub(crate) fn await_value(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let record = array(vm, args.first(), REJECTED + 1)?;
    let value = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let (driver, rejected) = (array_get(vm, record, DRIVER), array_get(vm, record, REJECTED));
    crate::promise_es2024::builtin_await_promise_then(vm, &[value, driver, rejected])
}

/// `(record, result)` or `(record, reason, _)`: settle the active request, then take the next one
/// from the queue and return it. Without a next request, return undefined.
pub(crate) fn settle(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let record = array(vm, args.first(), REJECTED + 1)?;
    let value = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let promise = array_get(vm, record, ACTIVE);
    if !is_promise(vm, promise) {
        return Err(vm.make_type_error("Invalid async generator state"));
    }
    let promise = promise.as_ptr().unwrap();
    let mut scope = vm.root_scope();
    let h_record = scope.root(Value::from_object(record));
    if args.len() > 2 {
        settle_promise(scope.vm(), promise, PROMISE_REJECTED, value)
    } else {
        // Reading `then` of the result can add a request. It goes to the queue, because this
        // request is still active.
        resolve_promise(scope.vm(), promise, value)
    }
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let record = scope.get(h_record);
    let record = array(scope.vm(), Some(&record), REJECTED + 1)?;
    let next = array_get(scope.vm_ref(), record, HEAD);
    let (promise, head) = if next.is_undefined() {
        (Value::UNDEFINED, Value::UNDEFINED)
    } else {
        let next = array(scope.vm(), Some(&next), NEXT + 1)?;
        (array_get(scope.vm_ref(), next, PROMISE), array_get(scope.vm_ref(), next, NEXT))
    };
    let (h_next, h_promise, h_head) = (scope.root(next), scope.root(promise), scope.root(head));
    let tail = head.is_undefined().then_some((TAIL, h_head));
    for (slot, handle) in [(ACTIVE, h_promise), (HEAD, h_head)].into_iter().chain(tail) {
        let (record, value) = (scope.get_ptr(h_record), scope.get(handle));
        array_set(scope.vm(), record, slot, value)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    Ok(scope.get(h_next))
}

#[test]
fn requests_take_the_same_turns_as_in_node() {
    // A dot is one turn of another async function. Node 26.13.1 prints the same line.
    let source = r#"
        const log = [];
        const show = v => { log.push(typeof v === 'object' && v ? JSON.stringify(v.value) + (v.done ? '#' : '') : v); };
        const run = async (name, f) => {
            const state = { on: true };
            log.push(' ' + name);
            (async () => { while (state.on) { await undefined; log.push('.'); } })();
            // Requests run at once, and each result shows its turn.
            await Promise.all(f().map(p => p.then(show, e => { log.push('!'); show(e); })));
            state.on = false;
            await undefined;
        };
        const late = async v => { await 0; return v; };
        const broken = v => Object.defineProperty(Promise.resolve(0), 'constructor', { get() { throw v; } });
        async function* items(...values) {
            try { for (const v of values) { const got = yield v; if (got) log.push('(' + got + ')'); } }
            catch (e) { log.push('caught' + e); yield e; }
            finally { log.push('fin'); yield 'f'; log.push('end'); }
            return 'r';
        }
        async function* deep(inner) { return yield* inner; }
        async function* waits(v) { try { yield (await v) + 1; } catch (e) { return late(e); } }
        const work = async () => {
            await run('values', () => { const g = items(1, late(2)); return [g.next(), g.next('a'), g.next(), g.next(), g.next()]; });
            await run('rejected', () => { const g = items(Promise.reject(3)); return [g.next(), g.next(), g.next()]; });
            await run('throw', () => { const g = items(1); return [g.next(), g.throw(4), g.next(), g.next(), g.throw(5)]; });
            await run('return', () => { const g = items(1); return [g.next(), g.return(late(6)), g.next(), g.next()]; });
            await run('early', () => [items(1).return(late(7)), items(1).throw(8), items(1).return(Promise.reject(9))]);
            await run('broken', () => [items(1).return(broken(10)), waits(broken(11)).next(), items(broken(12)).next()]);
            await run('done', () => { const g = items(); return [g.next(), g.next(), g.return(broken(13)), g.return(14), g.next(), g.throw(15)]; });
            await run('await', () => { const g = waits(1), h = waits(Promise.reject(16)); return [g.next(), h.next(), g.next()]; });
            await run('delegate', () => { const g = deep(items(1, 2)); return [g.next(), g.next('b'), g.throw(17), g.next(), g.next()]; });
            await run('delegate sync', () => { const g = deep([18, late(19)]); return [g.next(), g.next(), g.return(20), g.next()]; });
            await run('getter', () => {
                const g = items(1, 2), all = [];
                Object.defineProperty(Object.prototype, 'then', {
                    get() { delete Object.prototype.then; all.push(g.next().then(show)); }, configurable: true,
                });
                return [g.next(), late(all).then(all => Promise.all(all)).then(() => 'g')];
            });
            // Only the generator holds the values that a collection moves here.
            const fill = () => { const all = []; for (let i = 0; i < STRINGS; i++) all.push('a'.repeat(200) + i); };
            const moved = async function* () { for (let i = 0; i < 3; i++) { yield { i }; fill(); await { i }; } };
            let sum = 0;
            for await (const { i } of moved()) { fill(); sum += i + 0.5; }
            const g = moved(), queued = [];
            for (let i = 0; i < 5; i++) { queued.push(g.next()); fill(); }
            for (const p of queued) sum += (await p).value?.i ?? 1;
            let n = 0;
            for (let i = 0; i < 100; i++) for await (const v of deep(deep([i, 0.5]))) n += v;
            globalThis.answer = log.join('') + ' ' + sum + ' ' + n;
        };
        work();
    "#;
    let expected = [
        r##" values.(a).1fin.2end."f"."r"#undefined#... rejected.caught3.fin.3end."f"."r"#..."##,
        r##" throw.caught4.1fin.4end."f"."r"#!5... return..1fin.end."f"6#undefined#... early.!8.!9.7#..."##,
        r##" brokencaught12.!10.12.11#... donefin.end."f"."r"#!13.14#undefined#!15..."##,
        r##" await...2undefined#.16#... delegate..(b).1.caught17.2.fin.17.end."f"..."r"#..."##,
        r##" delegate sync...18..19..20#undefined#... getter..1.2....g... 9.5 5000"##,
    ];
    // Under stress every allocation collects.
    let stress = Vm::new(crate::VmConfig::default()).unwrap().heap.gc_stress;
    let source = source.replace("STRINGS", if stress { "50" } else { "10000" });
    assert_eq!(super::batch::run_all_drains(&source), expected.concat());
}

#[test]
fn the_queue_works_again_after_it_is_empty() {
    let source = r#"
        async function* count() { for (let i = 0; ; i++) yield i; }
        const group = it => Promise.all([it.next(), it.next(), it.next()]);
        const failed = [];
        const deep = () => {
            try { deep(); } catch {
                const it = count();
                try { it.next(); } catch (e) { failed.push(it); throw e; }
            }
        };
        const work = async () => {
            const it = count(), got = [...await group(it), ...await group(it)];
            // `next` throws if the body has no stack. Later requests still get answers.
            deep();
            const later = await Promise.all(failed.map(group));
            const same = later.every(group => group.every((r, i) => r.value === i));
            globalThis.answer = got.map(r => r.value).join() + ' ' + (failed.length > 0) + ' ' + same;
        };
        work();
    "#;
    assert_eq!(super::batch::run_all_drains(source), "0,1,2,3,4,5 true true");
}

#[cfg(test)]
unsafe extern "C" {
    fn ibex_try_async_gen_fast(
        vm: *mut crate::abi::VmState,
        cage: *mut u8,
        bid: u32,
        args: *const Value,
        argc: u32,
        out: *mut Value,
    ) -> i32;
}

#[test]
fn a_crafted_record_keeps_the_heap_valid() {
    let run = |bid: u32, args: &str| {
        let source = r#"
            const f = () => {}, pending = new Promise(f), frozen = Object.freeze([1, 2, 3, 'x']);
            const node = [0, 0, 1.5, { n: 7 }], cut = [pending, node, node, f, f];
            globalThis.args = ARGS;
            globalThis.show = result => JSON.stringify([args[0], result]);
        "#;
        let source = source.replace("ARGS", args);
        let bytes = ibex_compile::compile_source(&source, &Default::default()).unwrap();
        // Under stress, only Rust runs and each allocation moves the objects.
        let [c, rust] = [false, true].map(|stress| {
            let mut vm = Vm::new(crate::VmConfig { lockdown: false, ..Default::default() }).unwrap();
            vm.run_module(bytes.clone()).unwrap();
            vm.heap.gc_stress = stress;
            vm.state.gc_stress = u32::from(stress);
            let args = vm.get_global("args").as_ptr().unwrap();
            let args = [0, 1, 2].map(|index| array_get(&vm, args, index));
            let argc = if bid == 601 { 3 } else { 2 };
            let mut result = Value::NULL;
            let mut hit = 0;
            // A queued request needs 80 bytes.
            for end in [vm.state.nursery_ptr + 72, vm.state.nursery_end] {
                vm.state.nursery_end = end;
                if hit == 0 {
                    let (state, cage) = (vm.state.as_ptr(), vm.state.cage_base);
                    // SAFETY: the arguments are live, and this call does not collect.
                    hit = unsafe { ibex_try_async_gen_fast(state, cage, bid, args.as_ptr(), argc, &mut result) };
                }
                assert!(vm.state.nursery_ptr <= end);
            }
            vm.sync_heap_from_state();
            if hit == 0 {
                let builtin = if bid == 601 { request } else { settle };
                result = builtin(&mut vm, &args[..argc as usize]).unwrap_or(Value::NULL);
            }
            let show = vm.get_global("show");
            let shown = vm.call_value(show, Value::UNDEFINED, &[result]).unwrap();
            crate::coerce::to_string_val(&mut vm, shown).unwrap()
        });
        assert_eq!(c, rust);
        c
    };
    // The second item is the result, or null for an error.
    let queued = r#"[[1,[{"mode":1},0.5,{},null],[{"mode":1},0.5,{},null],null,null],{}]"#;
    assert_eq!(run(601, "[[1, undefined, undefined, f, f], 0.5, { mode: 1 }]"), queued);
    let next = r#"[[1.5,{"n":7},[0,0,1.5,{"n":7}],null,null],[0,0,1.5,{"n":7}]]"#;
    assert_eq!(run(603, "[[pending, node, node, f, f], 1]"), next);
    let last = "[[{},null,null,null,null],[0,0,{},null]]";
    assert_eq!(run(603, "[[pending, [0, 0, pending, undefined], node, f, f], 1]"), last);
    let frozen = r#"[[1,null,[1,2,3,"x"],null,null],null]"#;
    assert_eq!(run(601, "[[1, undefined, frozen, f, f], 0, 0]"), frozen);
    let head = r#"[[{},{"n":7},null,null,null],null]"#;
    assert_eq!(run(603, "[[pending, node[3], undefined, f, f], 1]"), head);
    assert_eq!(run(603, "[cut, { get then() { cut.length = 0; } }]"), "[[],null]");
}
