use super::*;

const MARKER: &str = "/* guarded typed suffix */";

#[test]
fn typed_suffix_checks_views_once_and_stops_at_control_flow() {
    let emit = |src| ibex_aot::emit_c_module(&compile_js(src)).unwrap();
    let c = emit(
        "function blend(a,b,dst) {
            const out = dst ?? new Float64Array(4);
            out[0] = a[0] + b[1]; out[1] = a[1] - b[0];
            out[2] = a[2] * b[3]; out[3] = a[511] / b[2];
            return out;
        }",
    );
    let (_, code) = c.split_once(MARKER).expect("missing guarded suffix");
    let (fast, slow) = code.split_once("} while (0);").unwrap();
    let (guards, _) = fast.split_once("_ta_hoist_load(").unwrap();
    assert_eq!(guards.matches("_ta_hoist_resolve(").count(), 3);
    assert!(guards.contains("_len <= 511u"));
    assert_eq!(fast.matches("_ta_hoist_load(").count(), 8);
    assert_eq!(fast.matches("_ta_hoist_store(").count(), 4);
    assert!(slow.contains("ibex_slow_get_by_val("));

    // Both blocks together would qualify. Starting before the jump would
    // perform a store that is skipped on one of the paths.
    let branched = emit(
        "function branch(a,b,yes) {
            if (yes) b[0] = a[0]; b[1] = a[1]; b[2] = a[2]; b[3] = a[3];
        }",
    );
    assert!(!branched.contains(MARKER));
    let effect = emit(
        "function call(a,b,f) {
            b[0] = a[0]; b[1] = a[1]; f(); b[2] = a[2]; b[3] = a[3];
        }",
    );
    assert!(!effect.contains(MARKER));

    // Including a receiver in the store's number operands must disqualify
    // the region, even when the value and the object share a register.
    let self_store = emit(
        "function selfStore(a,b) {
            b[0] = a[0]; b[1] = a[1]; b[2] = a[2]; b[3] = a[3]; b[4] = b;
        }",
    );
    assert!(!self_store.contains(MARKER));
    let many = emit(
        "function many(a,b,c,d,e) {
            a[0] = b[0]; a[1] = c[1]; a[2] = d[2]; a[3] = e[3];
        }",
    );
    assert!(!many.contains(MARKER));
}

#[test]
fn typed_suffix_aliases_fallback_captures_and_fuel() {
    let mut src = String::from(
        r#"
        function transform(a, dst, bias) {
            const b = dst ?? new Float64Array(4);
            b[0] = a[0] * 2;
            b[1] = a[1] + 1;
            b[2] = a[2] - bias;
            b[3] = a[3] / 2;
            return b;
        }
        function captured(k) {
            return function(a,b) {
                b[0] = a[0]; b[1] = a[1]; b[2] = a[2]; b[3] = a[3] + k;
            };
        }
        const x = new Float64Array([2,3,4,5,6]);
        const y = x.subarray(1);
        print(transform(x, y, 2) === y, x.join());
        print(transform(y, x, 1).join());
        print(transform(y, y, 1).join());
        captured(17)(x, y);
        print(y.join());
        const bad = new Float64Array([-0, 0, Infinity, 0]);
        const bits = new Uint32Array(bad.buffer);
        bits[6] = 1; bits[7] = 0xfffe0000;
        const z = transform(bad, undefined, Infinity);
        const words = new Uint32Array(z.buffer);
        print(1 / z[0], z[2], z[3], words[5], words[7]);
        // A late conversion sees earlier writes exactly once. The first
        // store would change its own input if a partial fast path replayed.
        const bias = { valueOf() { print("convert", x[0]); return 3; } };
        print(transform(x, x, bias).join());
        print(transform(x, x.subarray(0, 3), 1).join());
        print(transform(x.subarray(0, 3), y, 1).join());
        print(transform(x, new Uint8Array(4), 1).join());
        print(transform([1,2,3,4], [], 1).join());
        const ab = new ArrayBuffer(32, {maxByteLength: 64});
        const growing = new Float64Array(ab);
        print(transform(x, growing, 1).join());
        ab.resize(16);
        print(transform(growing, y, 1).join());
        ab.transfer();
        print(transform(growing, y, 1).join());
        const source = { 0: 1, 1: 2, get 2() { throw 42; }, 3: 4 };
        try { transform(source, y, 1); } catch (e) { print("caught", e, y.join()); }
        const sink = new Proxy({}, {
            set(t,k,v) { print(k,v); return true; }
        });
        transform(x, sink, 2);
        "#,
    );
    // Keep more than 48 temporaries live to exercise frame-backed code and
    // return a numeric result after writing through a checked view.
    src.push_str("function wide(a) {");
    for i in 0..50 {
        src.push_str(&format!("const t{i} = a[{i}];"));
    }
    let sum = (0..50)
        .map(|i| format!("t{i}"))
        .collect::<Vec<_>>()
        .join("+");
    src.push_str(&format!(
        "a[0] = {sum}; return a[0]; }} print(wide(new Float64Array(50).fill(2)));"
    ));
    let ibc = compile_js(&src);
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(c.matches(MARKER).count(), 3);
    let (expected, fuel) = run_interpreted(&ibc);
    assert!(expected.contains("2,4,5,3,1.5"), "{expected}");
    assert!(expected.ends_with("100"), "{expected}");
    assert_suffix_execution(&ibc, &expected, fuel);
}

