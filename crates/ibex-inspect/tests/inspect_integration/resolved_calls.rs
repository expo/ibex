//! @ref LLP 0037.000#33 — count resolved calls once, including after warmup.
use super::{Profiler, ProfilerConfig, Vm, VmConfig, compile_named};

fn profile(ibc: &[u8]) -> ibex_aot::PgoFeedback {
    let mut control = Vm::new(VmConfig::default()).unwrap();
    control.run_module(ibc.to_vec()).unwrap();
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let config = ProfilerConfig {
        record_calls: true,
        record_cpu: false,
        record_fuel: false,
        ..ProfilerConfig::default()
    };
    Profiler::attach(&mut vm, config);
    assert!(vm.profiler.is_none());
    vm.run_module(ibc.to_vec()).unwrap();
    let mut buf = Vec::new();
    Profiler::detach(&mut vm)
        .unwrap()
        .write_pgo_call_feedback(&mut buf)
        .unwrap();
    assert!(vm.profiler_sink().is_none());
    assert_eq!(vm.fuel_spent(), control.fuel_spent());
    ibex_aot::parse_pgo_feedback(std::str::from_utf8(&buf).unwrap()).unwrap()
}

#[test]
fn resolved_calls_count_once_and_do_not_change_getter_fuel() {
    let ibc = compile_named(
        "resolved.js",
        r#"
        let reads = 0, binding = 9;
        const a = [2];
        function leaf(x, y) { return x * y }
        function other(x, y) { return x + y }
        function once(f, x, y) { return f(x, y) }
        function mixed(f, x, y) { return f(x, y) }
        function native(f, x, y) { return f(x, y) }
        function method(o) { return o.f(3, 4) }
        const obj = {get f() { ++reads; return leaf }};
        const exports = {get cell() { return binding }, get index() { return a[0] }};
        binding++;
        once(leaf, 1, 2);
        mixed(leaf, 1, 2); mixed(other, 1, 2); mixed(leaf, 1, 2);
        native(Math.max, 1, 2); native(leaf, 1, 2);
        const v = Object.values(exports);
        if (method(obj) + method(obj) !== 24 || reads !== 2 || v[0] !== 10 || v[1] !== 2)
            throw Error('unexpected getter');
    "#,
    );
    let fb = profile(&ibc);
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    for (name, hits) in [("once", 1), ("mixed", 0), ("native", 0), ("method", 2)] {
        let fid = id(name);
        let code = view
            .function_code(&view.function_meta(fid).unwrap())
            .unwrap();
        let insts = ibex_bc::decode::decode_all(code).unwrap();
        let call = &insts[insts.len() - 2];
        let pc = (call.pc + call.len - 1) as u32;
        let expected = (hits != 0).then(|| (id("leaf"), hits));
        assert_eq!(fb.mono_calls.get(&(fid, pc)).copied(), expected, "{name}");
    }
}

#[test]
fn warm_calls_keep_recording_all_arities_and_receivers() {
    let ibc = compile_named(
        "warm.js",
        r#"
        function a() { return 1 }
        function b(x) { return x + 1 }
        function c(x,y) { return x + y }
        function d(x,y,z) { return x + y + z }
        function hot(o, f, g, h, k) {
            let sum = 0;
            for (let i = 0; i < 10000; ++i) {
                sum += f() + g(1) + h(1,2) + k(1,2,3)
                    + o.a() + o.b(1) + o.c(1,2) + o.d(1,2,3);
            }
            return sum;
        }
        if (hot({a,b,c,d}, a, b, c, d) !== 240000) throw Error("bad sum");
        "#,
    );
    let fb = profile(&ibc);
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let hot = (0..view.header.num_functions)
        .find(|&i| {
            view.string_to_rust(view.function_meta(i).unwrap().name_str)
                .as_deref()
                == Some("hot")
        })
        .unwrap();
    let mut sites: Vec<_> = fb
        .mono_calls
        .iter()
        .filter_map(|(&(fid, pc), &target)| (fid == hot).then_some((pc, target)))
        .collect();
    sites.sort_unstable();
    assert_eq!(sites.len(), 8);
    for ((_, (callee, count)), name) in sites.into_iter().zip(["a", "b", "c", "d"].repeat(2)) {
        let meta = view.function_meta(callee).unwrap();
        assert_eq!(view.string_to_rust(meta.name_str).as_deref(), Some(name));
        assert_eq!(count, 10000, "{name}");
    }
}

#[test]
fn recorded_string_writer_includes_all_calls_after_the_first_append() {
    let ibc = compile_named(
        "writer.js",
        r#"
        let total = "";
        function push(x) { if (x !== null) total += x; return true }
        function flush(destination, chunks, i) {
            for (; i < chunks.length - 1; ++i) destination.push(chunks[i]);
            return i;
        }
        const chunks = [];
        for (let i = 0; i < 10001; ++i) chunks.push("word");
        flush({push}, chunks, 0);
        if (total.length !== 40000) throw Error("lost chunk");
        "#,
    );
    let fb = profile(&ibc);
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let writer = fb.mono_calls.values().find(|&&(id, _)| {
        let meta = view.function_meta(id).unwrap();
        view.string_to_rust(meta.name_str).as_deref() == Some("push")
    });
    assert_eq!(writer.map(|&(_, count)| count), Some(10_000));
}
