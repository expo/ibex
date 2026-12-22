//! @ref LLP 0037.000.000#3 — guard each live built-in, including a
//! forwarded receiver. Only commit a store or allocation at the return.
use super::*;

#[test]
#[ignore = "links the diagnostic runtime and compares every grant"]
fn guarded_return() {
    let dir = workspace("private");
    fs::write(
        dir.join("main.mjs"),
        r#"
function leaf(obj, name, op) {
    if (op === 0) return {original: obj, key: name}
    if (op === 1) {
        if (!obj.includes(name)) obj.push(name)
        return
    }
    if (op === 2) return name.toLowerCase()
    if (Object.prototype.hasOwnProperty.call(obj, name)) return obj[name]
}
let fn = leaf
function use(obj, name, op) {
    try {return fn(obj, name, op, "extra")}
    catch(e) {console.log("caught", e); return -1}
}
fn = leaf
let a = ["a"], b = {item: 9}
for (let i=0; i<5; i++) {
    let pair = use(b, "item", 0)
    if (pair.original !== b || pair.key !== "item") throw "pair"
    use(a, "b", 1)
    console.log("result", use(a, "ABC", 2), use(b, "item", 3))
}
console.log("array", a.length, a[1])
a.includes = function(x) {console.log("includes", x); return false}
a.push = function(x) {console.log("push", x); throw 31}
console.log("changed", use(a, "c", 1))
Object.defineProperty(b, "item", {get(){console.log("read"); throw 32}})
console.log("getter", use(b, "item", 3))
String.prototype.toLowerCase = function(){console.log("lower"); return 8}
console.log("patched", use(a, "ABC", 2))
fn = function(){throw "different"}
console.log("target", use(b, "item", 3))
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "use", "leaf", 60_000);
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let g = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let row = &g.functions[caller as usize].calls[0];
    let pc = g.bodies[caller as usize].insts[row.index].pc;
    let path = dir.join("predicted.pgo");
    let mut profile = fs::read_to_string(&path).unwrap();
    for call in &g.functions[child as usize].calls {
        let inst = &g.bodies[child as usize].insts[call.index];
        let atom = call.site.lookup.unwrap().0;
        let bid = match view.string_to_rust(atom.into()).as_deref() {
            Some("includes") => 38,
            Some("push") => 33,
            Some("toLowerCase") => 70,
            Some("call") => 131,
            other => panic!("unexpected method {other:?}"),
        };
        profile.push_str(&format!(
            "values {child} {} 0 {bid} 60000\n",
            inst.pc + inst.len - 1
        ));
    }
    fs::write(path, profile).unwrap();
    fs::write(dir.join("ordinary.edges"), "").unwrap();
    fs::write(
        dir.join("private.edges"),
        format!("ibex-edge {:016x} {caller} {pc} 59990 10 0\n", g.digest),
    )
    .unwrap();
    let mode = "check-private";
    let reference = compile(&dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(c.contains(&format!("ibex_aot_private_{child}_{caller}_{pc}")));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert_eq!(log.matches("result abc 9").count(), 5);
        assert!(log.contains("array 2 b\nincludes c\npush c\ncaught 31\nchanged -1\nread\ncaught 32\ngetter -1\nlower\npatched 8\ncaught different\ntarget -1"),"{log}");
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000.000#4 — a failed type or field query still owes
// its original call site and may have to enter guest code.
#[test]
#[ignore = "links the diagnostic runtime and compares every grant"]
fn guarded_queries() {
    let dir = workspace("queries");
    fs::write(
        dir.join("main.mjs"),
        r#"
class Box {
    #value=7
    static inspect(x,C,key) {
        if (!(x instanceof C)) return "out"
        if (key in x) return x.#value
        return "absent"
    }
}
let test=Box.inspect
function ask(x,C,key){
    try {return test(x,C,key)}
    catch(e){console.log("caught",e===42 ? 42 : "brand");return -1}
}
test=Box.inspect
let x=new Box
x.item=9
for(let i=0;i<3;i++){
    console.log(ask({},Box,"item"),ask(x,Box,"none"),ask(x,Box,"item"))
}
const other=Object.create(Box.prototype)
other.item=1
console.log(ask(other,Box,"item"))
Object.defineProperty(Box,Symbol.hasInstance,{value(v){console.log("type");throw 42}})
console.log(ask(x,Box,"item"))
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "ask", "inspect", 60_000);
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let row = &graph.functions[caller as usize].calls[0];
    let pc = graph.bodies[caller as usize].insts[row.index].pc;
    fs::write(dir.join("ordinary.edges"), "").unwrap();
    fs::write(
        dir.join("private.edges"),
        format!("ibex-edge {:016x} {caller} {pc} 59990 10 0\n", graph.digest),
    )
    .unwrap();
    let mode = "check-private";
    let reference = compile(&dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(c.contains(&format!("ibex_aot_private_{child}_{caller}_{pc}")));
    for op in [
        "ibex_rt_instanceof_fast",
        "ibex_try_in_obj_str_fast",
        "ibex_try_private_brand_get",
    ] {
        assert!(c.contains(&format!("{op}(vm,c,v")), "{op}");
    }
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert_eq!(log.matches("out absent 7").count(), 3, "{log}");
        assert!(
            log.contains("caught brand\n-1\ntype\ncaught 42\n-1"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#173 — a cached setter owns one fuel charge.
// Failed probes owe the original assignment, including both operands.
#[test]
#[ignore = "links a diagnostic runtime and compares every grant"]
fn guarded_setter() {
    let dir = workspace("setter");
    fs::write(
        dir.join("main.mjs"),
        r#"
class Box {
    constructor(){this.bits=2}
    set flag(value){
        if(value) this.bits=this.bits|1
        else this.bits=this.bits&-2
    }
}
function update(x,value){
    try {x.flag=value;return x.bits}
    catch(e){console.log("caught",e);return -1}
}
let x=new Box
for(let i=0;i<4;i++)console.log(update(x,true),update(x,false))
let desc=Object.getOwnPropertyDescriptor(Box.prototype,"flag")
let y={bits:4}
Object.defineProperty(y,"flag",desc)
console.log("own",update(y,true),update(y,false),update(y,true))
Object.defineProperty(x,"bits",{get(){console.log("trap");throw 18}})
console.log("inner",update(x,false))
Object.defineProperty(Box.prototype,"flag",{set(v){console.log("new",v);throw 25}})
console.log("outer",update(x,true))
console.log("data",update({flag:0,bits:9},1))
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
    let body = graph
        .bodies
        .iter()
        .find(|b| view.string_to_rust(b.meta.name_str).as_deref() == Some("update"))
        .unwrap();
    let (pc, ic) = body
        .insts
        .iter()
        .find_map(|i| match i.op {
            ibex_aot::analyze::DecodedOp::PutById { ic, .. } => Some((i.pc, ic)),
            _ => None,
        })
        .unwrap();
    let caller = body.fn_id;
    fs::write(dir.join("predicted.pgo"),format!("# hash={:016x}\nfn {caller}\nic {caller} {ic} 8\nvalues {caller} {pc} 524320 0 60000\n",graph.digest)).unwrap();
    fs::write(dir.join("ordinary.edges"), "").unwrap();
    fs::write(
        dir.join("private.edges"),
        format!("ibex-edge {:016x} {caller} {pc} 59990 10 0\n", graph.digest),
    )
    .unwrap();
    let mode = "check-private";
    let base = compile(&dir, "empty");
    assert_eq!(base["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(code.contains("ib4_setter(vm,cage,"));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert_eq!(log.matches("3 2").count(), 4, "{log}");
        assert!(
            log.contains(
                "own 5 4 5\ntrap\ncaught 18\ninner -1\nnew true\ncaught 25\nouter -1\ndata 9"
            ),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}
