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
