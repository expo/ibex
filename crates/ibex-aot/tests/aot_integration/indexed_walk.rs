use super::{assert_selected_fuel_parity, compile_js};

#[test]
fn indexed_buffer_walk_preserves_side_exits_calls_and_fuel() {
    let src = include_str!("../fixtures/indexed_walk.js");
    let ibc = compile_js(src);
    let compiled = ibex_aot::emit_c_module(&ibc).unwrap();
    let marker = "/* read-only indexed buffer walk */";
    assert_eq!(compiled.matches(marker).count(), 3);
    let write = src.replace(
        "const value = weights[pos];",
        "weights[pos] = 1; const value = weights[pos];",
    );
    assert_eq!(
        ibex_aot::emit_c_module(&compile_js(&write))
            .unwrap()
            .matches(marker)
            .count(),
        2
    );
    let expected =
        "14|14|14|14|NaN|61|20|1|13|3|changed|4|866|14|NaN|7|5|5|Infinity|NaN|17|NaN|41|NaN|NaN|58";
    assert_selected_fuel_parity(&ibc, &[b"walk", b"scored", b"mixed"], &[(&[], expected)]);
}

#[test]
fn mixed_unsigned_double_chunks_preserve_order_conversions_overlap_and_fuel() {
    let ibc = compile_js(
        r#"
        function copy(out, input, n) {
            for (let i = 0; i < n; i++) out[i] = input[i];
        }
        function sum(a, b, n) {
            let s = 0;
            for (let i = 0; i < n; i++) s += a[i] + b[i];
            return s;
        }
        const words = new Uint32Array(8), doubles = new Float64Array(8);
        copy(words, new Float64Array([-1.5, 2147483649.25, 4294967297, NaN,
            Infinity, -Infinity, 3.5, 7]), 8);
        copy(doubles, words, 8);
        console.log(doubles.join("|"));
        const zeros = new Uint32Array(8);
        const cancels = new Float64Array([1e30, 1, -1e30, 2, 1e30, 3, -1e30, 4]);
        console.log(sum(zeros, cancels, 8), sum(cancels, zeros, 8));
        const shared = new Float64Array([1, 2, 3, 4, 5, 6, 7, 8]);
        const tail = new Uint32Array(shared.buffer, 32, 8);
        copy(tail, shared, 8);
        console.log(tail.join("|"));
    "#,
    );
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    for pair in ["0x68u", "0x86u"] {
        assert_eq!(c.matches(&format!("_mpair == {pair}")).count(), 2);
        assert_eq!(c.matches(&format!("case {pair}:")).count(), 2);
    }
    let expected = "4294967295|2147483649|1|0|0|0|3|7\n4 4\n1|2|3|4|0|0|0|8";
    assert_selected_fuel_parity(&ibc, &[b"copy", b"sum"], &[(&[], expected)]);
}

// @ref LLP 0037.000#67 — only prefer the scan when its entire
// no-effect path survives recognition and liveness checks.
#[cfg(feature = "linked-regions")]
#[test]
fn prefer_proved_scan_to_the_typed_loop() {
    if std::env::var("IBEX_AOT_IBEX4_PRIORITY").as_deref() != Ok("scan") {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "indexed_walk::prefer_proved_scan_to_the_typed_loop"])
            .env("IBEX_AOT_IBEX4_PRIORITY", "scan")
            .output()
            .unwrap();
        assert!(
            run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"),
            "{run:?}"
        );
        return;
    }
    let src = include_str!("../fixtures/nullish_walk.js");
    let ibc = compile_js(src);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(code.matches(" = ibex_nullish_slots(cage,").count(), 1);
    assert!(!code.contains("unsigned _tries_f"));
    let changed = src.replace("states[i] === null", "states[i] === undefined");
    let code = ibex_aot::emit_c_module(&compile_js(&changed)).unwrap();
    assert!(!code.contains(" = ibex_nullish_slots(cage,"));
    assert!(code.contains("unsigned _tries_f"));
    nullish_slots_preserve_callbacks_holes_and_backedge_fuel();
    nullish_slots_preserve_identity_and_second_read();
}

