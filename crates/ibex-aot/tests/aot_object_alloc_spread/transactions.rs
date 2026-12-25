//! @ref LLP 0037.000#111 — rollback a nested write or private allocation before an observer.
use super::*;
use ibex_aot::analyze::{DecodedOp::*, analyze_function};

const SOURCE: &str = r#"
let chunk=16;
function units(input, start, length) {
    let i=start;
    const end=i+length;
    const out=[];
    let text="";
    while (i<end) {
        const x=input[i++];
        if ((x&128)===0) out.push(x);
        else out.push(32);
        if (out.length>=chunk) {
            text+=String.fromCharCode(...out);
            out.length=0;
        }
    }
    if (out.length>0) text+=String.fromCharCode(...out);
    return text;
}
function build(units) {
return class Reader {
    constructor() {
        this.hits=0;
        this.watch={guard:0};
        this.rows=[{bytes:new Uint8Array([65,66]),value:"yes"}];
        this.child=this;
    }
    lookup(input, offset, count) {
        outer: for (const row of this.rows) {
            const bytes=row.bytes;
            for (let i=0;i<count;i++) {
                if (bytes[i]!==input[offset+i]) continue outer;
            }
            return row.value;
        }
        return null;
    }
    inner(input, offset, count) {
        const value=this.lookup(input,offset,count);
        if(value!=null) {
            this.hits++;
            return value;
        }
        return units(input,offset,count);
    }
    outer(input, count) {
        const value=this.child.inner(input,0,count);
        this.hits++;
        this.watch.guard;
        return value;
    }
}
}
const Reader=build(units);
function drive(reader, data) {
    let out="";
    for(let i=0;i<30;i++) {
        data[1]=i%2?66:67;
        out+=reader.outer(data,2);
    }
    print(reader.hits,out);
}
const r=new Reader(), x=new Uint8Array([65,66]);
drive(r,x);
let observations=0, explode=false;
Object.defineProperty(r.watch,"guard",{get(){observations++;if (explode) throw "!";return 1;}});
drive(r,x);
print(observations,r.hits);
explode=true;
try {drive(r,x);} catch(e){print(e,r.hits,observations);}
explode=false;
const original=String.fromCharCode;
String.fromCharCode=function(){observations++;return "other";};
drive(r,x);
String.fromCharCode=original;
r.child=new Reader();
r.child.lookup=function(){observations++;return "m";};
drive(r,x);
print(observations,r.hits,r.child.hits);
// The lookup and the outer update write one aliased slot. The old
// writable route must fail before touching a newly read-only property.
const locked=new Reader();
drive(locked,x);
Object.defineProperty(locked,"hits",{writable:false});
try {drive(locked,x);} catch(e){print("blocked",locked.hits,e.name);}
Object.defineProperty(locked,"hits",{writable:true});
drive(locked,x);
Object.defineProperty(locked,"hits",{writable:false});
try {drive(locked,x);} catch(e){print("blocked",locked.hits,e.name);}
"#;

#[test]
fn nested_alias_and_observer() {
    if std::env::var("IBEX_AOT_TRANSACTIONS").as_deref() != Ok("1") {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "transactions::nested_alias_and_observer",
                "--nocapture",
            ])
            .env("IBEX_AOT_TRANSACTIONS", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let ibc = compile_js(SOURCE);
    let (emit, root) = trained(&ibc);
    let text = ibex_aot::emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(text.contains(&format!("ibex_aot_tx_root_{}(vm,", root)));
    let expected = run_interpreted(&ibc, false, false);
    assert!(expected.0.contains("30 90"), "{expected:?}");
    assert!(expected.0.contains("blocked 45 TypeError"), "{expected:?}");
    assert!(expected.0.ends_with("blocked 90 TypeError"), "{expected:?}");
    let dir = TempDir::new("tx");
    let bin = dir.path().join("check").with_extension(EXE_EXTENSION);
    let trace = text.replace("if (ok) { *budget=left;","if (ok) { fputs(\"hit\\n\",stderr); *budget=left;")
        .replace("tx_rollback(&journal);","if(journal.count==2)fputs(\"undo-pair\\n\",stderr); if(nursery!=vm->nursery_ptr)fputs(\"undo-allocation\\n\",stderr);tx_rollback(&journal);");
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
    assert!(
        output.status.success()
            && events.contains("hit")
            && events.contains("undo-pair")
            && events.contains("undo-allocation"),
        "{events}"
    );
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
}

