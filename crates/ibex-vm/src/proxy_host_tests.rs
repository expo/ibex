use super::*;
use crate::host::{NativeProxyHooks, alloc_external_native_fn, register_external_native};
use crate::inspect_hooks::{JsBoundaryKind, NativeCallee, ProfilerSink};
use crate::{InterruptHandle, VmConfig};
use ibex_compile::{CompileOptions, compile_source};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

struct ProxyState {
    last_receiver_was_proxy: bool,
    reads: usize,
    writes: usize,
    reject_write: bool,
    values: std::collections::HashMap<u32, f64>,
    abort_on_call: Option<InterruptHandle>,
    deadline_on_call: bool,
    hook_abort_on_call: Option<InterruptHandle>,
    hook_deadline_on_call: bool,
    native_calls: usize,
}

struct CountingProfiler {
    enters: Rc<RefCell<usize>>,
    exits: Rc<RefCell<usize>>,
}

impl ProfilerSink for CountingProfiler {
    fn on_js_boundary(&mut self, _vm: &Vm, _kind: JsBoundaryKind, _now: Instant, _total_fuel: u64) {}

    fn on_native_enter(
        &mut self,
        _vm: &Vm,
        callee: NativeCallee,
        _now: Instant,
        _total_fuel: u64,
    ) {
        if callee.builtin_id == crate::builtins::BuiltinId::InvokeExternalNative {
            *self.enters.borrow_mut() += 1;
        }
    }

    fn on_native_exit(
        &mut self,
        _vm: &Vm,
        callee: NativeCallee,
        _now: Instant,
        _total_fuel: u64,
    ) {
        if callee.builtin_id == crate::builtins::BuiltinId::InvokeExternalNative {
            *self.exits.borrow_mut() += 1;
        }
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn core::any::Any> {
        self
    }
}

fn test_hook_get(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    receiver: Value,
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_proxy = scope.root(Value::from_object(proxy_ptr));
    let h_recv = scope.root(receiver);
    let state_ptr = scope.vm_ref().host_ext.fast_ctx as *const RefCell<ProxyState>;
    let (stored, hook_abort, hook_deadline) = {
        let mut st = unsafe { (*state_ptr).borrow_mut() };
        st.reads += 1;
        st.last_receiver_was_proxy =
            scope.get(h_recv) == Value::from_object(scope.get_ptr(h_proxy));
        (
            st.values.get(&atom).copied(),
            st.hook_abort_on_call.clone(),
            st.hook_deadline_on_call,
        )
    };
    if let Some(h) = hook_abort {
        h.request_abort();
    }
    if hook_deadline {
        scope.vm().set_deadline(Some(
            Instant::now() - std::time::Duration::from_secs(1),
        ));
    }
    // Allocate a string inside the hook to stress GC rooting across calls.
    let s = scope
        .vm()
        .alloc_str("hook_alloc")
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    if atom == scope.vm_ref().roots.atoms.lookup("allocStr").unwrap_or(u32::MAX) {
        return Ok(Value::from_string(s));
    }
    Ok(stored.map_or(Value::UNDEFINED, Value::from_f64))
}

fn test_hook_set(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    val: Value,
    receiver: Value,
) -> Result<bool, Value> {
    let mut scope = vm.root_scope();
    let h_proxy = scope.root(Value::from_object(proxy_ptr));
    let h_val = scope.root(val);
    let h_recv = scope.root(receiver);
    // Allocate inside hook to verify GC safety under gc_stress.
    let _ = scope.vm().alloc_str("set_alloc");
    let val_live = scope.get(h_val);
    let state_ptr = scope.vm_ref().host_ext.fast_ctx as *const RefCell<ProxyState>;
    let (reject, hook_abort, hook_deadline) = {
        let mut st = unsafe { (*state_ptr).borrow_mut() };
        st.writes += 1;
        st.last_receiver_was_proxy =
            scope.get(h_recv) == Value::from_object(scope.get_ptr(h_proxy));
        if !st.reject_write
            && let Some(n) = val_live.as_f64()
        {
            st.values.insert(atom, n);
        }
        (
            st.reject_write,
            st.hook_abort_on_call.clone(),
            st.hook_deadline_on_call,
        )
    };
    if let Some(h) = hook_abort {
        h.request_abort();
    }
    if hook_deadline {
        scope.vm().set_deadline(Some(
            Instant::now() - std::time::Duration::from_secs(1),
        ));
    }
    Ok(!reject)
}

fn test_external_native(
    vm: &mut Vm,
    _this: Value,
    args: &[Value],
    op_id: u16,
) -> Result<Value, Value> {
    let state_ptr = vm.host_ext.fast_ctx as *const RefCell<ProxyState>;
    let (abort_handle, expire_deadline) = {
        let mut st = unsafe { (*state_ptr).borrow_mut() };
        st.native_calls += 1;
        (st.abort_on_call.clone(), st.deadline_on_call)
    };
    if let Some(h) = abort_handle {
        h.request_abort();
    }
    if expire_deadline {
        vm.set_deadline(Some(
            Instant::now() - std::time::Duration::from_secs(1),
        ));
    }
    if op_id == 2 {
        // Fill the atom table and still return Ok so finish_native_call must turn it into OOM.
        vm.roots.atoms.set_limit(1);
        let _ = vm.roots.atoms.intern("__overflow_atom_from_external_native__");
        return Ok(Value::TRUE);
    }
    if op_id == 1 {
        // Allocate on the heap with both primitive and object/string arguments.
        let mut scope = vm.root_scope();
        let h_args = scope.root_slice(args);
        let s = scope
            .vm()
            .alloc_str("ext_ok")
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        let n = scope.slice_len(h_args);
        if n == 0 {
            return Ok(Value::from_string(s));
        }
        let a0 = scope.slice_get(h_args, 0);
        if a0.is_number() {
            return Ok(Value::from_f64(a0.as_f64_unchecked() + 10.0));
        }
        return Ok(a0);
    }
    Ok(Value::from_f64(
        args.first().and_then(|v| v.as_f64()).unwrap_or(0.0) * 2.0,
    ))
}

fn new_vm(gc_stress: bool) -> Vm {
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        ..VmConfig::default()
    })
    .expect("vm");
    vm.heap.gc_stress = gc_stress;
    vm.state.gc_stress = u32::from(gc_stress);
    vm
}

