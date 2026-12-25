//! @ref LLP 0037.000#75 — a miss must rerun the producer before exposing its result.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
fn empty_pair_preserves_identity_hooks_and_fuel() {
    check_pair(
        r#"
function build(def,a,b,c,d) {
    const values=Object.create(null);
    if (def.args.length===0) return values;
    values.x=17;
    return values;
}
function read(source,args,ctx,meta) {
    const prop=source[meta.key];
    if (typeof prop==="function") return source[meta.key](args,ctx,meta);
    return prop;
}
function pair(make,get,def,source,meta,ctx) {
    try {
        const values=make(def,source,meta,ctx,def);
        return get(source,values,ctx,meta);
    } catch(e) { return e; }
}
function escape(make,get,def,source,meta,ctx) {
    const values=make(def,source,meta,ctx,def);
    const result=get(source,values,ctx,meta);
    return [values,result];
}
const def={args:[]}, src={v:9}, key={key:"v"}, log=[];
let sum=0;
for(let i=0;i<20;i++) sum+=pair(build,read,def,src,key,1);
log.push(sum);
const called={v(args,n){return (Object.getPrototypeOf(args)===null ? 100:0)+(args.x??0)+n}};
log.push(pair(build,read,def,called,key,2));
log.push(pair(build,read,{args:[1]},called,key,3));
const escaped=escape(build,read,def,src,key,1);
log.push(escaped[1],escaped[0]!==escape(build,read,def,src,key,1)[0]);
log.push(pair(()=>({x:7}),read,def,called,key,4));
log.push(pair(build,(_,a)=>Object.getPrototypeOf(a)===null,def,src,key,1));
let hits=0;
const side={get args(){++hits;return []}};
log.push(pair(build,read,side,{get v(){++hits;throw 31}},key,1),hits);
log.push(pair(build,read,def,src,{get key(){++hits;return "v"}},1),hits);
const create=Object.create;
Object.create=function(p){++hits;return create(p)};
log.push(pair(build,read,def,src,key,1),hits);
Object.create=create;
print(log.join(","));
"#,
        "180,102,120,9,true,11,true,31,2,9,3,9,4",
        false,
    );
}

#[test]
fn captured_array_read_precedes_typeof_and_can_throw() {
    // Creating the function after storage captures the array directly.
    // The short-circuit predicate can lower to a fused typeof branch.
    check_pair(
        r#"
const storage=[17];
const build=function build(def,a,b,c,d) {
    const first=storage[0];
    const values=Object.create(null);
    if (def.args.length===0) return values;
    values.x=first;
    return values;
};
function read(source,args,ctx,meta) {
    const isObject=typeof source=="object" && source!==null;
    if (isObject || typeof source==="function") {
        const prop=source[meta.key];
        if (typeof prop==="function") return source[meta.key](args,ctx,meta);
        return prop;
    }
}
function pair(make,get,def,source,meta,ctx) {
    try {
        const values=make(def,source,meta,ctx,def);
        return get(source,values,ctx,meta);
    } catch(e) { return e; }
}
const def={args:[]}, src={v:9}, key={key:"v"};
let sum=0;
for(let i=0;i<20;i++) sum+=pair(build,read,def,src,key,1);
print(sum,pair(build,read,def,null,key,1),pair(build,read,def,3,key,1));
let count=0;
Object.defineProperty(storage,"0",{get(){
    count++;
    if(count===2) throw 41;
    src.v=13;
    return 19;
}});
print(pair(build,read,def,src,key,1),count);
print(pair(build,read,def,src,key,1),count);
print(pair(build,read,{args:[1]},{v(values){return values.x}},key,1),count);
"#,
        "180 undefined undefined\n13 1\n41 2\n19 3",
        true,
    );
}

fn check_pair(source: &str, answers: &str, captured: bool) {
    let ibc = compile_js(source);
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&n| {
                view.string_to_rust(view.function_meta(n).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let mut feedback = ibex_aot::pgo_feedback::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    let mut callers = vec![id("pair")];
    if captured {
        let build = analyze_function(&view, id("build")).unwrap();
        let read = analyze_function(&view, id("read")).unwrap();
        assert!(
            matches!(build.insts[0].op, DecodedOp::GetUpval { .. })
                && matches!(build.insts[1].op, DecodedOp::GetByIdx { idx: 0, .. }),
            "{:?}",
            build.insts
        );
        assert!(
            matches!(
                read.insts[0].op,
                DecodedOp::TypeOf { .. } | DecodedOp::JTypeOf { .. }
            ),
            "{:?}",
            read.insts
        );
    } else {
        callers.push(id("escape"));
    }
    for caller in callers {
        let f = analyze_function(&view, caller).unwrap();
        let calls: Vec<_> = f
            .insts
            .iter()
            .filter(|i| matches!(i.op, DecodedOp::Call { .. }))
            .collect();
        assert_eq!(calls.len(), 2);
        for (i, callee) in calls.iter().zip([id("build"), id("read")]) {
            feedback
                .mono_calls
                .insert((caller, (i.pc + i.len - 1) as u32), (callee, 512));
        }
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(feedback)),
        ordinary: true,
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert_eq!(
        code.matches("/* empty argument pair */").count(),
        1,
        "{:?}",
        ["build", "read", "pair"].map(|name| analyze_function(&view, id(name))
            .unwrap()
            .insts
            .iter()
            .map(|x| x.op)
            .collect::<Vec<_>>())
    );
    let dir = TempDir::new("empty-pair");
    let bin = dir.path().join("run").with_extension(EXE_EXTENSION);
    // Instrument this group only. Other literal completions use the same label prefix.
    let (_, group) = code.split_once("/* empty argument pair */").unwrap();
    let (before_jump, _) = group.split_once("goto literal_end_").unwrap();
    assert!(!before_jump.contains("while (0);"));
    let mut trace = code.clone();
    trace.insert_str(
        code.len() - group.len() + before_jump.len(),
        r#"fputs("pair-commit\n",stderr); "#,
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
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && events.matches("pair-commit").count() >= 15,
        "{events}"
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, answers);
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 2, 3, 7, 29, 256] {
        let expected = run_step_fuel_interp(&ibc, step, false);
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            expected,
            "step {step}"
        );
    }
}
