//! @ref LLP 0037.000#64 — snapshot every callback before the first observable call.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};
use std::fmt::Write;

fn callback_bundle() -> String {
    // Large bundles spill captured bindings to one-element arrays. Keep the
    // filler bindings hotter in the static spill order, without running them.
    let vars = (0..180).map(|i| format!("p{i}")).collect::<Vec<_>>();
    let mut src = format!(
        "function bundle() {{ var {}; function cold() {{",
        vars.join(",")
    );
    for v in vars {
        writeln!(src, "{v}={v}+{v}+{v};").unwrap();
    }
    src.push_str(
        r#"
}
let log='';
const notes=[];
function walk(x,y,z,w) {
    for (let f of [a,b,c,d,e]) {
        let i=f(x,y,z,w);
        if (i!==undefined) return i;
    }
}
function a(x) {
    log+='a';
    if (x===1) d=replacement;
    if (x===5) return false;
}
function e(x) { log+='e'; if (x===4) return null; }
function c(x,y,z) {
    log+='c';
    if (x===1) for (let i=0;i<23;++i) notes.push({n:i});
    if (x===3) throw z;
}
function b(x,y) { log+='b'; if (x===2) return y; }
function d(x,y,z,w) { log+='d'; if (x===1) return w; }
function replacement(x,y,z,w) { log+='r'; if (x===1) return y+z+w; }
function drive(x) {
    log='';
    try { print(walk(x,10,20,40),log); }
    catch (err) { print('caught',err,log); }
}
drive(0);
drive(0);
drive(1);
drive(1);
print(notes.length);
drive(2);
drive(3);
drive(4);
drive(5);
const original=Array.prototype[Symbol.iterator];
Array.prototype[Symbol.iterator]=function() {
    const list=this;
    let index=0;
    return {
        next(){ log+='n'; return index<list.length ? {value:list[index++],done:false} : {done:true}; },
        return(){ log+='x'; return {}; }
    };
};
drive(2);
drive(3);
Array.prototype[Symbol.iterator]=original;
}
bundle();
"#,
    );
    src
}

#[test]
fn callback_traversal_retains_values_and_resumes_after_effects() {
    let ibc = compile_js(&callback_bundle());
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&id| {
                view.string_to_rust(view.function_meta(id).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let walk = analyze_function(&view, id("walk")).unwrap();
    assert_eq!(
        walk.insts
            .iter()
            .filter(|i| matches!(i.op, DecodedOp::GetByIdx { idx: 0, .. }))
            .count(),
        5
    );
    let emit = ibex_aot::EmitOptions { ordinary: true, ..Default::default() };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.contains("/* callback traversal */"));
    // A missing register entry would force every traversal down the ordinary path.
    for name in ["a", "b", "c", "d", "e", "replacement"] {
        assert!(
            code.contains(&format!("ibex_aot_fn_{}_reg,", id(name))),
            "{name}"
        );
    }
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "undefined abcde\nundefined abcde\n40 abcd\n70 abcr\n46\n10 ab\ncaught 20 abc\nnull abcre\nfalse a\n10 nanbx\ncaught 20 nanbncx"
    );
    let dir = TempDir::new("callbacks");
    let bin = dir.path().join("callbacks").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        &emit,
    )
    .unwrap();
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    // A pause in c must resume with the original d still rooted. Replaying
    // the traversal would duplicate the letters and append extra notes.
    for step in [1, 2, 5, 17, 61, 512] {
        let stepped = run_step_fuel_interp(&ibc, step, false);
        assert_eq!(stepped.0, expected.0);
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            stepped,
            "step {step}"
        );
    }
}

#[test]
fn callback_negative_prefix_guards_live_accessors_and_builtins() {
    let original = callback_bundle();
    let (body, _) = original.split_once("drive(0);").unwrap();
    let mut src = body.replace(
        "function b(x,y) { log+='b'; if (x===2) return y; }",
        "function b(x){let {node}=x;if(node.type.startsWith('IS'))return 42;}",
    );
    src.push_str(
        r#"
let text={type:"NO"};
let x={node:text};
drive(x);
drive(x);
drive(x);
text.type="ISβ";
drive(x);
text.type="ISit";
drive(x);
text.type="NO";
const original=String.prototype.startsWith;
let reads=0;
String.prototype.startsWith=function(){ reads++; return true; };
drive(x);
String.prototype.startsWith=original;
drive({get node(){ reads++; throw 'oops'; }});
drive(x);
print(reads);
}
bundle();
"#,
    );
    let ibc = compile_js(&src);
    let options = ibex_aot::EmitOptions::default();
    let code = ibex_aot::emit_c_module_with_options(&ibc, &options).unwrap();
    assert!(code.contains("ticks = ibex_reject_prefix("));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "undefined acde\nundefined acde\nundefined acde\n42 a\n42 a\n42 a\ncaught oops a\nundefined acde\n2"
    );
    let dir = TempDir::new("callback-prefix");
    let bin = dir.path().join("prefix").with_extension(EXE_EXTENSION);
    ibex_aot::compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
        &options,
    )
    .unwrap();
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 7, 13, 25, 61, 83] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false),
            "step {step}"
        );
    }
}
