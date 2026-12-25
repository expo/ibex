//! @ref LLP 0037.000#83 — a profiled register entry still owns an ordinary guest continuation.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
fn register_bridge_rechecks_target_and_resumes_effectful_child() {
    let ibc = compile_ts(
        r#"
        function update(s, n, tag) {
            s.calls++;
            for (let i = 0; i < n; ++i) s.last = { sum: s.last.sum + tag };
            if (n < 0) throw tag;
            return s.last.sum;
        }
        function other(s, n, tag) { s.last.sum += n; return -tag; }
        function invoke(fn, s, n) {
            const keep = { before: s.calls };
            try { return fn(s, n, 4) + keep.before; }
            catch (e) { return keep.before - e; }
        }
        const s = { calls: 0, last: { sum: 0 } };
        const a = invoke(update, s, 31);
        const b = invoke(update, s, -1);
        const c = invoke(other, s, 2);
        const d = invoke(update, s, 3);
        console.log(a, b, c, d, s.calls, s.last.sum);
    "#,
    );
    let (expected, fuel) = run_interpreted(&ibc);
    assert_eq!(expected, "124 -3 -2 140 3 138");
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
    let (caller, target) = (id("invoke"), id("update"));
    let f = analyze_function(&view, caller).unwrap();
    let call = f
        .insts
        .iter()
        .find(|i| {
            matches!(
                i.op,
                DecodedOp::Call3 { .. } | DecodedOp::Call { argc: 3, .. }
            )
        })
        .unwrap();
    let hash = ibex_aot::fnv1a64(&ibc);
    let mut profile = ibex_aot::PgoFeedback {
        module_hash: hash,
        ..Default::default()
    };
    profile
        .mono_calls
        .insert((caller, (call.pc + call.len - 1) as u32), (target, 4096));
    let opts = EmitOptions {
        pgo_feedback: Some(Arc::new(profile)),
        ordinary: true,
        ..Default::default()
    };
    let code = emit_c_module_with_options(&ibc, &opts).unwrap();
    // Count live entries, including the throwing one, so inlining or falling back cannot hide a miss.
    let site = format!(
        "AotRes pair={}_fn_{target}_reg(vm,fp,_cv,",
        opts.symbol_prefix
    );
    assert_eq!(code.matches(&site).count(), 1);
    let trace = code.replace(&site, &format!("fputs(\"bridge\\n\", stderr); {site}"));
    let dir = TempDir::new("register_bridge");
    let bin = dir.path().join("bridge").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        hash,
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    for (step, stress) in [(0, "0"), (0, "1"), (1, "0"), (11, "0"), (17, "1")] {
        let mut cmd = Command::new(&bin);
        if step != 0 {
            cmd.arg("--step-fuel").arg(step.to_string());
        }
        let result = cmd
            .env("IBEX_GC_STRESS", stress)
            .arg("--print-fuel")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success() && !err.contains("runtime error"),
            "{err}"
        );
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            expected,
            "{err}"
        );
        assert_eq!(parse_fuel(&err), (fuel, fuel.checked_div(step)), "{err}");
        let hits = err.lines().filter(|&line| line == "bridge").count();
        if step == 0 && stress == "0" {
            assert_eq!(hits, 3, "{err}");
        } else if step == 11 {
            // This grant runs out within the first update loop after several visible writes.
            assert!(hits > 0, "{err}");
        }
    }
}