fn new_state() -> Box<RefCell<ProxyState>> {
    Box::new(RefCell::new(ProxyState {
        last_receiver_was_proxy: false,
        reads: 0,
        writes: 0,
        reject_write: false,
        values: std::collections::HashMap::new(),
        abort_on_call: None,
        deadline_on_call: false,
        hook_abort_on_call: None,
        hook_deadline_on_call: false,
        native_calls: 0,
    }))
}

fn install_host_proxy(vm: &mut Vm, name: &str) -> HeapPtr32 {
    let ibc = compile_source(
        &format!(
            "globalThis.{name} = new Proxy({{}}, {{ get() {{ return 999; }}, set() {{ return true; }} }});"
        ),
        &CompileOptions::default(),
    )
    .expect("compile proxy");
    vm.run_module(ibc).expect("create proxy");
    let a = vm.roots.atoms.intern(name);
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    let pv = crate::object::get_prop_by_atom(vm, g, a);
    let ptr = pv.as_ptr().unwrap();
    mark_proxy_host(vm, ptr);
    ptr
}

#[test]
fn host_proxy_hooks_handle_named_computed_symbol_length_proto_strict_sloppy_and_gc_stress() {
    for gc_stress in [false, true] {
        let mut vm = new_vm(gc_stress);
        let state = new_state();
        vm.host_ext.fast_ctx = (&*state as *const RefCell<ProxyState>) as *mut core::ffi::c_void;
        vm.host_ext.native_proxy_hooks = Some(NativeProxyHooks {
            get: test_hook_get,
            set: test_hook_set,
            has: None,
            own_prop_enumerable: None,
        });

        install_host_proxy(&mut vm, "hp");

        // Named, computed string, symbol, length, allocating hook, and prototype-chain read/write.
        let ibc = compile_source(
            r#"
            const k = "dyn";
            const sym = Symbol("s");
            hp.foo = 11;
            hp[k] = 22;
            hp[sym] = 33;
            hp.length = 44;
            const directOk = hp.foo === 11 && hp[k] === 22 && hp[sym] === 33
                && hp.length === 44 && hp.allocStr === "hook_alloc";
            globalThis.child = Object.create(hp);
            const protoGet = child.foo;
            globalThis.__out = (directOk && protoGet === 11) ? 1 : 0;
            "#,
            &CompileOptions::default(),
        )
        .expect("compile");
        vm.run_module(ibc).expect("run");
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        let a_out = vm.roots.atoms.intern("__out");
        assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_out).as_f64(), Some(1.0));
        assert!(
            !state.borrow().last_receiver_was_proxy,
            "prototype-chain read must pass child receiver"
        );

        // Prototype-chain write in strict mode passes child as receiver.
        let writes_before = state.borrow().writes;
        let proto_strict = compile_source("child.foo = 55;", &CompileOptions::default())
            .expect("compile proto strict");
        vm.run_module(proto_strict).expect("run proto strict");
        assert_eq!(state.borrow().writes, writes_before + 1);
        assert!(
            !state.borrow().last_receiver_was_proxy,
            "strict prototype-chain write must pass child receiver"
        );

        // Prototype-chain write in sloppy mode passes child as receiver.
        let writes_before = state.borrow().writes;
        let proto_sloppy = compile_source(
            "child.foo = 66; child[\"bar\"] = 77;",
            &CompileOptions {
                is_script: true,
                shared_script_realm: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile proto sloppy");
        vm.run_module(proto_sloppy).expect("run proto sloppy");
        assert_eq!(state.borrow().writes, writes_before + 2);
        assert!(
            !state.borrow().last_receiver_was_proxy,
            "sloppy prototype-chain write must pass child receiver"
        );

        // Strict vs sloppy falsish set, with consistent TypeError message.
        state.borrow_mut().reject_write = true;
        let strict_ibc = compile_source(
            r#"
            let m1 = "", m2 = "";
            try { hp.x = 1; } catch (e) { m1 = e.message; }
            try { hp["x"] = 1; } catch (e) { m2 = e.message; }
            globalThis.__strictOk = (m1 === "'set' on proxy: trap returned falsish" && m1 === m2) ? 1 : 0;
            "#,
            &CompileOptions::default(),
        )
        .expect("compile strict");
        vm.run_module(strict_ibc).expect("run strict");
        let a_strict = vm.roots.atoms.intern("__strictOk");
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_strict).as_f64(), Some(1.0));

        let sloppy_ibc = compile_source(
            "hp.x = 1; hp[\"x\"] = 2; hp[Symbol(\"s\")] = 3; 99;",
            &CompileOptions {
                is_script: true,
                shared_script_realm: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile sloppy");
        assert_eq!(vm.run_module(sloppy_ibc).expect("run sloppy").as_f64(), Some(99.0));
        state.borrow_mut().reject_write = false;

        // Flagged proxy with hooks cleared falls back to JS handler traps.
        vm.host_ext.native_proxy_hooks = None;
        let fb_ibc = compile_source("globalThis.__fb = hp.foo;", &CompileOptions::default())
            .expect("compile fb");
        vm.run_module(fb_ibc).expect("run fb");
        let a_fb = vm.roots.atoms.intern("__fb");
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_fb).as_f64(), Some(999.0));

        // Revoked flagged proxy must throw TypeError even with hooks installed.
        vm.host_ext.native_proxy_hooks = Some(NativeProxyHooks {
            get: test_hook_get,
            set: test_hook_set,
            has: None,
            own_prop_enumerable: None,
        });
        let rev_setup = compile_source(
            "globalThis.__rev = Proxy.revocable({}, {});",
            &CompileOptions::default(),
        )
        .expect("compile rev");
        vm.run_module(rev_setup).expect("run rev");
        let a_rev = vm.roots.atoms.intern("__rev");
        let a_proxy = vm.roots.atoms.intern("proxy");
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        let rev_obj = crate::object::get_prop_by_atom(&mut vm, g, a_rev);
        let rev_proxy = crate::object::get_prop_by_atom(&mut vm, rev_obj, a_proxy);
        mark_proxy_host(&mut vm, rev_proxy.as_ptr().unwrap());
        let reads_before = state.borrow().reads;
        let rev_test = compile_source(
            r#"
            __rev.revoke();
            let threw = false;
            try { void __rev.proxy.foo; } catch (e) { threw = e instanceof TypeError; }
            globalThis.__revOk = threw ? 1 : 0;
            "#,
            &CompileOptions::default(),
        )
        .expect("compile rev test");
        vm.run_module(rev_test).expect("run rev test");
        let a_rev_ok = vm.roots.atoms.intern("__revOk");
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_rev_ok).as_f64(), Some(1.0));
        assert_eq!(state.borrow().reads, reads_before, "revoked proxy must never reach native hook");

        // save_snapshot must reject heaps containing a FLAG_PROXY_HOST proxy.
        let snap_err = vm.save_snapshot().expect_err("snapshot should reject host proxy");
        assert!(
            format!("{snap_err:?}").contains("host-hooked Proxy"),
            "unexpected snapshot error: {snap_err:?}"
        );
    }
}