fn trained(ibc: &[u8]) -> (ibex_aot::EmitOptions, u32) {
    let v = ibex_bc::verify_module_header(ibc).unwrap();
    let id = |name: &str| {
        (0..v.header.num_functions)
            .find(|&i| {
                v.string_to_rust(v.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let mut fb = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(ibc),
        ..Default::default()
    };
    for (parent, target) in [
        ("drive", "outer"),
        ("outer", "inner"),
        ("inner", "lookup"),
        ("inner", "units"),
    ] {
        let owner = id(parent);
        let f = analyze_function(&v, owner).unwrap();
        let call = f
            .insts
            .iter()
            .find(|i| {
                matches!(
                    (target, i.op),
                    ("outer", CallProp2 { .. })
                        | ("inner" | "lookup", Call { argc: 3, .. })
                        | ("units", Call3 { .. })
                )
            })
            .unwrap_or_else(|| panic!("{parent} {target}: {:?}", f.insts));
        fb.mono_calls
            .insert((owner, (call.pc + call.len - 1) as u32), (id(target), 1000));
    }
    (
        ibex_aot::EmitOptions {
            pgo_feedback: Some(Arc::new(fb)),
            ordinary: true,
            ..Default::default()
        },
        id("outer"),
    )
}

// @ref LLP 0037.000#178 — require proof of every continuation read,
// payload bit and surrogate. A different conversion keeps its own loop.
const HIGH: &str = r#"
else if ((x&224)===192) {
    const b=input[i++]&63;
    out.push((x&31)<<6|b);
} else if ((x&240)===224) {
    const b=input[i++]&63;
    const c=input[i++]&63;
    out.push((x&15)<<12|b<<6|c);
} else if ((x&248)===240) {
    const b=input[i++]&63;
    const c=input[i++]&63;
    const d=input[i++]&63;
    let code=(x&7)<<18|b<<12|c<<6|d;
    if(code>65535) {
        code-=65536;
        out.push(55296|((code>>>10)&1023));
        code=56320|(code&1023);
    }
    out.push(code);
} else out.push(32);
"#;

#[test]
fn verified_units() {
    if std::env::var("IBEX_AOT_IBEX4_BYTES").as_deref() != Ok("utf8")
        || std::env::var("IBEX_AOT_TRANSACTIONS").as_deref() != Ok("1")
    {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "transactions::verified_units", "--nocapture"])
            .env("IBEX_AOT_TRANSACTIONS", "1")
            .env("IBEX_AOT_IBEX4_BYTES", "utf8")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let main = SOURCE.split_once("function drive").unwrap().0.to_owned()
        + r#"
function drive(reader, data) {
    let s; const count=data.length;
    for(let i=0;i<5;i++) s=reader.outer(data,count);
    print(s.length,s.charCodeAt(0),s.charCodeAt(s.length-1),reader.hits);
}
const r=new Reader();
function run(items){drive(r,new Uint8Array(items))}
run([195,169]);
run([230,157,177]);
run([240,159,166,128]);
run([65,195,169,230,157,177,240,159,166,128]);
run([244,143,191,191]);
// Overlong, invalid continuation, lone surrogate, truncated.
run([192,175,65,66,67]);
run([226,33,172,65,66,67]);
run([237,160,128,65,66,67,68]);
run([65,66,65,66,65,66,65,226]);
chunk=2;
run([240,159,166,128]);
String.fromCharCode=function(){throw 39};
try{run([195,169])}catch(e){print("threw",e,r.hits)}
"#;
    // The preceding byte comparison requires a complete, in-bounds
    // left span. Give it a mismatch of sufficient length in every case.
    let source = main
        .replace("else out.push(32);", HIGH)
        .replace("new Uint8Array([65,66])", "new Uint8Array(16)");
    let emit = |src: &str| {
        let ibc = compile_js(src);
        let text = ibex_aot::emit_c_module_with_options(&ibc, &trained(&ibc).0).unwrap();
        let marker = "return tx_collect(vm,closure,a0,a1,a2,";
        let layout = text
            .split_once(marker)
            .unwrap()
            .1
            .split_once("ULL")
            .unwrap()
            .0
            .parse::<u64>()
            .unwrap();
        (ibc, text, layout.to_le_bytes()[5])
    };
    let (ibc, text, mode) = emit(&source);
    assert_eq!(mode, 2);
    for (old, new) in [
        ("&31", "&15"),
        ("<<12|b<<6|c", "<<12|b<<5|c"),
        ("i++]&63", "i]&63"),
        (">>>10", ">>>9"),
        ("65536", "65535"),
        ("56320", "56321"),
        ("out.push(code)", "out.push(32)"),
        ("const b=input", "print(x); const b=input"),
    ] {
        let changed = source.replacen(old, new, 1);
        assert_ne!(source, changed);
        assert_eq!(emit(&changed).2, 1, "{old}");
    }
    let dir = TempDir::new("verified_units");
    let bin = dir.path().join("units").with_extension(EXE_EXTENSION);
    let trace = text.replace(
        "*left=vm->fuel_budget_left;",
        "if(ok)fprintf(stderr,\"accepted %.0f\\n\",u64_to_f64(a2)); *left=vm->fuel_budget_left;",
    );
    let events = unit_events(&ibc, &trace, &bin);
    for n in [2, 3, 4, 10] {
        assert!(events.contains(&format!("accepted {n}\n")), "{events}");
    }
    for n in [5, 6, 7, 8] {
        assert!(!events.contains(&format!("accepted {n}\n")), "{events}");
    }
    let reference = run_interpreted(&ibc, false, false);
    assert!(reference.0.contains("threw 39"), "{reference:?}");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), reference);
    }
    for slice in [17, 31, 65, 257] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(slice), false),
            run_step_fuel_interp(&ibc, slice, false)
        );
    }
}