#[test]
fn nullish_slots_preserve_callbacks_holes_and_backedge_fuel() {
    let source = include_str!("../fixtures/nullish_walk.js");
    let ibc = compile_js(source);
    let site = " = ibex_nullish_slots(cage,";
    assert_eq!(
        ibex_aot::emit_c_module(&ibc).unwrap().matches(site).count(),
        1
    );
    for changed in [
        source.replace("states[i] === null", "states[i] === undefined"),
        source.replace("entries[i]?.apply", "entries[i + 1]?.apply"),
        source.replace("i++)", "i += 2)"),
    ] {
        let c = ibex_aot::emit_c_module(&compile_js(&changed)).unwrap();
        assert!(!c.contains(site));
    }
    let expected = "late late first first\nundefined\nlate true first-getter\nundefined true true";
    assert_selected_fuel_parity(
        &ibc,
        &[b"walk"],
        &[(&[], expected), (&["--no-lockdown"], expected)],
    );
}

// @ref LLP 0037.000#67 — skip occupied slots only along a no-effect edge.
#[test]
fn nullish_slots_preserve_identity_and_second_read() {
    let src = r#"
function build(owners, states, entries, marker) {
    return function leave(...args) {
        const node = args[0];
        for (let i = 0; i < owners.length; i++) {
            if (states[i] === null) {
                const result = entries[i]?.apply(owners[i], args);
                if (result === marker) states[i] = marker;
                else if (result !== undefined && result !== false) return result;
            } else if (states[i] === node) {
                states[i] = null;
            }
        }
    };
}
const one={}, two={}, states=[two,one,two,null,two,two,one,null];
const actions=Array(8).fill(undefined), log=[];
const leave=build(Array(8).fill(0),states,actions,{});
actions[3]=()=>{ log.push("call");states[4]=one; actions[7]=()=>"end" };
print(leave(one),states.map(x=>x===null?0:1).join(""),log.join(""));
let gets=0;
delete states[1];
const proto=Object.create(Array.prototype);
Object.defineProperty(proto,"1",{get(){ ++gets; return gets===1?one:two }});
Object.setPrototypeOf(states,proto);
print(leave(one),gets,log.join(""));
"#;
    let ibc = compile_js(src);
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(
        c.lines()
            .any(|line| line.contains(" = ibex_nullish_slots(") && line.contains(", NULL, 1, r"))
    );
    assert_selected_fuel_parity(
        &ibc,
        &[b"leave"],
        &[(&[], "end 10100100 call\nend 2 callcall")],
    );
}

#[test]
fn indexed_walk_proves_unsigned_remainder_and_keeps_signed_zero() {
    let ibc = compile_js(include_str!("../fixtures/indexed_integers.js"));
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    // Only route has already used the dividend as an in-bounds index.
    // remainder must still produce -0 for the freshly loaded -3.
    assert_eq!(c.matches("/* read-only indexed buffer walk */").count(), 3);
    assert_eq!(c.matches(" % wi").count(), 1);
    assert_eq!(c.matches("aot_fmod(w").count(), 1);
    assert_selected_fuel_parity(
        &ibc,
        &[b"route", b"remainder", b"join"],
        &[(
            &[],
            "5 4294967295 2 NaN\n-Infinity 0\n-Infinity -Infinity 2",
        )],
    );
}

#[test]
fn indexed_walk_loads_an_exit_only_capture_before_returning() {
    let ibc = compile_js(
        r#"
        function make(sentinel) {
          return function captured(next, w, pos) {
            do {
              if (w[pos] === 0) return pos;
              pos = next[pos];
            } while (pos !== -1);
            return sentinel;
          };
        }
        const obj = { value: 83 };
        const traverse = make(obj);
        const next = new Int32Array([1, 2, -1]);
        const weights = new Float64Array([3, 0, 1]);
        console.log(traverse(next, weights, 0), traverse(next, weights, 2) === obj);
        weights[1] = 2;
        console.log(traverse(next, weights, 0) === obj);
        "#,
    );
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c.contains("/* read-only indexed buffer walk */"));
    assert_selected_fuel_parity(&ibc, &[b"captured"], &[(&[], "1 true\ntrue")]);
}