#[test]
fn host_proxy_hooks_enforce_deadline_and_interrupt_abort() {
    let mut vm = new_vm(false);
    let state = new_state();
    vm.host_ext.fast_ctx = (&*state as *const RefCell<ProxyState>) as *mut core::ffi::c_void;
    vm.host_ext.native_proxy_hooks = Some(NativeProxyHooks {
        get: test_hook_get,
        set: test_hook_set,
        has: None,
        own_prop_enumerable: None,
    });
    install_host_proxy(&mut vm, "hp");

    let get_loop = compile_source("for (let i = 0; i < 100; i++) void hp.foo;", &CompileOptions::default())
        .expect("compile get loop");
    let set_loop = compile_source("for (let i = 0; i < 100; i++) hp.foo = i;", &CompileOptions::default())
        .expect("compile set loop");

    // 1. Interrupt abort inside hooks.get stops the loop after 1 call.
    let handle = InterruptHandle::new();
    vm.set_interrupt_handle(Some(handle.clone()));
    state.borrow_mut().hook_abort_on_call = Some(handle.clone());
    state.borrow_mut().reads = 0;
    let err = vm.run_module(get_loop.clone()).expect_err("get abort must stop loop");
    assert!(matches!(err, crate::VmError::BudgetExceeded), "got {err:?}");
    assert_eq!(state.borrow().reads, 1);

    // 2. Interrupt abort inside hooks.set stops the loop after 1 call.
    handle.clear();
    state.borrow_mut().writes = 0;
    let err = vm.run_module(set_loop.clone()).expect_err("set abort must stop loop");
    assert!(matches!(err, crate::VmError::BudgetExceeded), "got {err:?}");
    assert_eq!(state.borrow().writes, 1);

    // 3. Deadline expiry inside hooks.get and hooks.set stops each loop after 1 call.
    handle.clear();
    vm.set_interrupt_handle(None);
    state.borrow_mut().hook_abort_on_call = None;
    state.borrow_mut().hook_deadline_on_call = true;
    state.borrow_mut().reads = 0;
    let err = vm.run_module(get_loop).expect_err("get deadline must stop loop");
    assert!(matches!(err, crate::VmError::BudgetExceeded), "got {err:?}");
    assert_eq!(state.borrow().reads, 1);

    vm.set_deadline(None);
    state.borrow_mut().writes = 0;
    let err = vm.run_module(set_loop).expect_err("set deadline must stop loop");
    assert!(matches!(err, crate::VmError::BudgetExceeded), "got {err:?}");
    assert_eq!(state.borrow().writes, 1);
}

