//! `.call` and bound functions cost the same on cold, warm and resumed paths.
use crate::{RunOutcome, Vm, VmConfig};

#[test]
fn forwarded_call_cost_is_independent_of_the_path() {
    let code = ibex_compile::compile_source(
        r#"
        let runs = 0;
        function add(a, b) { ++runs; return this.n + (a | 0) + (b | 0); }
        const o = { n: 1 }, bound = add.bind(o, 2);
        function call(f, i) { return f.call(o, 1, i); }
        function callBound(i) { return bound(i); }
        function C() {}
        C.prototype.m = function () { ++runs; return 1; };
        function callMethod(c) { const f = c.m; return f.call(c); }
        const c = new C();
        let sum = 0;
        for (let i = 0; i < 10; ++i) {
            if (i === 5) C.prototype.m = function () { ++runs; return 3; };
            sum += call(add, i) + callBound(i) + callMethod(c);
        }
        globalThis.answer = sum * 100 + runs;
        "#,
        &ibex_compile::CompileOptions::default(),
    )
    .unwrap();
    // 30 calls, 30 forwarded calls, one constructor and 9 loop backedges.
    const TICKS: u64 = 70;
    for stress in [false, true] {
        for step in [1, 2, 7, u64::MAX] {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: step,
                ..VmConfig::default()
            })
            .unwrap();
            vm.heap.gc_stress = stress;
            vm.state.gc_stress = u32::from(stress);
            let mut result = vm.run_module_stepped(code.clone()).unwrap();
            while matches!(result, RunOutcome::OutOfFuel) {
                result = vm.resume_with_fuel(step).unwrap();
            }
            assert_eq!(vm.get_global("answer").as_f64(), Some(16_030.0));
            assert_eq!(vm.fuel_spent(), TICKS, "stress={stress} step={step}");
        }
    }
}