#[test]
fn constant_subscripts_check_view_bounds_and_keep_ordinary_lookups() {
    let ibc = compile_js(r#"
        function at(a) { return a[1]; }
        const data = new Float64Array([99, 2.5, -0, NaN]);
        const out = [at(data), 1 / at(data.subarray(1)), at(data.subarray(2)),
            at(data.subarray(3)) === undefined, at(new Uint8Array([0, 250])),
            at(new Int16Array([0, -42])), at([5, 6]), at("abc")];
        const buf = new ArrayBuffer(16, {maxByteLength: 32});
        const fixed = new Uint8Array(buf, 0, 8);
        const tracking = new Uint8Array(buf);
        tracking[1] = 27;
        out.push(at(tracking));
        buf.resize(1);
        out.push(at(tracking) === undefined, at(fixed) === undefined);
        buf.resize(8);
        out.push(at(tracking), at(fixed));
        buf.transfer();
        out.push(at(fixed) === undefined, at(new Float32Array([0, 1.25])));
        const big = new BigInt64Array(2);
        big[1] = BigInt(71);
        out.push(String(at(big)));
        const buffer = typeof SharedArrayBuffer === "function" ? new SharedArrayBuffer(8) : new ArrayBuffer(8);
        const view = new Uint32Array(buffer);
        view[1] = 123;
        out.push(at(view));
        let hits = 0;
        out.push(at({get 1() { hits++; return 11; }}), at(new Proxy(data, {
            get(t, k) { ++hits; return k === "1" ? 9 : 0; }
        })), hits);
        print(out.join("|"));
    "#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("_gbv_hit = ibex_aot_compact_get_by_val(vm, cage,"));
    assert_selected_fuel_parity(&ibc, &[b"at"], &[(&[], "2.5|-Infinity|NaN|true|250|-42|6|b|27|true|true|0|0|true|1.25|71|123|11|9|2")]);
}

#[test]
fn packed_array_literal_keeps_identity_and_observable_reads() {
    let source = include_str!("../fixtures/packed_array.js");
    let ibc = super::compile_js(source);
    let marker = "/* packed array literal */";
    assert!(ibex_aot::emit_c_module(&ibc).unwrap().contains(marker));
    let interrupted = source.replace("source.value, a, b", "source.value, String(a), b");
    assert!(
        !ibex_aot::emit_c_module(&super::compile_js(&interrupted))
            .unwrap()
            .contains(marker)
    );
    let expected = concat!(
        r#"true|true|true|[[null,"pair",2],[null,"pair",3],-1]|6|changed|false|"#,
        r#"[null,null,3]|getter|stop|2|[3.5,1,2]|-Infinity|1.25"#
    );
    super::assert_selected_fuel_parity(
        &ibc,
        &[b"tuple"],
        &[(&[], expected), (&["--no-lockdown"], expected)],
    );
}

#[test]
fn filtered_copy_preserves_observable_reads_and_fuel() {
    let source = include_str!("../fixtures/filtered_copy.js");
    let ibc = compile_js(source);
    let marker = "&& ibex_aot_filtered_copy(";
    assert!(ibex_aot::emit_c_module(&ibc).unwrap().contains(marker));
    let escaped = source.replace("const out = {};", "const out = {}; observe(out);");
    assert!(!ibex_aot::emit_c_module(&compile_js(&escaped)).unwrap().contains(marker));
    let expected = "a,b 1.25\ngetter\n5 undefined\n0";
    assert_selected_fuel_parity(
        &ibc,
        &[b"select"],
        &[(&[], expected), (&["--no-lockdown"], expected)],
    );
}

#[test]
fn filtered_copy_rechecks_prototype_and_call_after_warmup() {
    let source = include_str!("../fixtures/filtered_copy.js");
    let warmup = source.split_once("console.log").unwrap().0;
    let ibc = compile_js(&format!("{warmup}{}", r#"
        let seen = 0;
        Object.defineProperty(Object.prototype, "a", {
            configurable: true, set(value) { seen += value; }
        });
        const after = select(source);
        delete Object.prototype.a;
        console.log(seen, after.a, after.b);
        own.call = function () { return false; };
        console.log(Object.keys(select(source)).length);
        delete own.call;
        console.log(select(source).a);
    "#));
    assert_selected_fuel_parity(
        &ibc,
        &[b"select"],
        &[(&["--no-lockdown"], "9 undefined 3\n0\n9")],
    );
}

#[test]
fn compact_iterator_frames_preserve_calls_captures_and_catch_inputs() {
    let source = r#"
        function fold(input, combine) {
            let total = 0;
            const read = () => total;
            try {
                for (const row of input) {
                    const [a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q,r,s,t,u,v,w,x,y,z] = row;
                    total += combine(a, b, d, g, n, z);
                }
            } catch (error) {
                return error.message + read();
            }
            return read();
        }
        function combine(a,b,d,g,n,z) {
            if (a === 0) throw new Error("stop");
            return a + b + d + g + n + (z === undefined ? 0 : z);
        }
        const row = Array.from({length:26}, (_, i) => i + 1);
        console.log(fold([row, row.slice(0,14)], combine), fold([row, [0]], combine));
    "#;
    let ibc = compile_js(source);
    assert_selected_fuel_parity(&ibc, &[b"fold", b"combine"], &[(&[], "82 stop54")]);
}

#[test]
fn wide_captures_preserve_mutation_loop_edges_handlers_and_resume() {
    let source = r#"
        function make(seed) {
            let state = seed;
            const a = seed+1, b = seed+2, c = seed+3, d = seed+4, e = seed+5;
            const f = seed+6, g = seed+7, h = seed+8, i = seed+9, j = seed+10;
            const k = seed+11, l = seed+12, m = seed+13, n = seed+14, o = seed+15;
            const p = seed+16, q = seed+17, r = seed+18, s = seed+19, t = seed+20;
            const u = seed+21, v = seed+22, w = seed+23, x = seed+24, y = seed+25;
            function change() { state += b; }
            return function visit(flag) {
                try {
                    if (flag) {
                        for (let count = 0; count < 3; count++) change();
                        throw a + state;
                    }
                    return state + a+b+c+d+e+f+g+h+i+j+k+l+m+n+o+p+q+r+s+t+u+v+w+x+y;
                } catch (value) {
                    return value + y + state;
                }
            };
        }
        const visit = make(1);
        console.log(visit(false), visit(true), visit(false));
    "#;
    let ibc = compile_js(source);
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let visit = (0..view.header.num_functions)
        .map(|id| view.function_meta(id).unwrap())
        .find(|meta| view.string_entry(meta.name_str).unwrap().raw == b"visit")
        .unwrap();
    assert!(visit.num_regs < visit.num_upvalues);
    assert_selected_fuel_parity(&ibc, &[b"visit", b"change"], &[(&[], "351 48 360")]);
}

#[test]
fn dense_probe_rechecks_storage_and_preserves_inherited_reads() {
    let source = r#"
        function gather(data, keys, touch) {
            let out = "";
            for (let i = 0; i < keys.length; i++) {
                out += data[keys[i]] + ",";
                touch(data, i);
            }
            return out;
        }
        let hits = 0;
        const a = [10, 11, 12];
        Object.setPrototypeOf(a, {get 1() { hits++; return 21; }});
        a[1.5] = 15;
        const ordinary = gather(a, [-0, 1, 2, "0", 1.5, 500], function(data, i) {
            if (i === 0) delete data[1];
            if (i === 1) data.length = 1;
            if (i === 2) { data[500] = 50; data[0] = 30; }
        });
        const bytes = new Uint8Array(2);
        bytes[0] = 7;
        const typed = gather(bytes, [0, 1], function(data, i) {
            if (i === 0) data.buffer.transfer();
        });
        console.log(ordinary + hits + "|" + typed);
    "#;
    let ibc = compile_js(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("== CELL_TYPED_ARRAY && ibex_aot_ta_hoist_resolve(vm"));
    assert_selected_fuel_parity(
        &ibc,
        &[b"gather"],
        &[(&[], "10,21,undefined,30,15,50,1|7,undefined,")],
    );
}

#[test]
fn frame_backed_push_uses_the_callee_resolved_before_argument_effects() {
    // Keep a wide argument window live across the method call.
    let params = (0..60).map(|i| format!("p{i}")).collect::<Vec<_>>();
    let source = format!(
        r#"
        function append(a, value, {}) {{
            const n = a.push(value());
            return n + ({} || 0);
        }}
        let calls = 0, reads = 0;
        function value() {{ calls++; return 7; }}
        const a = [];
        const first = append(a, function() {{
            a.push = function(x) {{ return x + 3; }};
            return value();
        }});
        const next = append(a, value);
        const b = [];
        Object.defineProperty(b, "push", {{get() {{ reads++; return Array.prototype.push; }} }});
        const last = append(b, value);
        let caught = false;
        try {{ append(Object.freeze([]), value); }} catch (e) {{ caught = true; }}
        console.log([first,next,last,a[0],b[0],calls,reads,caught].join(","));
        "#,
        params.join(","),
        params.join("+")
    );
    let ibc = compile_js(&source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("_nbid == BID_ARRAY_PUSH && !rd_u32"));
    assert_selected_fuel_parity(&ibc, &[b"append"], &[(&[], "1,10,1,7,7,4,1,true")]);
}

#[test]
fn mixed_register_storage_preserves_calls_exceptions_and_fuel() {
    let mut source = String::from(
        "function gather(o, f) { let total = 0; try { for (let i=0; i<2; i++) {",
    );
    for n in 0..80 {
        source.push_str(&format!("if(o.active) total += f({n}); total = total | 0;"));
    }
    source.push_str(
        "}} catch(e) { return total + e; } return total; }
         const o = { get active() { return true; } };
         console.log(gather(o, x=>x) + '|' + gather(o, x=>{
             if(x===7) throw 100; return x;
         }));",
    );
    let ibc = compile_js(&source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains(" = _fr["));
    assert!(code.lines().any(|line| line.starts_with("#define r") && line.contains("(_fr[")));
    let sparse = source.replace("total = total | 0;", "");
    let frame_only = ibex_aot::emit_c_module(&compile_js(&sparse)).unwrap();
    assert!(!frame_only.contains(" = _fr["));
    assert_selected_fuel_parity(&ibc, &[b"gather"], &[(&[], "6320|121")]);
}

#[test]
fn branch_heavy_dispatch_keeps_the_bytecode_and_state_machine_limits() {
    let mut source = String::from("function classify(x) {");
    for n in 0..300 {
        source.push_str(&format!("if (x === {n}) return {n};"));
    }
    source.push_str("return -1;} console.log(classify(0), classify(278), classify(301));");
    let ibc = compile_js(&source);
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let report = ibex_aot::analyze_module_report(&ibc).unwrap();
    let f = report.functions.iter().find(|f| f.name == "classify").unwrap();
    assert!(f.aot_compiled);
    use ibex_aot::analyze::{analyze_function, is_aot_eligible};
    let mut body = analyze_function(&view, f.fn_id).unwrap();
    assert!((257..=384).contains(&body.label_pcs.len()));
    assert!(is_aot_eligible(&body));
    let meta = body.meta;
    for flag in [ibex_bc::FUNC_FLAG_ASYNC, ibex_bc::FUNC_FLAG_GENERATOR] {
        body.meta.flags = meta.flags | flag;
        assert!(!is_aot_eligible(&body));
    }
    body.meta = meta;
    body.meta.num_regs = 49;
    assert!(!is_aot_eligible(&body));
    body.meta = meta;
    body.label_pcs = (0..384).collect();
    body.meta.code_len = 8192;
    assert!(is_aot_eligible(&body));
    body.label_pcs.insert(384);
    assert!(!is_aot_eligible(&body));
    body.label_pcs.remove(&384);
    body.meta.code_len = 8193;
    assert!(!is_aot_eligible(&body));
    assert_selected_fuel_parity(&ibc, &[b"classify"], &[(&[], "0 278 -1")]);
}

#[test]
fn indexed_stores_commit_only_paid_turns_in_source_order() {
    let source = include_str!("../fixtures/indexed_stores.js");
    let marker = "/* staged indexed buffer walk */";
    let ibc = compile_js(source);
    assert_eq!(
        ibex_aot::emit_c_module(&ibc)
            .unwrap()
            .matches(marker)
            .count(),
        2
    );
    // A read could see the first store, and a branch could skip the second.
    for body in ["b[i] = a[i] * 10;", "if (j !== 1) b[i] = x * 10;"] {
        let changed = compile_js(&source.replace("b[i] = x * 10;", body));
        assert_eq!(
            ibex_aot::emit_c_module(&changed)
                .unwrap()
                .matches(marker)
                .count(),
            1
        );
    }
    // The short second view fails on turn three. Replaying a committed
    // increment, swapping overlapping writes or skipping the final turn changes a.
    let expected = "5 2,2,4,4,5,5 7,4,11,6,7,0\n\
                    20 2,4,6,8,9\n\
                    3456 3,31,311,3111,31110\n\
                    3460 40,320,3120,31120,31110\n\
                    3483 3210 41,321,3121,31120,31110";
    assert_selected_fuel_parity(&ibc, &[b"halve", b"bump"], &[(&[], expected)]);
}

#[test]
fn repeated_walk_preserves_caller_and_partial_child_on_misses() {
    let source = include_str!("../fixtures/repeated_walk.js");
    let marker = "/* repeated indexed walk */";
    let ibc = compile_js(source);
    assert_eq!(
        ibex_aot::emit_c_module(&ibc)
            .unwrap()
            .matches(marker)
            .count(),
        1
    );
    // The caller cannot replay a store after returning from a child.
    let effect = source.replace("sum += consume", "tally[i] = 3; sum += consume");
    assert!(
        !ibex_aot::emit_c_module(&compile_js(&effect))
            .unwrap()
            .contains(marker)
    );
    // Cross the chunk limit, miss partway through a chain and on a caller
    // read, throw with an updated child cursor, and fall back on ordinary
    // arrays and a coercing input. The final views overlap on the first store.
    let expected = "1233 -1,-1,-1,-1,-1,-1,-1,-1 1,1,1,0,1,1,1,0\n\
                    NaN -1,-1,-1,-1,5,6,7,-1 1,1\n\
                    throw 3 -1,-1,-1,99 0,1,1,0\n\
                    12 -1,-1,-1,-1 1,1,1,0\n\
                    7 -1,-1,-1,-1 1,1,1,0\n\
                    throw 1 0,1072693248 1,0";
    assert_selected_fuel_parity(&ibc, &[b"consume", b"scan"], &[(&[], expected)]);
}

#[test]
fn indexed_words_separate_signed_values_from_low_address_bits() {
    let ibc = compile_js(include_str!("../fixtures/indexed_words.js"));
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(c.matches("/* staged indexed buffer walk */").count(), 3);
    assert!(c.contains("rd_i32(data0 + (size_t)(low"));
    // The high bit changes the returned Number across signed and unsigned
    // views. Fractional stores still need ToInt32. A join with an arbitrary
    // input needs a fresh guard. Doubling either extreme has low word zero
    // but must miss the view without committing a store.
    let expected = "-1 -2147483648 -1,-1,-1,2\n\
                    -2147483648 2,3,-1,-2147483647\n\
                    4294967296\n\
                    4294967295 2147483648 4294967295,4294967295,4294967295,2\n\
                    2147483648 2,3,4294967295,2147483649\n\
                    4294967296\n\
                    -2147483648 2,-2147483648,0,0\n\
                    2147483648 2,2147483648,0,0";
    assert_selected_fuel_parity(&ibc, &[b"mark", b"skip", b"wide"], &[(&[], expected)]);
}

#[test]
fn repeated_walk_materializes_exact_sums_at_call_boundaries() {
    let source = include_str!("../fixtures/caller_sums.js");
    let ibc = compile_js(source);
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    let induction = "/* exact caller induction */";
    let sum = "/* exact caller sum */";
    assert!(c.contains(induction) && c.contains(sum));
    // Returning the cursor register does not suffice if its value changed.
    let changed = source.replace("return slot;", "{ slot = 0.5; return slot; }");
    let code = ibex_aot::emit_c_module(&compile_js(&changed)).unwrap();
    assert!(code.contains(induction) && !code.contains(sum));
    // The product can exceed the exact range before masking.
    let wide = source.replace("i * 47", "i * 4194305");
    let code = ibex_aot::emit_c_module(&compile_js(&wide)).unwrap();
    assert!(code.contains("/* repeated indexed walk */") && !code.contains(induction));
    // Cross both the 256-call limit and Int32 range. The next seeds test
    // precision, coercion and a throw after the child has committed stores.
    let expected = "2147484549 -1,-1,-1,-1,-1,-1,-1,-1\n\
                    4503599627370519 -1,-1,-1,-1,5,-1,-1,-1\n\
                    31 1,2,-1,-1,-1,-1,-1,-1\n\
                    25.25 -1,-1,-1,-1,-1,-1,-1,-1\n\
                    9007199254741014 -1,-1,-1,-1,5,-1,-1,-1\n\
                    x3776 -1,-1,-1,-1,5,-1,-1,-1\n\
                    throw 1 -1,99,-1,0,0,0,-1,-1";
    assert_selected_fuel_parity(&ibc, &[b"drain", b"sweep"], &[(&[], expected)]);
}

#[test]
fn repeated_walk_canonicalizes_private_scores_and_checks_short_views() {
    let ibc = compile_js(include_str!("../fixtures/caller_scores.js"));
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("double carried_sum = "));
    assert!(code.contains("if (len1 != len0) goto walk_generic_"));
    // The last two words check Ibex's canonical NaN in the written view.
    let expected = "1158.75 3,3,3,3 0.5,-0.5,-3,0\n\
                    NaN 3,3,3,3 NaN,NaN,NaN\n\
                    Infinity 3,3,3,3 0,-1,-3,0,5\n\
                    NaN 3,3,3,3 NaN,-1,-3,0\n\
                    0 2146959360";
    assert_selected_fuel_parity(&ibc, &[b"root", b"sweep"], &[(&[], expected)]);
}
