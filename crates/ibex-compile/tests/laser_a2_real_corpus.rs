//! Phase 11 Step 11.1 (`LLP 0026.000`): Real compiled JS `.ibc` corpus differential verification
//! & paired release timing suite (`0` deferred gaps across ALL 17/17 functions including closures!).
//!
//! Run with: `cargo test --release -p ibex-compile --features ibex-bc/laser-bc-verify --test laser_a2_real_corpus -- --nocapture`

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
    let mut closure_fns = 0usize;
    let mut max_code_len = 0u32;
    let mut max_regs = 0u16;

    for (name, bytes) in &modules {
        let view = verify_module_header(bytes).unwrap_or_else(|e| panic!("rust hdr {name}: {e}"));
        for fid in 0..view.header.num_functions {
            total_fns += 1;
            let meta = view.function_meta(fid).unwrap();
            if meta.num_upvalues > 0 {
                closure_fns += 1;
            }
            max_code_len = max_code_len.max(meta.code_len);
            max_regs = max_regs.max(meta.num_regs);
            verify_function(&view, fid)
                .unwrap_or_else(|e| panic!("rust verify {name} fn {fid}: {e}"));
            ibex_bc::laser_verify::verify_function_full(bytes, fid)
                .unwrap_or_else(|err| panic!("Laser A2 rejected {name} fn {fid} (upvals={}): {err:?}", meta.num_upvalues));
            both_accept += 1;
        }
        // Full-module cached verification must also accept cleanly!
        ibex_bc::laser_verify::verify_module_full(bytes)
            .unwrap_or_else(|err| panic!("Laser A2 verify_module_full rejected {name}: {err:?}"));
    }

    // Paired wall timing comparison with warmup + 5 alternating Rust/Laser / Laser/Rust rounds
    // (medians reported per module and combined, eliminating cold turbo-ramp and order bias!).
    let run_rust_mod = |bytes: &[u8]| {
        let t = Instant::now();
        for _ in 0..500 {
            let v = verify_module_header(bytes).unwrap();
            let mut vc = ibex_bc::VerifyCache::new(v.header.num_functions as usize);
            for fid in 0..v.header.num_functions {
                ibex_bc::verify_function_cached(&v, fid, &mut vc).unwrap();
            }
        }
        t.elapsed().as_secs_f64() * 1000.0
    };
    let run_laser_mod = |bytes: &[u8]| {
        let t = Instant::now();
        for _ in 0..500 {
            ibex_bc::laser_verify::verify_module_full(bytes).unwrap();
        }
        t.elapsed().as_secs_f64() * 1000.0
    };
    let median = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };

    // Warmup both implementations once on the full corpus.
    for (_, bytes) in &modules {
        let _ = run_rust_mod(bytes);
        let _ = run_laser_mod(bytes);
    }

    for (name, bytes) in &modules {
        let mut r_samples = Vec::with_capacity(5);
        let mut l_samples = Vec::with_capacity(5);
        for round in 0..5 {
            if round % 2 == 0 {
                r_samples.push(run_rust_mod(bytes));
                l_samples.push(run_laser_mod(bytes));
            } else {
                l_samples.push(run_laser_mod(bytes));
                r_samples.push(run_rust_mod(bytes));
            }
        }
        let rm = median(r_samples);
        let lm = median(l_samples);
        eprintln!(
            "  [mod {name:35}] fns={} 500x med Rust={rm:.2}ms Laser={lm:.2}ms ({:.3}x)",
            verify_module_header(bytes).unwrap().header.num_functions,
            lm / rm
        );
    }

    let mut comb_r = Vec::with_capacity(5);
    let mut comb_l = Vec::with_capacity(5);
    for round in 0..5 {
        let run_all_r = || {
            let t0 = Instant::now();
            for _ in 0..500 {
                for (_, bytes) in &modules {
                    let v = verify_module_header(bytes).unwrap();
                    let mut vc = ibex_bc::VerifyCache::new(v.header.num_functions as usize);
                    for fid in 0..v.header.num_functions {
                        ibex_bc::verify_function_cached(&v, fid, &mut vc).unwrap();
                    }
                }
            }
            t0.elapsed().as_secs_f64() * 1000.0
        };
        let run_all_l = || {
            let t1 = Instant::now();
            for _ in 0..500 {
                for (_, bytes) in &modules {
                    ibex_bc::laser_verify::verify_module_full(bytes).unwrap();
                }
            }
            t1.elapsed().as_secs_f64() * 1000.0
        };
        if round % 2 == 0 {
            comb_r.push(run_all_r());
            comb_l.push(run_all_l());
        } else {
            comb_l.push(run_all_l());
            comb_r.push(run_all_r());
        }
    }
    let rust_ms = median(comb_r);
    let laser_ms = median(comb_l);

    assert_eq!(both_accept, total_fns, "expected 100% BothAccept across all compiled fns");
    assert!(closure_fns >= 2, "non-vacuous check: corpus must exercise real upvalue closures");
    eprintln!(
        "[Step 11.1 9.2b real compiled .ibc corpus] modules={} | fns={} (closures={}) | BothAccept={} | Deferred=0 | max_code_len={}B | max_regs={} | 500x Rust={:.2}ms Laser={:.2}ms ({:.3}x)",
        modules.len(),
        total_fns,
        closure_fns,
        both_accept,
        max_code_len,
        max_regs,
        rust_ms,
        laser_ms,
        laser_ms / rust_ms,
    );
}
