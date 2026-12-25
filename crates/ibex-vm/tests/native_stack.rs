//! Endless recursion through native code throws before the thread's stack runs out.
//! @ref LLP 0019.003#35-large-argument-lists — the VM checks the stack of the running thread.

use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};

/// React Native runs scripts on 1 MiB. Unoptimized and sanitized frames are several times larger.
const STACK: usize = if cfg!(debug_assertions) { 4 << 20 } else { 1 << 20 };

const SOURCE: &str = r#"
    const ways = {
        map: function r() { return [1].map(r); },
        forEach: function r() { [1].forEach(r); },
        sort: function r() { [2, 1].sort(r); },
        toJSON: function r() { return JSON.stringify({ toJSON: r }); },
        getter: function r() { return JSON.stringify({ get a() { return r(); } }); },
        replacer: function r() { return JSON.stringify([1], r); },
        reviver: function r() { return JSON.parse("[1]", r); },
        replace: function r() { return "a".replace(/a/, r); },
        flags: function r() { return RegExp.prototype[Symbol.replace].call({ get flags() { return r(); }, exec: () => null }, "a", "b"); },
        toString: function r() { return String({ toString: r }); },
        join: function r() { return [{ toString: r }].join(); },
        apply: function r() { return Reflect.apply(r, null, [1]); },
        construct: function r() { return Reflect.construct(r, []); },
        proxy: function r() { return new Proxy({}, { get: r }).a; },
        from: function r() { return Array.from([1], r); },
        bound: function r() { return [1].map(r.bind(null)); },
        promise: function r() { return new Promise(r); },
        flatMap: function r() { return [1].flatMap(r); },
        iterator: function r() { return [...{ [Symbol.iterator]: r }]; },
    };
    const wrong = [];
    for (const name in ways) for (let i = 0; i < 2; i++) {
        let error = "nothing";
        try { ways[name](); } catch (e) { error = e.name; }
        // The Promise constructor turns the error into a rejection.
        if (error !== "RangeError" && name !== "promise") wrong.push(`${name}: ${error}`);
    }
    // The stack is usable again afterwards.
    if ([3, 1, 2].sort((a, b) => a - b).join() !== "1,2,3") wrong.push("after");
    globalThis.result = wrong.join() || "ok";
"#;

fn run(stack: usize) -> String {
    let code = compile_source(SOURCE, &CompileOptions::default()).unwrap();
    // Create the VM on another thread, as React Native does.
    let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
    std::thread::scope(|scope| {
        let vm = SendVm(&mut vm);
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(scope, move || {
                let vm = { vm }.0;
                vm.run_module(code).unwrap();
                let value = vm.get_global("result");
                vm.format_value(value)
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

struct SendVm<'a>(&'a mut Vm);
// SAFETY: the creating thread waits until the other one has finished with the VM.
unsafe impl Send for SendVm<'_> {}

#[test]
fn recursion_through_native_code_throws_on_a_small_stack() {
    assert_eq!(run(STACK), "ok");
}

#[test]
fn recursion_through_native_code_throws_on_a_large_stack() {
    assert_eq!(run(16 << 20), "ok");
}
