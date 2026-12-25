//! @ref LLP 0037.000#99 — negative projections and live comparison cases.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

fn check(ibc: &[u8], mut code: String, marker: &str, probe: &str, expected: &str) {
    let pos = code.find(marker).expect("optimized branch emitted");
    let enter = code[..pos].rfind('{').unwrap();
    code.insert_str(
        enter + 1,
        &format!(r#" {{static int seen; if(({probe}) && !seen++) fputs("optimized\n",stderr);}} "#),
    );
    let dir = TempDir::new("sparse");
    let bin = dir.path().join("run").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{code}"),
        ibex_aot::fnv1a64(ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let result = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && stderr.contains("optimized"),
        "{stderr}"
    );
    let vm = run_interpreted(ibc, false, false);
    assert_eq!(vm.0, expected);
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), vm);
    }
    for step in [1, 3, 11, 47] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(ibc, step, false)
        );
    }
}

#[test]
fn ordered_cases_preserve_duplicate_order_and_rebinding() {
    let ibc = compile_js(
        r#"
let a="cat", b="dog", c="fox", d="cat", e="é", f="文", g="", h=1n;
function which(x) {
    switch (x) {
        case a:return 1; case b:return 2; case c:return 3; case d:return 4;
        case e:return 5; case f:return 6; case g:return 7; case h:return 8;
        case long:return 9; default:return 0;
    }
}
// A match before the uninitialized case succeeds. Reaching the case throws.
print(which("dog"));
try { which("later"); } catch (e) { print(e.name); }
let long="a".repeat(80);
print(which(["c","at"].join("")),which("dog"),which("fox"),which("fog"));
a="ant"; b=1; c=undefined;
print(which("cat"),which(["文","字"].join("").slice(0,1)),which("é"),which(""));
print(which(1),which(undefined),which(1n),which({}),which("ant"));
// An 80-unit slice stays two-byte even after removing the non-Latin prefix.
const prefix="文"+"a".repeat(79);
print(which((prefix+"a").slice(1)),which((prefix+"b").slice(1)));
"#,
    );
    let ordinary = ibex_aot::EmitOptions { ordinary: true, ..Default::default() };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &ordinary).unwrap();
    check(
        &ibc,
        code,
        "/* ordered cell comparisons */",
        "(r0&PTAG_MASK)==PTAG_STRING && (rd_u32(cage+(uint32_t)r0)&FLAG_TWO_BYTE) && rd_u32(cage+(uint32_t)r0+OFF_HDR_EXTRA)==80u",
        "2\nReferenceError\n1 2 3 0\n4 6 5 7\n2 3 8 0 1\n9 0",
    );
}

#[test]
fn sparse_rows_recheck_both_kinds_of_key_and_preserve_store_order() {
    let ibc = compile_js(
        r#"
function split(o,k) {
    const x=o[k];
    if(typeof x==="object")return x;
    if(typeof x==="function") return {a:x,b:undefined};
    return {a:o.a,b:o.b};
}
function scatter(rows,a,b,fn,k) {
    let any=false;
    for(let i=0;i<rows.length;++i) {
        const {a:left,b:right}=fn(rows[i],k);
        any ||= left!=null || right!=null;
        a[i]=left; b[i]=right;
    }
    return any;
}
const rows=[{m:1},{n:1},{o:1},{p:1},{q:1},{r:1},{s:1},{t:1}];
const out=Array(8).fill(undefined), copy=rows.slice();
for(let i=0;i<20;++i) if(scatter(rows,out,out,split,"item"))throw 1;
// Every store changes a present value, including the row being read.
out.fill(71);
if(scatter(copy,copy,out,split,"item"))throw 2;
for(let i=0;i<8;i++) {
    if(copy[i]!==undefined || out[i]!==undefined || !(i in copy) || !(i in out))throw 3;
}
// A prototype getter invalidates a negative dynamic lookup on the same rows.
let inherited=0;
Object.defineProperty(Object.prototype,"item",{configurable:true,get(){
    inherited++;
    return {a:7,b:8};
}});
if(!scatter(rows,copy,out,split,"item") || inherited!==8)throw 4;
delete Object.prototype.item;
for(let i=0;i<8;i++) if(copy[i]!==7 || out[i]!==8)throw 5;
out.fill(undefined);
let log="";
rows[0].a=1;
rows[1].item={a:2,b:3};
Object.defineProperty(rows[2],"item",{get(){log+="d";return undefined}});
Object.defineProperty(rows[2],"b",{get(){log+="b";return 4}});
Object.defineProperty(rows[3],"b",{get(){log+="x";throw 17}});
try {scatter(rows,out,out,split,"item")}catch(e){print(e,log,out[0],out[1],out[2],out[3]);}
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = |n: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(n)
            })
            .unwrap()
    };
    let f = analyze_function(&view, id("scatter")).unwrap();
    let call = f
        .insts
        .iter()
        .find(|i| matches!(i.op, DecodedOp::Call2 { .. }))
        .unwrap();
    let mut fb = ibex_aot::pgo_feedback::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    fb.mono_calls.insert(
        (f.fn_id, (call.pc + call.len - 1) as u32),
        (id("split"), 512),
    );
    let code = ibex_aot::emit_c_module_with_options(
        &ibc,
        &ibex_aot::EmitOptions {
            pgo_feedback: Some(Arc::new(fb)),
            ordinary: true,
            ..Default::default()
        },
    )
    .unwrap();
    check(
        &ibc,
        code,
        "/* missing pair */",
        "rows0.owner==rows1.owner && rows1.owner!=rows2.owner",
        "17 dbx undefined 3 4 undefined",
    );
}

// @ref LLP 0037.000#99 — absent properties at a fresh site can each owe a walk.
#[test]
fn packed_rows_charge_cold_missing_fields() {
    let (ibc, _dir, bin) = packed_rows_binary(
        r#"
function other(o,k) { return [o[k],o.one,o.two]; }
let deep={};
for(let i=0;i<135;i++) deep=Object.create(deep);
let k="item", xs=[deep,deep,deep,deep];
let out=Array(4).fill(undefined);
print(split({x:1},k).one);
for(let i=0;i<10;i++){let o={};o["key"+i]=i;other(o,k);}
print(other(deep,k).length);
print(mapRows(xs,out,out,split,k),out[3]);
"#,
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "undefined\n3\nfalse undefined");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 63, 128, 700, 1024] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false)
        );
    }
}