fn unit_events(ibc: &[u8], trace: &str, bin: &Path) -> String {
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(ibc),
        bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let output = Command::new(bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && !events.contains("runtime error"),
        "{events}"
    );
    events.into_owned()
}

// @ref LLP 0037.000.000#4 — a zero count can bypass the spread only
// when the false edge returns the exact initial literal. Neither an
// observable coercion nor an altered empty edge can take this path.
#[test]
fn empty_units() {
    if std::env::var("IBEX_AOT_IBEX4_BYTES").as_deref() != Ok("utf8-empty")
        || std::env::var("IBEX_AOT_TRANSACTIONS").as_deref() != Ok("1")
    {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "transactions::empty_units", "--nocapture"])
            .env("IBEX_AOT_TRANSACTIONS", "1")
            .env("IBEX_AOT_IBEX4_BYTES", "utf8-empty")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let source = SOURCE.split_once("function drive").unwrap().0.replace(
        "return units(input,offset,count);",
        "return units(input,this.start,this.size);",
    ) + r#"
function drive(r, x) { let s; for(let i=0;i<3;i++)s=r.outer(x,1); return s; }
const r=new Reader(), x=new Uint8Array([90]);
r.start=0; r.size=1;
print("warm",drive(r,x),drive(r,x));
r.size=0;
for(let i=0;i<5;i++) print("zero",drive(r,x).length,r.hits);
r.size=-0;
String.fromCharCode=function(){throw "converted"};
print("minus",drive(r,x).length,r.hits);
r.start={valueOf(){print("coerce");throw "start"}};
try{drive(r,x)}catch(e){print(e,r.hits)}
r.start=0;
r.size={valueOf(){throw "size"}};
try{drive(r,x)}catch(e){print(e,r.hits)}
r.size=1;
try{drive(r,x)}catch(e){print(e,r.hits)}
"#;
    let emit = |src: &str| {
        let ibc = compile_js(src);
        let text = ibex_aot::emit_c_module_with_options(&ibc, &trained(&ibc).0).unwrap();
        (ibc, text)
    };
    let marker = "*result=PTAG_STRING|literal;";
    let (ibc, text) = emit(&source);
    assert!(text.contains(marker));
    let other = source.replace("return text;", r#"else throw "empty"; return text;"#);
    assert_ne!(other, source);
    assert!(!emit(&other).1.contains(marker));
    let dir = TempDir::new("empty_units");
    let bin = dir.path().join("empty").with_extension(EXE_EXTENSION);
    let trace = text.replace(marker, &format!(r#"{marker} fputs("empty hit\n",stderr);"#));
    let events = unit_events(&ibc, &trace, &bin);
    assert!(events.matches("empty hit").count() >= 2, "{events}");
    let expected = run_interpreted(&ibc, false, false);
    assert!(
        expected
            .0
            .ends_with("minus 0 24\ncoerce\nstart 24\nsize 24\nconverted 24"),
        "{expected:?}"
    );
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
        for step in [17, 31, 65] {
            assert_eq!(
                run_aot_bin(&bin, stress, Some(step), false),
                run_step_fuel_interp(&ibc, step, false)
            );
        }
    }
}
