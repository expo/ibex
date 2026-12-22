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
