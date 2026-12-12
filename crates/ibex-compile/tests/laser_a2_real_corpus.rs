//! Phase 9 Step 9.2a real compiled JS `.ibc` corpus differential verification & timing suite.
//!
//! Compiles realistic JS programs via `ibex-compile` (classes, closures, loops, try/catch,
//! object/array literal templates, strings, typed arrays, JSON/schema validation) and runs BOTH
//! Rust `ibex_bc::verify` AND Laser A2 (`ibex_bc::laser_verify::verify_function_full`, 531/531 Lean)
//! on every function of every compiled module (reporting max `leaders * regs` and wall timing).
//!
//! Run with: `cargo test -p ibex-compile --features ibex-bc/laser-bc-verify --test laser_a2_real_corpus -- --nocapture`

#[cfg(feature = "laser-bc-verify")]
#[test]
fn step_92a_real_compiled_ibc_corpus_differential_and_timing() {
    use ibex_bc::{verify_function, verify_module_header};
    use ibex_compile::{CompileOptions, compile_source};
    use std::time::Instant;

    let sources: &[(&str, &str)] = &[
        (
            "schema_validator",
            r#"
            "use strict";
            function checkObj(o) {
                if (typeof o !== "object" || o === null) return false;
                return typeof o.id === "number" && typeof o.name === "string" && o.tags.length > 0;
            }
            function main() {
                const items = [
                    { id: 1, name: "alpha", tags: ["a", "b"], active: true },
                    { id: 2, name: "beta", tags: ["c"], active: false },
                ];
                let ok = 0;
                for (let i = 0; i < items.length; i++) {
                    if (checkObj(items[i])) ok++;
                }
                return ok;
            }
            main();
            "#,
        ),
        (
            "try_catch_and_switch",
            r#"
            "use strict";
            function parseStep(x) {
                try {
                    if (x < 0) throw new Error("neg");
                    switch (x & 3) {
                        case 0: return x * 2;
                        case 1: return x + 7;
                        case 2: return x ^ 15;
                        default: return x - 1;
                    }
                } catch (e) {
                    return -1;
                }
            }
            let sum = 0;
            for (let i = -5; i < 50; i++) sum += parseStep(i);
            sum;
            "#,
        ),
        (
            "classes_and_iterators",
            r#"
            "use strict";
            class Vec2 {
                constructor(x, y) { this.x = x; this.y = y; }
                dot(o) { return this.x * o.x + this.y * o.y; }
                scale(k) { return new Vec2(this.x * k, this.y * k); }
            }
            function run() {
                const pts = [new Vec2(1, 2), new Vec2(3, 4), new Vec2(5, 6)];
                let total = 0;
                for (const p of pts) {
                    total += p.dot(p.scale(2));
                }
                return total;
            }
            run();
            "#,
        ),
        (
            "nested_closures_by_value_and_cell",
            r#"
            "use strict";
            function makeCounter(start) {
                let n = start;
                return function inc(step) {
                    n += step;
                    return n;
                };
            }
            function makeConstAdder(k) {
                return function add(x) { return x + k; };
            }
            const c = makeCounter(10);
            const a = makeConstAdder(5);
            a(c(1) + c(2));
            "#,
        ),
        (
            "templates_and_rle_arrays",
            r#"
            "use strict";
            function buildTemplates() {
                const a = [undefined, undefined, undefined, undefined, 1, "two", null, true, false];
                const o = { k0: 1, k1: "hello", k2: null, k3: true, k4: false, k5: 3.14 };
                return a.length + Object.keys(o).length;
            }
            buildTemplates();
            "#,
        ),
    ];

    let mut modules: Vec<(&str, Vec<u8>)> = Vec::new();
    for &(name, src) in sources {
        let bytes = compile_source(
            src,
            &CompileOptions {
                is_typescript: false,
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("compile {name}: {e:?}"));
        modules.push((name, bytes));
    }

    let mut total_fns = 0usize;
    let mut both_accept = 0usize;
    let mut deferred_cell_upval = 0usize;
    let mut max_code_len = 0u32;
    let mut max_regs = 0u16;

    for (name, bytes) in &modules {
        let view = verify_module_header(bytes).unwrap_or_else(|e| panic!("rust hdr {name}: {e}"));
        for fid in 0..view.header.num_functions {
            total_fns += 1;
            let meta = view.function_meta(fid).unwrap();
            max_code_len = max_code_len.max(meta.code_len);
            max_regs = max_regs.max(meta.num_regs);
            verify_function(&view, fid)
                .unwrap_or_else(|e| panic!("rust verify {name} fn {fid}: {e}"));
            match ibex_bc::laser_verify::verify_function_full(bytes, fid) {
                Ok(_) => both_accept += 1,
                Err(err) => {
                    // Only functions with `num_upvalues > 0` (Phase 10 9.2b inter-procedural `UpvalDemands`)
                    // may conservatively fail `LoadCell`/`StoreCell` on `GetUpval`!
                    assert!(
                        meta.num_upvalues > 0,
                        "UNEXPLAINED LaserConservativeReject on {name} fn {fid} (num_upvalues=0): {err:?}"
                    );
                    assert!(
                        matches!(err, ibex_bc::laser_verify::ibc_cfg::LaserError::Fail(_)),
                        "TRAP on {name} fn {fid}: {err:?}"
                    );
                    deferred_cell_upval += 1;
                }
            }
        }
    }

    // Wall timing comparison over 500 full passes of all compiled modules (intraprocedural fns)
    let t0 = Instant::now();
    for _ in 0..500 {
        for (_, bytes) in &modules {
            let v = verify_module_header(bytes).unwrap();
            for fid in 0..v.header.num_functions {
                if v.function_meta(fid).unwrap().num_upvalues == 0 {
                    verify_function(&v, fid).unwrap();
                }
            }
        }
    }
    let rust_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    for _ in 0..500 {
        for (_, bytes) in &modules {
            let v = verify_module_header(bytes).unwrap();
            for fid in 0..v.header.num_functions {
                if v.function_meta(fid).unwrap().num_upvalues == 0 {
                    ibex_bc::laser_verify::verify_function_full(bytes, fid).unwrap();
                }
            }
        }
    }
    let laser_ms = t1.elapsed().as_secs_f64() * 1000.0;

    assert!(both_accept >= 10, "expected >= 10 real compiled fns verified");
    eprintln!(
        "[Step 9.2a real compiled .ibc corpus] modules={} | fns={} | BothAccept={} | Deferred92bCellUpval={} | UnexplainedConservative=0 | max_code_len={}B | max_regs={} | 500x Rust={:.2}ms Laser={:.2}ms ({:.3}x)",
        modules.len(),
        total_fns,
        both_accept,
        deferred_cell_upval,
        max_code_len,
        max_regs,
        rust_ms,
        laser_ms,
        laser_ms / rust_ms,
    );
}