#[test]
fn external_native_fast_path_respects_gc_stress_deadline_abort_profiler_and_oom() {
    for gc_stress in [false, true] {
        let mut vm = new_vm(gc_stress);
        let state = new_state();
        vm.host_ext.fast_ctx = (&*state as *const RefCell<ProxyState>) as *mut core::ffi::c_void;
        let mod_id = register_external_native(&mut vm, test_external_native);
        for (name, op) in [("extMul", 0u16), ("extAlloc", 1), ("extAtomOom", 2)] {
            let f = alloc_external_native_fn(&mut vm, name, mod_id, op).expect("alloc ext");
            let r = vm.push_root(Value::from_object(f));
            let a = vm.roots.atoms.intern(name);
            let g = vm.roots.intrinsics.global_obj;
            let v = vm.root_at(r);
            crate::object::put_own_prop_unchecked(&mut vm, g, a, v).unwrap();
            vm.pop_roots(r);
        }

        // Primitive and object/string arguments under gc_stress.
        let ibc = compile_source(
            r#"
            const a = extMul(21);
            const b = extAlloc(5);
            const obj = { k: 7 };
            const c = extAlloc(obj);
            const d = extAlloc();
            globalThis.__extOk = (a === 42 && b === 15 && c === obj && d === "ext_ok") ? 1 : 0;
            "#,
            &CompileOptions::default(),
        )
        .expect("compile");
        vm.run_module(ibc).expect("run");
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        let a_ok = vm.roots.atoms.intern("__extOk");
        assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_ok).as_f64(), Some(1.0));

        // Profiler fallback fires on_native_enter and on_native_exit for every call.
        let enters = Rc::new(RefCell::new(0usize));
        let exits = Rc::new(RefCell::new(0usize));
        vm.set_profiler(Some(Box::new(CountingProfiler {
            enters: Rc::clone(&enters),
            exits: Rc::clone(&exits),
        })));
        let prof_ibc = compile_source(
            "extMul(1); extMul(2); extMul(3);",
            &CompileOptions::default(),
        )
        .expect("compile prof");
        vm.run_module(prof_ibc).expect("run prof");
        vm.set_profiler(None);
        assert_eq!(*enters.borrow(), 3);
        assert_eq!(*exits.borrow(), 3);

        // Interrupt abort triggered during an external native stops the loop immediately.
        let handle = InterruptHandle::new();
        vm.set_interrupt_handle(Some(handle.clone()));
        state.borrow_mut().abort_on_call = Some(handle.clone());
        state.borrow_mut().native_calls = 0;
        let loop_ibc = compile_source(
            "for (let i = 0; i < 100; i++) extMul(i);",
            &CompileOptions::default(),
        )
        .expect("compile loop");
        let err = vm.run_module(loop_ibc.clone()).expect_err("abort must stop loop");
        assert!(matches!(err, crate::VmError::BudgetExceeded), "got {err:?}");
        assert_eq!(state.borrow().native_calls, 1, "loop must stop right after aborting call");

        // Deadline triggered during an external native stops the loop immediately.
        handle.clear();
        vm.set_interrupt_handle(None);
        state.borrow_mut().abort_on_call = None;
        state.borrow_mut().deadline_on_call = true;
        state.borrow_mut().native_calls = 0;
        let err2 = vm.run_module(loop_ibc).expect_err("deadline must stop loop");
        assert!(matches!(err2, crate::VmError::BudgetExceeded), "got {err2:?}");
        assert_eq!(state.borrow().native_calls, 1, "loop must stop right after deadline expiry");

        // External native that overflows AtomTable and returns Ok must still end the turn with OOM.
        vm.set_deadline(None);
        state.borrow_mut().deadline_on_call = false;
        let oom_ibc = compile_source(
            "extAtomOom(); globalThis.__afterOom = 1;",
            &CompileOptions::default(),
        )
        .expect("compile oom");
        let oom_err = vm.run_module(oom_ibc).expect_err("atom OOM must abort turn");
        assert!(matches!(oom_err, crate::VmError::OutOfMemory), "got {oom_err:?}");
    }
}

