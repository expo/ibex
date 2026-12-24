//! @ref LLP 0037.000.000#4 — native effects commit once. Replacing
//! the method or requiring an accessor keeps the original call path.
use super::*;

// @ref LLP 0037.000#207 — compiled reads must see the inherited value
// after deletion and the new own slot after re-adding the same name.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn tail_delete() {
    let dir = workspace("tail_delete");
    fs::write(
        dir.join("main.mjs"),
        r#"
function read(o) { return o.x }
function remove(o,k) { delete o[k]; return read(o) }
let calls=0
const proto={}, o=Object.create(proto), peer=Object.create(proto)
o.x=2; peer.x=4
console.log("first",read(o),remove(o,"x"),read(peer))
o.x=5
Object.defineProperty(proto,"x",{get(){calls++;throw 37}})
try { remove(o,"x") } catch (e) { console.log("caught",e,calls) }
o[1]=9; delete o[1]; o.z=10
Object.defineProperty(o,"x",{value:11,writable:true,enumerable:true,configurable:true})
console.log("last",read(o),read(peer),Object.keys(o).join(),calls)
"#,
    )
    .unwrap();
    let control = compile(&dir, "empty");
    for mode in ["ordinary", "check-change"] {
        assert_eq!(compile(&dir, mode)["ibcSha256"], control["ibcSha256"]);
    }
    // The empty table links the same runtime. Pin the reference fuel
    // independently so a change shared by both builds cannot hide here.
    let reference = run(&dir, "empty", false, None);
    assert!(reference.result.events.iter().any(|e| e == "fuel_spent=5"));
    compare_budgets(&dir, &["ordinary", "check-change"], |log| {
        assert_eq!(
            log.trim(),
            "first 2 undefined 4\ncaught 37 1\nlast 11 4 z,x 1"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn native_sites() {
    let dir = workspace("native_sites");
    fs::write(
        dir.join("main.mjs"),
        r#"
function put(a,x){return a.push(x)}
function take(a){return a.pop()}
function safe(n){return Number.isSafeInteger(n)}
function unit(s,n){return s.charAt(n)}
let a=[{n:1},{n:2},{n:3}]
console.log("pop",take(a).n,take(a).n)
console.log("push",put(a,{n:4}),put(a,{n:5}),a.length,take(a).n)
console.log("number",safe(-0),safe(1.5),safe(9007199254740992),safe("1"))
console.log("units",unit("ab",1),unit("aĀ",1),unit("ab",-0.5))
delete a[1]
console.log("hole",take(a),a.length)
a.push=function(x){console.log("own",x);return 4}
console.log("method",put(a,"data"))
Object.defineProperty(a,"pop",{get(){console.log("access");throw 42}})
try{take(a)}catch(e){console.log("throw",e)}
"#,
    )
    .unwrap();
    assert!(
        Command::new(dir.join("ibex3c"))
            .current_dir(&dir)
            .args(["main.mjs", "-o", "guest.ibc"])
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let mut data = format!("# hash={:016x}\n", graph.digest);
    for (name, bid) in [("put", 33), ("take", 34), ("safe", 453), ("unit", 72)] {
        let f = graph
            .bodies
            .iter()
            .find(|f| view.string_to_rust(f.meta.name_str).as_deref() == Some(name))
            .unwrap();
        let i = graph.functions[f.fn_id as usize].calls[0].index;
        let inst = &f.insts[i];
        data.push_str(&format!(
            "fn {}\nvalues {} {} 0 {bid} 60000\n",
            f.fn_id,
            f.fn_id,
            inst.pc + inst.len - 1
        ));
    }
    fs::write(dir.join("predicted.pgo"), data).unwrap();
    let expected = compile(&dir, "empty");
    let modes = ["check-primitives", "check-change"];
    for mode in modes {
        assert_eq!(expected["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let text = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        if mode == "check-change" {
            for family in ["array", "constructor", "text"] {
                let get = format!("ib4_{family}_method(vm,cage,");
                assert!(text.contains(&get), "{get}");
            }
        }
        assert!(text.contains(",453u,(uint64_t[])") && text.contains(",72u,(uint64_t[])"));
    }
    check_entry(&dir, "check-change");
    compare_budgets(&dir, &modes, |log| {
        assert!(
            log.contains("pop 3 2\npush 2 3 3 5\nnumber true false false false\nunits b Ā a"),
            "{log}"
        );
        assert!(
            log.contains("hole undefined 1\nown data\nmethod 4\naccess\nthrow 42"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000#113 — a matching property name never entitles
/// the compiler to skip either the method guard or a fresh key test.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn collections() {
    let dir = workspace("collections");
    fs::write(
        dir.join("main.mjs"),
        r#"
function read(m,k){return m.get(k)}
function has(m,k){return m.has(k)}
function put(m,k,v){return m.set(k,v)}
function relay(f,m,k){return f(m,k)}
let a=new Map(), b=new Set(), c=new WeakMap(), probe={}
for(let i=0;i<4;i++){
  if(put(a,i,i+1)!==a) throw "identity"
  b.add(i)
  c.set(probe, i)
  console.log("step", relay(read,a,i), has(a,i), has(b,i), read(c,probe))
}
a.delete(0)
console.log("gone", read(a,0), has(a,0))
put(a,-0,42)
console.log("same", read(a,0), has(a,-0))
put(a,probe,19)
put(a,"tag",23)
console.log("keys",read(a,probe),read(a,"tag"))
let save=Map.prototype.get
Map.prototype.get=Map.prototype.has
console.log("replaced", read(a,"tag"),read(a,"gone"))
Map.prototype.get=save
a.get=save.bind(a, "tag")
console.log("bound",read(a,"gone"))
delete a.get
b.has=function(){console.log("own");return 35}
console.log("shadow",has(b,1))
Object.defineProperty(a,"get",{get(){console.log("getter");throw 37}})
try { read(a,"tag") } catch(e) {console.log("caught",e)}
"#,
    )
    .unwrap();
    // Exercise the guarded name and arity policy without a training file.
    let mode = "check-collections";
    let reference = compile(&dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(c.contains("==BID_MAP_SET &&"));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert!(log.contains("step 4 true true 3\ngone undefined false\nsame 42 true\nkeys 19 23\nreplaced true false\nbound 23\nown\nshadow 35\ngetter\ncaught 37"),"{log}");
    });
    fs::remove_dir_all(dir).unwrap();
}

pub(super) fn selection(dir: &Path) -> &'static str {
    if dir.join("inline.json").is_file() {
        "inline.json"
    } else {
        "all"
    }
}

pub(super) fn configure<'a>(cmd: &mut Command, mode: &'a str) -> &'a str {
    let mode = if mode == "check-rejections" {
        cmd.env("IBEX_AOT_IBEX4_REJECTIONS", "check");
        "check-shared"
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_REJECTIONS");
        mode
    };
    if mode == "origins" {
        cmd.env("IBEX_AOT_IBEX4_REACH", "calls");
    } else if mode == "steps" {
        cmd.env("IBEX_AOT_IBEX4_REACH", "traversals");
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_REACH");
    }
    if mode == "scan" {
        cmd.env("IBEX_AOT_IBEX4_TEXT_SPANS", "scan");
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_TEXT_SPANS");
    }
    if matches!(mode, "steps" | "check-steps") {
        cmd.env("IBEX_AOT_IBEX4_STEP", "check-keys");
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_STEP");
    }
    if matches!(mode, "shared" | "check-shared") {
        cmd.env("IBEX_AOT_IBEX4_LINK", "cursor");
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_LINK");
    }
    if mode == "check-change" {
        cmd.env("IBEX_AOT_IBEX4_KEYS", "check")
            .env("IBEX_AOT_IBEX4_FRAME", "builtin")
            .env("IBEX_AOT_IBEX4_DISPATCH", "all")
            .env("IBEX_AOT_IBEX4_METHODS", "family")
            .env("IBEX_AOT_IBEX4_TEXT", "all")
            .env("IBEX_AOT_IBEX4_BINDINGS", "siblings")
            .env("IBEX_AOT_IBEX4_FIELDS", "check-numbers")
            .env("IBEX_AOT_IBEX4_LOOP_VALUES", "check")
            .env("IBEX_AOT_IBEX4_WORDS", "check-classes");
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_KEYS")
            .env_remove("IBEX_AOT_IBEX4_FRAME")
            .env_remove("IBEX_AOT_IBEX4_DISPATCH")
            .env_remove("IBEX_AOT_IBEX4_METHODS")
            .env_remove("IBEX_AOT_IBEX4_TEXT")
            .env_remove("IBEX_AOT_IBEX4_BINDINGS")
            .env_remove("IBEX_AOT_IBEX4_FIELDS")
            .env_remove("IBEX_AOT_IBEX4_LOOP_VALUES")
            .env_remove("IBEX_AOT_IBEX4_WORDS");
    }
    if mode == "check-shapes" {
        cmd.env("IBEX_AOT_IBEX4_SHAPES", "check-getter");
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_SHAPES");
    }
    if mode == "check-common" {
        cmd.env("IBEX_AOT_IBEX4_COMMON", "both")
            .env("IBEX_AOT_IBEX4_STORES", "cells");
    } else {
        cmd.env_remove("IBEX_AOT_IBEX4_COMMON")
            .env_remove("IBEX_AOT_IBEX4_STORES");
    }
    cmd.env_remove("IBEX_AOT_IBEX4_LENGTHS");
    cmd.env_remove("IBEX_AOT_IBEX4_METHOD_GUARDS");
    cmd.env_remove("IBEX_AOT_IBEX4_CURSOR");
    if mode == "check-static-sites" {
        cmd.env("IBEX_AOT_IBEX4_REACH", "loops")
            .env("IBEX_AOT_IBEX4_BINDINGS", "siblings")
            .env("IBEX_AOT_IBEX4_METHOD_GUARDS", "demand");
        "check-index"
    } else if matches!(mode, "check-static-demand" | "check-static-length") {
        cmd.env("IBEX_AOT_IBEX4_REACH", "loops");
        if mode == "check-static-length" {
            cmd.env("IBEX_AOT_IBEX4_LENGTHS", "static");
        } else {
            cmd.env("IBEX_AOT_IBEX4_METHOD_GUARDS", "demand");
        }
        "check-index"
    } else if mode == "check-static-cursor" {
        cmd.env("IBEX_AOT_IBEX4_REACH", "loops")
            .env("IBEX_AOT_IBEX4_CURSOR", "static");
        "check-change"
    } else if matches!(mode, "check-demand" | "check-demand-fixed") {
        cmd.env("IBEX_AOT_IBEX4_METHOD_GUARDS", "demand");
        if mode == "check-demand-fixed" {
            "check-fixed"
        } else {
            "check-index"
        }
    } else if mode == "check-producer" {
        cmd.env("IBEX_AOT_IBEX4_LENGTHS", "producer");
        "check-index"
    } else if matches!(mode, "check-static" | "check-leaves") {
        cmd.env("IBEX_AOT_IBEX4_REACH", "loops")
            .env("IBEX_AOT_IBEX4_LOOP_VALUES", "check")
            .env("IBEX_AOT_TRANSACTIONS", "1")
            .env("IBEX_AOT_IBEX4_BYTES", "utf8");
        "check-change"
    } else {
        mode
    }
}

// @ref LLP 0037.000.000#4 — transfer a cell through two closures,
// mutate an older receiver and compare text through different views.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn young_writes_and_comparisons() {
    let dir = workspace("young");
    fs::write(
        dir.join("main.mjs"),
        r#"
function pair(n) {
    return {add(x) {n+=x},read() {return n}}
}
function save(t,v) {t.v=v;return t.v}
function holder() {
    let slot=0
    return [x=>{slot=x},()=>slot]
}
let [write,read]=holder()
let nums=[-268435457,-268435456,268435455,268435456,-0,0,1.25,NaN,Infinity,-Infinity]
let roundtrip=0
for (let x of nums) {write(x);if(Object.is(read(),x))roundtrip++}
console.log("roundtrip",roundtrip)
function eq(a,b) {return a===b}
let a={v:null},b=pair(8)
let t=save(a,b)
t.add(4)
let items=[t,save(a,pair(9))]
console.log(items[0].read(),items[1].read(),a.v===items[1])
console.log(save(a,1.5),save(a,'x'),save(a,false),save(a,null))
const s="Ăbcá"
console.log(eq(s.slice(1),"bcá"),eq(s,"bcá"),eq("ā", "a"),eq("",""),eq("ba","ab"))
Object.defineProperty(a,'v',{set(value){console.log('set',value.read());throw 19}})
try{save(a,b)}catch(e){console.log('caught',e)}
"#,
    )
    .unwrap();
    let base = compile(&dir, "empty");
    let mode = "check-common";
    assert_eq!(base["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let text = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(text.contains("#define IBEX_COMMON_WRITE 1"));
    assert!(text.contains("#define IBEX_COMMON_COMPARE 1"));
    assert!(text.contains("#define IBEX_INTEGER_STORE(slot)"));
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains("roundtrip 10\n12 9 true\n1.5 x false null"),
            "{log}"
        );
        assert!(
            log.contains("true false false true false\nset 12\ncaught 19"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#165 — same shape with different capacities. Invalidate
// the header when a getter changes a later read, throws or is replaced.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn logical_fields_and_getter_effects() {
    let dir = workspace("logical_fields");
    fs::write(
        dir.join("main.mjs"),
        r#"
let calls=0
const proto={get value(){
    ++calls
    this.p9+=1
    if(calls===3)throw this.p9
    return calls
}}
function Narrow(){}
function make(ctor,n){
    const x=ctor ? new Narrow() : {}
    Object.setPrototypeOf(x,proto)
    for(let i=0;i<10;i++) x["p"+i]=n+i
    return x
}
function read(x){console.log(x.p9,x.value,x.p9)}
const a=make(false,1), b=make(true,11)
read(a)
read(b)
try{read(a)}catch(e){console.log("caught",e)}
Object.defineProperty(proto,"value",{get:undefined})
read(b)
Object.defineProperty(proto,"value",{get(){delete this.p9;return 7}})
read(a)
console.log(calls)
"#,
    )
    .unwrap();
    let base = compile(&dir, "empty");
    let mode = "check-shapes";
    assert_eq!(base["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let text = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(text.contains("aot_read_own_sv(cage, _o, _ic"));
    assert!(text.contains("(_ac & STAG_MASK) == STAG_CELL"));
    assert!(text.contains("_kind != _hit || _probe != _gv"));
    compare_budgets(&dir, &[mode], |log| {
        assert!(log.contains("10 1 11\n20 2 21\ncaught 12"), "{log}");
        assert!(log.contains("21 undefined 21\n12 7 undefined\n3"), "{log}");
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000.000#3 — a profile only chooses the first compact
// tag to test. Every load has to handle a different live representation.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn checked_value_classes() {
    use ibex_aot::analyze::DecodedOp::*;
    let dir = workspace("value-classes");
    fs::write(
        dir.join("main.mjs"),
        r#"
let captured="abc"
function read(row,list,i){
    console.log(row.x, row.label, row.flag, row.missing, row.base, list[0], list[i], captured)
}
const row={x:4,label:"tag",flag:true,missing:undefined,base:null}
const list=[12,"ok"]
read(row,list,1)
row.flag=false
read(row,list,1)
row.x=-0
row.label=13.5
row.flag="changed"
row.missing=8
row.base=true
list[0]=null
list[1]=false
captured=42
read(row,list,1)
Object.defineProperty(row,"label",{get(){console.log("hit");throw 43}})
try{read(row,list,0)}catch(e){console.log("caught",e)}
"#,
    )
    .unwrap();
    assert!(
        Command::new(dir.join("ibex3c"))
            .current_dir(&dir)
            .args(["main.mjs", "-o", "guest.ibc"])
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let f = graph
        .bodies
        .iter()
        .find(|f| view.string_to_rust(f.meta.name_str).as_deref() == Some("read"))
        .unwrap();
    let id = f.fn_id;
    let mut data = format!("# hash={:016x}\nfn {id}\n", graph.digest);
    for i in &f.insts {
        let k: u64 = match i.op {
            GetById { atom, ic, .. } => {
                data.push_str(&format!("ic {id} {ic} 1\n"));
                match view.string_to_rust(atom.into()).as_deref() {
                    Some("x") => 1,
                    Some("label") => 4,
                    Some("flag") => 8,
                    Some("missing") => 1024,
                    Some("base") => 2048,
                    _ => 16,
                }
            }
            GetByIdx { .. } => 1,
            GetByVal { .. } | LoadCell { .. } => 4,
            _ => continue,
        };
        data.push_str(&format!("values {id} {} {} 0 60000\n", i.pc, k << 32));
    }
    fs::write(dir.join("predicted.pgo"), data).unwrap();
    let base = compile(&dir, "empty");
    let mode = "check-change";
    assert_eq!(base["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(c.contains("#define IB4_CHECK_WORD"));
    for name in ["integer", "text", "flag", "missing", "null"] {
        assert!(
            c.contains(&format!("ib4_unpack_{name}(cage, _sv)")),
            "{name}"
        );
    }
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains(
                "4 tag true undefined null 12 ok abc\n4 tag false undefined null 12 ok abc"
            ),
            "{log}"
        );
        assert!(
            log.contains("13.5 changed 8 true null false 42\nhit\ncaught 43"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

fn numeric_sites(view: &ibex_bc::ModuleView<'_>, child: u32, data: &mut String) {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    for inst in analyze_function(view, child).unwrap().insts {
        if let DecodedOp::GetById { ic, .. } = inst.op {
            data.push_str(&format!(
                "ic {child} {ic} 1\nvalues {child} {} 8589934624 0 60000\n",
                inst.pc
            ));
        }
    }
}

// @ref LLP 0037.000#175 — only locations survive a comparison.
// An unexpected type, shape or getter keeps source order and short circuiting.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn numeric_parameters() {
    let dir = workspace("numeric");
    fs::write(
        dir.join("main.mjs"),
        r#"
function overlaps(a,b) { return a.lo <= b.hi && a.hi >= b.lo }
function total(a,rows) {
    let sum=0
    for(let i=0;i<rows.length;i++) if(overlaps(a,rows[i])) sum++
    return sum
}
let a={lo:-0,hi:2.5}, b={hi:5,lo:2}, c={lo:3,hi:4}, d={lo:NaN,hi:3}
let rows=[a,b,c,d,b,a,c,b,a,b]
for(let i=0;i<3;i++) console.log("count",total(a,rows))
a.hi=3.25
console.log("changed",total(a,rows))
b.lo={valueOf(){console.log("coerce");return 12}}
console.log("other",total(a,[a,c,b,a]))
Object.defineProperty(c,"lo",{get(){console.log("getter");throw 42}})
c.hi=-1
console.log("short",total(a,[a,c]))
c.hi=0
try { total(a,[a,a,c]) } catch(e) { console.log("caught",e) }
"#,
    )
    .unwrap();
    let (_, child) = predict(&dir, "total", "overlaps", 60_000);
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    numeric_sites(&view, child, &mut data);
    fs::write(path, data).unwrap();
    let mode = "check-change";
    let reference = compile(&dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(code.contains("goto general_fields;"));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert_eq!(log.matches("count 7").count(), 3);
        assert!(
            log.contains("changed 9\ncoerce\nother 3\nshort 1\ngetter\ncaught 42"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#177 — only step receives training and a native entry.
// Reuse its location inside other, then change each live assumption.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn unselected_method() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("sibling");
    fs::write(
        dir.join("main.mjs"),
        r#"
function step(){ this.value+=1; return this.value }
function other(){ this.value+=2; return this.value }
function scan(n){
    let total=0
    for(let i=0;i<n;i++){ total+=this.step(); total+=this.other() }
    return total
}
let o={value:0,step,other,scan}
console.log("start",o.scan(2),o.scan(2),o.scan(2),o.value)
o.value=0.5
console.log("fraction",o.scan(1),o.value)
o.value=268435454
console.log("overflow",o.scan(1),o.value)
o.value=2
o.other=function(){console.log("changed",this.value);throw 17}
try{o.scan(2)}catch(e){console.log("caught",e,o.value)}
o.other=other
Object.defineProperty(o,"value",{get(){return 8},set(x){console.log("setter",x)}})
console.log("access",o.scan(1))
Object.defineProperty(o,"other",{get(){console.log("getter");throw 31}})
try{o.scan(1)}catch(e){console.log("threw",e)}
"#,
    )
    .unwrap();
    let (caller, target) = predict(&dir, "scan", "step", 60_000);
    fs::write(dir.join("inline.json"), format!("[{caller},{target}]")).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    for inst in analyze_function(&view, target).unwrap().insts {
        let (ic, mask) = match inst.op {
            DecodedOp::GetById { ic, .. } => (ic, 32u64 | (1u64 << 32)),
            DecodedOp::PutById { ic, .. } => (ic, 32u64 | (1u64 << 16)),
            _ => continue,
        };
        data.push_str(&format!(
            "ic {target} {ic} 1\nvalues {target} {} {mask} 0 60000\n",
            inst.pc
        ));
    }
    fs::write(path, data).unwrap();
    let mode = "check-change";
    let reference = compile(&dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(code.contains("ib4_smi_store(c+place.storage+place.offset,next)"));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains("start 14 38 62 18\nfraction 5 3.5\noverflow 536870912 268435457"),
            "{log}"
        );
        assert!(
            log.contains(
                "changed 3\ncaught 17 3\nsetter 9\nsetter 10\naccess 16\nsetter 9\ngetter\nthrew 31"
            ),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn text_inputs() {
    let dir = workspace("text-inputs");
    fs::write(dir.join("main.mjs"),r#"
function cut(x,b,e){return x.slice(b,e)}
function sub(x,b,e){return x.substring(b,e)}
function prefix(x,q,i){return x.startsWith(q,i)}
function suffix(x,q,i){return x.endsWith(q,i)}
function find(x,q,i){return x.indexOf(q,i)}
function has(x,q,i){return x.includes(q,i)}
function code(i){return String.fromCharCode(i)}
function text(x){return String(x)}
let data="mañana"
console.log("latin",cut(data,1,5),sub(data,2,4),prefix(data,"ña",2),suffix(data,"an",5),find(data,"an",1),has(data,"aa",0))
console.log("bounds",cut(data,-2,99),sub(data,5,3),find(data,"",6),prefix(data,"",6),has(data,"",7))
console.log("units",cut("🙂xy",2,4),code(65),code(294),text("é"),text(17))
console.log("custom",cut({slice(a,b){return a+b}},2,7),cut(data,{valueOf(){console.log("convert");return 3}},5))
const altered={get slice(){console.log("getter");throw 71}}
try{cut(altered,0,1)}catch(e){console.log("caught",e)}
const q="x".repeat(64)
console.log("length",cut(q+"y",0,64)===q,sub(q+"yz",1,66).length,find(q+"ab","ab",0))
console.log("fraction",cut(data,1.5,3.1),prefix(data,"m",0.1),suffix(data,"",undefined),code(66.5))
"#).unwrap();
    assert!(
        Command::new(dir.join("ibex3c"))
            .current_dir(&dir)
            .args(["main.mjs", "-o", "guest.ibc"])
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let mut data = format!("# hash={:016x}\n", graph.digest);
    for (name, bid) in [
        ("cut", 62),
        ("sub", 63),
        ("prefix", 66),
        ("suffix", 67),
        ("find", 64),
        ("has", 65),
        ("code", 61),
        ("text", 60),
    ] {
        let f = graph
            .bodies
            .iter()
            .find(|f| view.string_to_rust(f.meta.name_str).as_deref() == Some(name))
            .unwrap();
        let id = f.fn_id;
        data.push_str(&format!("fn {id}\n"));
        let op = &f.insts[graph.functions[id as usize].calls[0].index];
        data.push_str(&format!(
            "values {id} {} 0 {bid} 60000\n",
            op.pc + op.len - 1
        ));
    }
    fs::write(dir.join("predicted.pgo"), data).unwrap();
    let base = compile(&dir, "empty");
    let mode = "check-change";
    assert_eq!(base["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(c.matches("ib4_resolved_text(vm,cage,").count() >= 8);
    compare_budgets(&dir, &[mode], |log| {
        assert!(log.contains("latin añan ña true true 3 false"), "{log}");
        assert!(
            log.contains("length true 65 64\nfraction añ true true B"),
            "{log}"
        );
        assert!(
            log.contains("convert\ncustom 9 an\ngetter\ncaught 71"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#189 — use the same compiled site with several key
// classes. The last access throws after all four operands have moved.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn indexed_and_native_calls() {
    use ibex_aot::{analyze::DecodedOp, pgo_feedback::ValueFeedback as V};
    let dir = workspace("computed-keys");
    let args = (0..52).map(|n| format!(",a{n}")).collect::<String>();
    fs::write(
        dir.join("main.mjs"),
        r#"
function read(o,k,s,t,w,i){return [o[k],o[s],t[i],w[i]].join("/")}
function round(f,xARGS){ return f(x) }
function list(f,xARGS){ return f(x) }
function put(a,xARGS){ return a.push(x) }
function apply(f,xARGS){
    if(x===42){f(0);f(1);f(2);f(3);f(4);f(5);f(6);f(7);f(8);f(9)}
    return f(x)
}
let n=0, sym=Symbol("token"), row={name:"v",[sym]:9}, words=new Uint32Array([7,8])
for(let j=0;j<3;++j)console.log(read(row,"name",sym,"hi",words,1))
console.log(read(row,sym,"name","hĀ",words,-0))
console.log(read(row,"name",sym,"hĀ",["one","two"],1))
let result=[]
console.log(round(Math.round,-1.5),1/round(Math.round,-0.5),round(Math.round,0.49999999999999994),round(Math.round,NaN))
console.log(list(Object.keys,{a:2,b:1}).join(","),list(x=>x+1,9))
console.log(round(Math.round.bind(null,-1.6),3),round(Math.floor,1.9))
try { round(Math.round,{valueOf(){throw 81}}) } catch(e) { console.log("round",e) }
console.log(put(result,"one"),put(result,"two"),result.join(","))
result.push=(x)=>x+"!"
console.log(put(result,"third"),result.length)
console.log(apply(Math.clz32,1),apply(x=>x+7,2))
Object.defineProperty(row,sym,{get(){++n;throw 43}})
try{read(row,"name",sym,"hi",words,0)}catch(e){console.log("caught",e,n)}
"#
        .replace("ARGS", &args),
    )
    .unwrap();
    assert!(
        Command::new(dir.join("ibex3c"))
            .current_dir(&dir)
            .args(["main.mjs", "-o", "guest.ibc"])
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let mut data = format!("# hash={:016x}\n", graph.digest);
    let mut target = 0;
    for f in &graph.bodies {
        let id = f.fn_id;
        match view.string_to_rust(f.meta.name_str).as_deref() {
            Some("read") => {
                data.push_str(&format!("fn {id}\n"));
                let kinds = [
                    (V::PLAIN, V::STRING),
                    (V::PLAIN, V::SYMBOL),
                    (V::STRING, V::SMI),
                    (V::TYPED, V::SMI),
                ];
                let reads = f
                    .insts
                    .iter()
                    .filter(|i| matches!(i.op, DecodedOp::GetByVal { .. }));
                for (inst, (object, key)) in reads.zip(kinds) {
                    let classes = u64::from(object) | (u64::from(key) << 16);
                    data.push_str(&format!("values {id} {} {classes} 0 40000\n", inst.pc));
                }
            }
            Some(name @ ("apply" | "list" | "round" | "put")) => {
                let bid = match name {
                    "apply" => {
                        target = id;
                        104
                    }
                    "list" => 11,
                    "round" => 93,
                    _ => 33,
                };
                let i = graph.functions[id as usize].calls.last().unwrap().index;
                let inst = &f.insts[i];
                data.push_str(&format!(
                    "fn {id}\nvalues {id} {} 0 {bid} 40000\n",
                    inst.pc + inst.len - 1
                ));
            }
            _ => {}
        }
    }
    fs::write(dir.join("predicted.pgo"), data).unwrap();
    let mode = "check-change";
    assert_eq!(
        compile(&dir, "empty")["ibcSha256"],
        compile(&dir, mode)["ibcSha256"]
    );
    let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    for k in ["name", "symbol", "char", "typed"] {
        assert!(c.contains(&format!("ib4_key_{k}(vm,cage,")), "{k}");
    }
    let body = c
        .split_once(&format!("ibex_aot_fn_{target}_body("))
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    assert!(
        body.contains("#define r0 (_fr[0])") && body.contains("ib4_route(vm,cage,_cv,_tv,104u,")
    );
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains("v/9/i/8\n9/v/h/7\nv/9/Ā/two\n-1 -Infinity 0 NaN\na,b 10\n-2 1\nround 81\n1 2 one,two\nthird! 2\n31 9\ncaught 43 1"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#242 — a completed pop stays visible if a later
// callback, getter or push exits to ordinary execution.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn loop_stack() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let dir = workspace("stack");
    fs::write(
        dir.join("main.mjs"),
        r#"
function overlap(a,b) { return a.lo <= b.hi && a.hi >= b.lo }
function drain(a,stack,out,cmp) {
    let n=0
    while (stack.length) {
        const b=stack.pop()
        if (cmp(a,b)) { out.push(b); n++ }
    }
    return n
}
function demo(mode) {
    const a={lo:-0,hi:4}, b={lo:3,hi:7}, c={lo:8,hi:10}
    let stack=[a,c,b,a,b,c,b,a], out=[], calls=0, compare=overlap
    if (mode===1) delete stack[3]
    if (mode===2) Object.freeze(stack)
    if (mode===3) Object.defineProperty(stack,4,{get(){calls++; throw 83}})
    if (mode===4) stack.pop=Array.prototype.shift
    if (mode===5) stack.pop=Array.prototype.pop.bind(stack)
    if (mode===6) out.push=function(x){ calls++; a.hi=2; return Array.prototype.push.call(this,x) }
    if (mode===7) compare=function(x,y){ if(++calls===3) throw 71; return false }
    if (mode===8) b.hi={valueOf(){ ++calls; a.hi=-1; return 8 }}
    if (mode===9) {
        a.lo=11
        Object.defineProperty(a,"hi",{get(){ calls++; throw 36 }})
    }
    let result
    try { result=drain(a,stack,out,compare) } catch(e) { result=typeof e==="number"?e:e.name }
    console.log(mode,result,stack.length,out.length,calls)
}
for(let i=0;i<10;i++) demo(i)
"#,
    )
    .unwrap();
    let (root, child) = predict_call(&dir, "drain", "overlap", 60_000, |s| {
        s.target.is_some() && s.args.len() == 2
    });
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    for inst in analyze_function(&view, root).unwrap().insts {
        let bid = match inst.op {
            DecodedOp::CallProp0 { .. } => 34,
            DecodedOp::CallProp1 { .. } => 33,
            _ => continue,
        };
        data.push_str(&format!(
            "values {root} {} 0 {bid} 60000\n",
            inst.pc + inst.len - 1
        ));
    }
    numeric_sites(&view, child, &mut data);
    fs::write(path, data).unwrap();
    let mode = "check-change";
    let reference = compile(&dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(code.contains("34u,0,&tmp))"), "missing pop");
    assert!(
        code.contains(&format!("ib4_hold_{root}=1")),
        "missing numeric argument"
    );
    assert!(code.contains("ib4_closure(vm, v"), "missing target");
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains("0 6 0 6 0\n1 TypeError 3 3 0\n2 TypeError 8 0 0\n3 83 5 2 1"),
            "{log}"
        );
        assert!(
            log.contains("4 6 0 6 0\n5 6 0 6 0\n6 3 0 3 3\n7 71 5 0 3\n8 1 0 1 3\n9 36 7 0 1"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#242 — the comparison reads the same argument each
// time, but a later inlined call can write its fields through an alias.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn changed_argument() {
    let dir = workspace("changed-argument");
    fs::write(
        dir.join("main.mjs"),
        r#"
function overlap(a,b) { return a.lo <= b.hi && a.hi >= b.lo }
function set(o, x) { o.hi=x }
function walk(a,rows,target,cmp,write) {
    let n=0
    for(let i=0;i<rows.length;i++) {
        if(cmp(a,rows[i])) n++
        write(target,i)
    }
    return n
}
let a={lo:0,hi:4}, b={lo:3,hi:7}, rows=[b,b,b,b,b,b,b,b], other={lo:1,hi:4}
console.log("separate",walk(a,rows,other,overlap,set),other.hi)
console.log("alias",walk(a,rows,a,overlap,set),a.hi)
a.hi=1
console.log("again",walk(a,rows,a,overlap,set),a.hi)
"#,
    )
    .unwrap();
    let (root, child) = predict(&dir, "walk", "overlap", 60_000);
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let writer = graph
        .bodies
        .iter()
        .find(|f| view.string_to_rust(f.meta.name_str).as_deref() == Some("set"))
        .unwrap()
        .fn_id;
    let site = &graph.functions[root as usize].calls[1];
    let call = &graph.bodies[root as usize].insts[site.index];
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    numeric_sites(&view, child, &mut data);
    data.push_str(&format!(
        "fn {writer}\ncall {root} {} {writer} 60000\n",
        call.pc + call.len - 1
    ));
    fs::write(path, data).unwrap();
    let mode = "check-change";
    let reference = compile(&dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(code.contains(&format!("ib4_hold_{root}=0")));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert!(log.contains("separate 8 7\nalias 5 7\nagain 4 7"), "{log}");
    });
    fs::remove_dir_all(dir).unwrap();
}