fn assert_suffix_execution(ibc: &[u8], expected: &str, fuel: u64) {
    let dir = TempDir::new("typed_suffix");
    let bin = compile_resume_binary(ibc, &dir);
    for (step, stress) in [
        (None, false),
        (Some("1"), false),
        (Some("9"), false),
        (None, true),
    ] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        if stress {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "step={step:?} stress={stress} {err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        let (spent, pauses) = parse_fuel_from_stderr(&err);
        assert_eq!(spent, fuel);
        if step.is_some() {
            assert!(pauses.unwrap() > 0);
        }
    }
}

#[test]
fn computed_suffix_defers_all_writes_until_the_last_index_is_safe() {
    let src = r#"
        function combine(x, y, i, o, last) {
            const a = x[i], b = x[i+1], c = x[i+2], d = x[i+3];
            y[o] = a + 1;
            y[o+1] = a + b;
            y[2] = c - b;
            y[last] = d - a;
            return y;
        }
        const samples = new Float64Array([2,3,4,5,6]);
        print(combine(samples, samples.subarray(1), -0, 0, 3).join());
        for (const k of [0, 3, 4, 4.5, -1, -0, NaN, Infinity, 4294967296]) {
            const a = new Float64Array([2,3,4,5]);
            // A late miss after a write would increment a[0] twice on replay.
            print(combine(a,a,0,0,k).join());
        }
        const seen = new Float64Array([2,3,4,5]);
        const key = { toString() { print("late", seen.join()); return "3"; } };
        print(combine(seen,seen,0,0,key).join());
        print(combine(samples,seen,1.5,0,3).join());
    "#;
    let ibc = compile_js(src);
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    let (_, fast) = c.split_once(MARKER).unwrap();
    let (fast, _) = fast.split_once("} while (0);").unwrap();
    let (guards, stores) = fast.split_once("_ta_hoist_store(").unwrap();
    assert_eq!(guards.matches("_ta_hoist_load(").count(), 4);
    assert_eq!(stores.matches("_ta_hoist_store(").count(), 3);
    assert!(!stores.contains("break;"));
    let (expected, fuel) = run_interpreted(&ibc);
    assert!(expected.contains("late 3,5,1,5"), "{expected}");
    assert_suffix_execution(&ibc, &expected, fuel);

    // A read after a pending write could observe it through another view.
    let interleaved = src.replace("d - a", "x[i] - a");
    let c = ibex_aot::emit_c_module(&compile_js(&interleaved)).unwrap();
    assert!(!c.contains(MARKER));
}

#[test]
fn typed_arguments_publish_only_after_the_last_read_and_call_once() {
    let src = include_str!("../fixtures/typed_arguments.js");
    let ibc = compile_js(src);
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    let marker = "/* guarded typed arguments */";
    let (_, block) = c.split_once(marker).expect("missing argument guards");
    let (fast, _) = block.split_once("goto typed_args_done;").unwrap();
    assert_eq!(fast.matches("_ta_hoist_load(").count(), 12);
    assert!(fast.contains("_kind != 6u") && fast.contains("_kind != 8u"));
    assert!(!fast.contains("_ta_hoist_store("));
    let (expected, fuel) = run_interpreted(&ibc);
    assert_eq!(expected, "73 2\nNaN 4\nNaN 6\n85 8\n89 10 2\nstop 10");
    assert_suffix_execution(&ibc, &expected, fuel);

    // No region can cross this store. Only four reads remain on its far side.
    let split = src.replace("xy[c*2],", "(xy[0]=7,xy[c*2]),");
    let c = ibex_aot::emit_c_module(&compile_js(&split)).unwrap();
    assert!(!c.contains(marker));
}