fn test_hook_has(vm: &mut Vm, _proxy_ptr: HeapPtr32, atom: u32) -> Result<bool, Value> {
    let state_ptr = vm.host_ext.fast_ctx as *const RefCell<ProxyState>;
    let (present, hook_abort, hook_deadline) = {
        let mut st = unsafe { (*state_ptr).borrow_mut() };
        st.native_calls += 1;
        (
            st.values.contains_key(&atom),
            st.hook_abort_on_call.clone(),
            st.hook_deadline_on_call,
        )
    };
    if let Some(h) = hook_abort {
        h.request_abort();
    }
    if hook_deadline {
        vm.set_deadline(Some(Instant::now() - std::time::Duration::from_secs(1)));
    }
    Ok(present)
}

fn test_hook_own_enum(
    vm: &mut Vm,
    _proxy_ptr: HeapPtr32,
    atom: u32,
) -> Result<Option<bool>, Value> {
    let state_ptr = vm.host_ext.fast_ctx as *const RefCell<ProxyState>;
    let hidden = vm.roots.atoms.lookup("hidden").unwrap_or(u32::MAX);
    let (present, hook_abort, hook_deadline) = {
        let mut st = unsafe { (*state_ptr).borrow_mut() };
        st.native_calls += 1;
        (
            st.values.contains_key(&atom),
            st.hook_abort_on_call.clone(),
            st.hook_deadline_on_call,
        )
    };
    if let Some(h) = hook_abort {
        h.request_abort();
    }
    if hook_deadline {
        vm.set_deadline(Some(Instant::now() - std::time::Duration::from_secs(1)));
    }
    if atom == hidden {
        Ok(Some(false))
    } else if present {
        Ok(Some(true))
    } else {
        Ok(None)
    }
}

