//! @ref LLP 0037.000#84 — a fused descending search must preserve both reads and every backedge.
use super::*;
use ibex_aot::analyze::{DecodedOp::*, analyze_function};

#[test]
fn descending_search_rechecks_storage_predicate_and_indexed_return() {
    let ibc = compile_js(
        r#"
class Trail {
    constructor(stack) { this.stack=stack; }
    get(i=0) {
        let idx=this.#find(i);
        return idx===-1 ? null : this.stack[idx];
    }
    #find(i) {
        let {stack: list}=this;
        for (let pos=list.length-1; pos>=0; pos-=2)
            if (!Array.isArray(list[pos]) && --i<0) return pos;
        return -1;
    }
}
const a={code:7}, b={code:13}, c={code:29};
const trail=new Trail([a,0,[c],0,b,0,[]]);
let sum=0;
for (let k=0;k<32;k++) sum+=trail.get(1).code;
print(sum,trail.get()===b,trail.get(2)===null);
trail.stack[4]=c;
print(trail.get(-1)===c,trail.get(1.5)===a);
trail.stack=[];
print(trail.get()===null);
let conversions=0;
trail.stack=[a,0,c];
const offset={valueOf(){conversions++;return 1}};
print(trail.get(offset)===a,conversions);
const builtin=Array.isArray;
let checks=0;
Array.isArray=function(x){ checks++; trail.stack=[c,0,b]; return false; };
const changed=trail.get();
Array.isArray=builtin;
print(changed===b,checks);
delete trail.stack[2];
print(trail.get()===undefined);
let reads=0;
Object.defineProperty(trail.stack,"2",{get(){
    if (++reads===2) throw 97;
    return b;
}});
try { trail.get(); } catch(e) { print(e,reads); }
let looks=0;
Object.defineProperty(trail,"stack",{get(){
    return ++looks===1 ? [a,0,c] : [b,0,a];
}});
print(trail.get()===a,looks);
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let mut feedback = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    let mut caller = None;
    let mut callee = None;
    for fid in 0..view.header.num_functions {
        let Ok(f) = analyze_function(&view, fid) else {
            continue;
        };
        let ops = f.insts.iter().map(|i| i.op).collect::<Vec<_>>();
        match ops.as_slice() {
            [
                ..,
                CallThis1 { .. },
                JStrictNeqI8 { imm: -1, .. },
                LoadNull(_),
                Jmp { .. },
                GetById { .. },
                GetByVal { .. },
                Ret(_),
            ] => {
                let i = &f.insts[ops.len() - 7];
                caller = Some((fid, (i.pc + i.len - 1) as u32));
            }
            [
                LoadThis(_),
                RequireObject { .. },
                GetById { .. },
                GetLength { .. },
                AddI8N { imm: -1, .. },
                LoadZero(_),
                JLeN { .. },
                Jmp { .. },
                GetGlobalById { .. },
                GetById { .. },
                GetByVal { .. },
                CallThis1 { .. },
                JTrue { .. },
                IncDec { delta: -1, .. },
                Mov { .. },
                LoadZero(_),
                JLess { .. },
                Jmp { .. },
                Ret(_),
                AddI8N { imm: -2, .. },
                Jmp { .. },
                LoadI8 { imm: -1, .. },
                Ret(_),
            ] => callee = Some(fid),
            _ => {}
        }
    }
    feedback.mono_calls.insert(
        caller.expect("indexed return"),
        (callee.expect("descending search"), 8192),
    );
    let opts = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(feedback)),
        ordinary: true,
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &opts).unwrap();
    // Count successful commits, not attempts that fell back to the ordinary call.
    let (prefix, rest) = code
        .split_once("if (ibex_aot_search")
        .expect("missing search guard");
    let (guard, body) = rest.split_once('{').unwrap();
    let trace = format!(
        "#include <stdio.h>\n{prefix}if (ibex_aot_search{guard}{{ fputs(\"found\\n\",stderr); {body}"
    );
    let dir = TempDir::new("descending-search");
    let bin = dir.path().join("run").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &trace,
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "224 true true\ntrue true\ntrue\ntrue 1\ntrue 1\ntrue\n97 2\ntrue 2"
    );
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && events.lines().filter(|&s| s == "found").count() >= 20,
        "{events}"
    );
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 3, 7, 17, 127] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false),
            "step {step}"
        );
    }
}
