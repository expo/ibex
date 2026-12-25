//! @ref LLP 0037.000#80 — the stack and each escaped binding must retain their identities.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
fn pop_preserves_cells_and_observable_stack() {
    let ibc = compile_js(
        r#"
function drain(stack, list){
  while (stack.length > 0) {
    let {a,b,c}=stack.pop();
    list.push(()=>[++a,++b,++c].join(","));
  }
}
const s=[], f=[];
for (let i=0; i<30; i++) s.push({a:i,b:i+1,c:i+2});
drain(s,f);
print(s.length,f.length,f[0](),f[29](),f[0]());
let n=0;
s.push({a:1,b:2,get c(){n++;throw 42;}});
try { drain(s,f); } catch(e) {print(e,n,s.length,f.length);}
s.push({a:2,b:3,c:0.5});
drain(s,f);
print(f[30]());
const pop=Array.prototype.pop;
s.push({a:1,b:1,c:1});
s.pop=function(){n++; pop.call(this); return {a:7,b:8,c:9};};
drain(s,f);
print(n,s.length,f[31]());
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = (0..view.header.num_functions)
        .find(|&id| {
            view.string_to_rust(view.function_meta(id).unwrap().name_str)
                .as_deref()
                == Some("drain")
        })
        .unwrap();
    let f = analyze_function(&view, id).unwrap();
    let mut profile = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for inst in &f.insts {
        if let DecodedOp::GetById { ic, .. } = inst.op {
            profile
                .ic_kinds
                .insert((id, ic), ibex_aot::IcFeedbackKind::MonoOwnInline);
        }
    }
    let code = ibex_aot::emit_c_module_with_options(
        &ibc,
        &ibex_aot::EmitOptions {
            pgo_feedback: Some(Arc::new(profile)),
            ordinary: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        code.contains("/* captured pop */"),
        "{:?}",
        f.insts.iter().map(|i| i.op).collect::<Vec<_>>()
    );
    let trace = code.replace(
        "memcpy(last,&empty,4);",
        "memcpy(last,&empty,4); fputs(\"popped\\n\",stderr);",
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "0 30 30,31,32 1,2,3 31,32,33\n42 1 0 30\n3,4,1.5\n2 0 8,9,10"
    );
    let dir = TempDir::new("captured-pop");
    let bin = dir.path().join("drain").with_extension(EXE_EXTENSION);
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
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&run.stderr);
    assert!(events.matches("popped").count() > 20, "{events}");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [1, 7, 37] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false)
        );
    }
}
