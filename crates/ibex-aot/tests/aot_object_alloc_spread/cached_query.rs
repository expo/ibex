//! @ref LLP 0037.000#89 — cached retrieval, live reinitialization and method replacement.
use super::*;
use ibex_aot::analyze::{DecodedOp::*, analyze_function};

const SOURCE: &str = r#"
let calls=0;
class Index {
  constructor(x) { this.saved=x; }
  values() {
    if(typeof this.saved==="function") this.saved=this.saved();
    return this.saved;
  }
}
function read(t,k) {
  if ("values" in t) return t.values()[k];
}
function make(k) {
  return function readCaptured(t) {
    if ("values" in t) return t.values()[k];
  }
}
const fixed=make("b");
const t = new Index(function(){calls++; return {a:3,b:7};});
let sum=0;
for(let i=0;i<100;i++) sum+=read(t,i%2?"a":"b");
print(sum,calls);
for(let i=0;i<100;i++) sum+=fixed(t);
print(sum,calls);
t.saved=function(){calls++;return {a:8};};
print(read(t,"a"),calls);
const original=Index.prototype.values;
Index.prototype.values=function(){calls++;return {a:17};};
print(read(t,"a"),calls);
Index.prototype.values=original;
t.saved={get a(){calls++;throw 72;}};
try{read(t,"a");}catch(e){print(e,calls);}
Object.defineProperty(t,"saved",{get(){calls++;return {a:29};}});
print(read(t,"a"),calls);
Object.defineProperty(Index.prototype,"values",{get(){calls++;throw 98;}});
try{read(t,"a");}catch(e){print(e,calls);}
"#;

#[test]
fn lazy_method_queries_recheck_live_receiver_and_return_value() {
    let ibc = compile_js(SOURCE);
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
    let mut fb = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for owner in [id("read"), id("readCaptured")] {
        let f = analyze_function(&view, owner).unwrap();
        let call = f
            .insts
            .iter()
            .find(|i| matches!(i.op, CallProp0 { .. }))
            .unwrap();
        fb.mono_calls.insert(
            (owner, (call.pc + call.len - 1) as u32),
            (id("values"), 1000),
        );
    }
    let mut emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert_eq!(code.matches("guarded cached query").count(), 2);
    emit.pgo_feedback = None;
    assert!(
        !ibex_aot::emit_c_module_with_options(&ibc, &emit)
            .unwrap()
            .contains("guarded cached query")
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "500 1\n1200 1\n8 2\n17 3\n72 4\n29 6\n98 7");
    let dir = TempDir::new("query");
    let bin = dir.path().join("fixture").with_extension(EXE_EXTENSION);
    let trace = code.replace(
        "--budget; SAVE_BUDGET(); *out_ret=answer;",
        r#"fputs("cached\n",stderr); --budget; SAVE_BUDGET(); *out_ret=answer;"#,
    );
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let output = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&output.stderr);
    assert!(events.matches("cached").count() > 185, "{events}");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [1, 2, 7, 33, 256] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false)
        );
    }
}