#[test]
fn host_proxy_has_and_own_prop_enumerable_hooks_avoid_get_and_respect_budget() {
    let mut vm = new_vm(false);
    let state = new_state();
    vm.host_ext.fast_ctx = (&*state as *const RefCell<ProxyState>) as *mut core::ffi::c_void;
    vm.host_ext.native_proxy_hooks = Some(NativeProxyHooks {
        get: test_hook_get,
        set: test_hook_set,
        has: Some(test_hook_has),
        own_prop_enumerable: Some(test_hook_own_enum),
    });
    let a_a = vm.roots.atoms.intern("a");
    let a_b = vm.roots.atoms.intern("b");
    let a_hidden = vm.roots.atoms.intern("hidden");
    state.borrow_mut().values.insert(a_a, 10.0);
    state.borrow_mut().values.insert(a_b, 20.0);
    state.borrow_mut().values.insert(a_hidden, 30.0);

    let setup = compile_source(
        r#"
        globalThis.hp = new Proxy({}, {
            ownKeys() { return ['a', 'hidden', 'b']; },
            getOwnPropertyDescriptor(t, k) {
                return { value: this.get(t, k), writable: true, enumerable: true, configurable: true };
            },
            get() { return 999; },
            set() { return true; },
        });
        "#,
        &CompileOptions::default(),
    )
    .expect("compile setup");
    vm.run_module(setup).expect("setup");
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    let a_hp = vm.roots.atoms.intern("hp");
    let hp_ptr = crate::object::get_prop_by_atom(&mut vm, g, a_hp).as_ptr().unwrap();
    mark_proxy_host(&mut vm, hp_ptr);

    // Existence and key-only operations must not call hooks.get.
    let probe = compile_source(
        r#"
        const keys = Object.keys(hp);
        const forIn = [];
        for (const k in hp) forIn.push(k);
        const ok = keys.join(',') === 'a,b'
            && forIn.join(',') === 'a,b'
            && ('a' in hp) && !('missing' in hp)
            && Object.hasOwn(hp, 'a') && Object.hasOwn(hp, 'hidden') && !Object.hasOwn(hp, 'missing')
            && Object.prototype.hasOwnProperty.call(hp, 'a')
            && Object.prototype.propertyIsEnumerable.call(hp, 'a')
            && !Object.prototype.propertyIsEnumerable.call(hp, 'hidden')
            && !Object.prototype.propertyIsEnumerable.call(hp, 'missing');
        globalThis.__probeOk = ok ? 1 : 0;
        "#,
        &CompileOptions::default(),
    )
    .expect("compile probe");
    vm.run_module(probe).expect("run probe");
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    let a_ok = vm.roots.atoms.intern("__probeOk");
    assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_ok).as_f64(), Some(1.0));
    assert_eq!(state.borrow().reads, 0, "enumeration/existence must not call hooks.get");

    // Value-reading operations must call hooks.get once per enumerable key.
    let read_ops = compile_source(
        r#"
        const vals = Object.values(hp);
        const ents = Object.entries(hp);
        const assigned = Object.assign({}, hp);
        const spread = { ...hp };
        const { a: first, ...rest } = hp;
        globalThis.__readOk = (vals.join(',') === '10,20'
            && ents.length === 2 && ents[0][0] === 'a' && ents[1][1] === 20
            && assigned.a === 10 && assigned.b === 20 && assigned.hidden === undefined
            && spread.a === 10 && spread.b === 20 && spread.hidden === undefined
            && first === 10 && rest.b === 20 && rest.a === undefined) ? 1 : 0;
        "#,
        &CompileOptions::default(),
    )
    .expect("compile read ops");
    vm.run_module(read_ops).expect("run read ops");
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    let a_rok = vm.roots.atoms.intern("__readOk");
    assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a_rok).as_f64(), Some(1.0));
    // values(2) + entries(2) + assign(2) + spread(2) + destructure(1 for `a`, 1 for `...rest` `b`) = 10
    assert_eq!(state.borrow().reads, 10, "each enumerable read op should invoke hooks.get once per key");

    // Interrupt abort and deadline inside hooks.has and hooks.own_prop_enumerable stop loops immediately.
    let has_loop = compile_source("for (let i = 0; i < 100; i++) void ('a' in hp);", &CompileOptions::default())
        .expect("compile has loop");
    let enum_loop = compile_source(
        "for (let i = 0; i < 100; i++) Object.prototype.propertyIsEnumerable.call(hp, 'a');",
        &CompileOptions::default(),
    )
    .expect("compile enum loop");

    let handle = InterruptHandle::new();
    vm.set_interrupt_handle(Some(handle.clone()));
    state.borrow_mut().hook_abort_on_call = Some(handle.clone());
    state.borrow_mut().native_calls = 0;
    let err = vm.run_module(has_loop.clone()).expect_err("has abort");
    assert!(matches!(err, crate::VmError::BudgetExceeded));
    assert_eq!(state.borrow().native_calls, 1);

    handle.clear();
    state.borrow_mut().native_calls = 0;
    let err = vm.run_module(enum_loop.clone()).expect_err("enum abort");
    assert!(matches!(err, crate::VmError::BudgetExceeded));
    assert_eq!(state.borrow().native_calls, 1);

    handle.clear();
    vm.set_interrupt_handle(None);
    state.borrow_mut().hook_abort_on_call = None;
    state.borrow_mut().hook_deadline_on_call = true;
    state.borrow_mut().native_calls = 0;
    let err = vm.run_module(has_loop).expect_err("has deadline");
    assert!(matches!(err, crate::VmError::BudgetExceeded));
    assert_eq!(state.borrow().native_calls, 1);

    vm.set_deadline(None);
    state.borrow_mut().native_calls = 0;
    let err = vm.run_module(enum_loop).expect_err("enum deadline");
    assert!(matches!(err, crate::VmError::BudgetExceeded));
    assert_eq!(state.borrow().native_calls, 1);
}
