//! @ref LLP 0037.000.000#3 — reuse the bytecode proof on the C11 path.
//! The original VM helpers own the result and the fuel delta.
use super::*;

fn link_and_compare(dir: &Path, mode: &str, source: &str, check: impl Fn(&str)) {
    fs::write(dir.join("main.mjs"), source).unwrap();
    let reference = compile(dir, "empty");
    assert_eq!(reference["ibcSha256"], compile(dir, mode)["ibcSha256"]);
    if mode == "check-shared" {
        let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert!(code.contains("switch (done-linked_ops)"));
        assert!(code.contains("#define IBEX_BAND_COLUMNS ib4_columns"));
        assert!(code.contains("#define IBEX_INLINE_ITER_NEXT 1"));
    }
    if mode == "scan" {
        let code = fs::read_to_string(dir.join("scan.c")).unwrap();
        assert_eq!(code.matches("ib4_span(vm,").count(), 1);
        assert_eq!(code.matches("if (_n) {").count(), 1);
        assert_eq!(
            code.matches("if (_span&IB4_TEXT_STOP) goto text_stop_")
                .count(),
            1
        );
    }
    if matches!(mode, "steps" | "check-steps") {
        let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert_eq!(code.matches("Ib4MapKey key").count(), 1);
        assert_eq!(code.matches("TRY(ib4_map_read(vm,c,").count(), 2);
        assert!(code.contains("#define IB4_KEY_AUDIT 1"));
        assert!(code.contains("+OFF_COLL_PROTO)==vm->map_proto);"));
    }
    check_entry(dir, mode);
    compare_budgets(dir, &[mode], check);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn linked_prefix() {
    let walk = include_str!("../../../ibex-vm/src/modules_rt/edit_rows/prefix/walk.js")
        .split_once("const root")
        .unwrap()
        .0;
    let source = format!(
        r#"{walk}
const a=new Map(),b=new Map(),z=new Map()
a.set("ac",z)
a.set("be",b)
b.set("st",z)
console.log(walk("best","",a)===z,walk("best","",a)===z,walk("best","",a)===z)
console.log("short",walk("bes","",a))
const get=b.get
b.get=function(k){{console.log("method",k);return get.call(this,k)}}
console.log("changed",walk("best","",a)===z)
"#
    );
    link_and_compare(&workspace("linked-prefix"), "shared", &source, |log| {
        assert!(
            log.contains("true true true\nshort null\nmethod st\nchanged true"),
            "{log}"
        )
    });
}

#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn linked_scan() {
    let scan = include_str!("../../../ibex-vm/src/modules_rt/edit_rows/band/scan.js")
        .split_once("const seen")
        .unwrap()
        .0;
    let source = format!(
        r#"{scan}
let seen=[]
const a=new Uint8Array(16)
for(let i=0;i<4;i++) a[i]=a[4*i]=i
let keys=new Map()
keys.set("x",1);keys.set("a",2);keys.set("ab",3)
function visit(k,i){{seen.push(k+i)}}
scan("abc",a,0,keys.keys(),1,4,"",visit)
scan("abc",a,0,keys.keys(),1,4,"",visit)
keys.set({{length:1,get 0(){{console.log("getter");throw 42}}}},1)
try{{scan("abc",a,0,keys.keys(),1,4,"",visit)}}catch(e){{console.log("error",e)}}
console.log(seen.join(","),a.join(","))
let full=new Uint8Array(8)
full.fill(255)
let z=new Map()
z.set("z",1)
function mark(k,row){{console.log("accepted",k,row)}}
scan("abc",full,3,z.keys(),1,4,"",mark)
console.log("wrap",full.join(","))
full.fill(255)
scan("a",full,1,z.keys(),1,2,"",mark)
let min=Math.min
Math.min=function(){{throw 23}}
try{{scan("abc",full,3,z.keys(),1,4,"",mark)}}catch(e){{console.log("replaced",e)}}
Math.min=min
"#
    );
    link_and_compare(&workspace("linked-scan"), "check-shared", &source, |log| {
        assert!(
            log.contains("getter\nerror 42\na2,ab3,a2,ab3,a2,ab3"),
            "{log}"
        );
        assert!(
            log.contains("accepted z 2\nwrap 255,255,255,255,255,0,1,2\nreplaced 23"),
            "{log}"
        )
    });
}

#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn iterator_prefix() {
    let dir = workspace("linked-step");
    let mut source = include_str!("next.js").replace("i<80", "i<8");
    source.push_str(
        r#"
let f=new Map(), g=new Map()
f.set(88,1); f.set(0.5,2); g.set(0.5,[5]); g.set(88,[3])
console.log("sparse",visit(f,g,{d:2},score,0)[1])
let get=Map.prototype.get, reads=0
Map.prototype.get=function(k) {
  ++reads
  if (this===g && k===0.5) throw "replaced"
  return get.call(this,k)
}
try { visit(f,g,{d:2},score,0) } catch(e) { console.log(e,reads) }
Map.prototype.get=get
// Match reverse insertion order, collisions and a deleted entry. Force
// non-integer keys and out-of-range integers through SameValueZero.
const keys=[3,17,91,5,15,9,6,10,100,268435455,268435456,-2,NaN,-0]
f=new Map();g=new Map()
for(let i=0;i<keys.length;i++){
  f.set(keys[i],i+1)
  g.set(keys[keys.length-i-1],[i+2])
}
g.delete(17);g.set(17,[80])
console.log("reordered",visit(f,g,{d:2},score,0)[1])
g.delete(91)
try { visit(f,g,{d:2},score,0) } catch(e) { console.log("missing",e.name) }
"#,
    );
    fs::write(dir.join("main.mjs"), &source).unwrap();
    predict_call(&dir, "visit", "score", 80, |call| call.args.len() == 5);
    let verify = |log: &str| {
        assert!(log.contains("\"closed\",17]"), "{log}");
        assert!(log.contains("sparse 2\nreplaced 4"), "{log}");
        assert!(log.contains("reordered 14\nmissing TypeError"), "{log}");
    };
    link_and_compare(&dir, "check-steps", &source, verify);
    // The same guest with no observed calls, including the other callback.
    let dir = workspace("static-step");
    assert!(!dir.join("predicted.pgo").exists());
    link_and_compare(&dir, "steps", &source, verify);
}

// @ref LLP 0037.000#243 — stop at every delimiter, including
// adjacent ones. Coercion and indexed traps retain their original count.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn text_spans() {
    let dir = workspace("text-spans");
    link_and_compare(
        &dir,
        "scan",
        r#"
function split(text,start,end,init,raw) {
    let result=init, sep=0
    for(let i=start;i<end;i++) {
        if(text[i]===":") { sep++;result+="|" }
        else result+=text[i]
    }
    if(raw)return result
    return result+" "+sep
}
function exercise(text,i,n,prefix) {
    try { console.log(split(text,i,n,prefix)) }
    catch(e) { console.log("caught",String(e)) }
}
let input="alpha:bêta::01234567891:z";
exercise(input,0,input.length,"")
exercise(input,2,input.length-2,"xyz")
exercise(input,8,8,"p")
exercise(input,0,input.length+1,"q")
exercise(input,-1,17,"")
exercise(input,0,5.5,"p")
exercise(input,0.5,3,"")
exercise("🐏🦊:東京é",0,8,"wx")
exercise("ab:cdef:ghi",0,11,{valueOf(){ console.log("value");return 7 }})
exercise("abcd",0,4,30)
exercise("abcd",0,4,{valueOf(){throw 37}})
let count=0
let object=new Proxy({0:"a",1:"b",2:":",3:"c",4:"d"},{get(t,k){count++;return t[k]}})
exercise(object,0,5,"")
Object.defineProperty(object,3,{get(){throw 41}})
exercise(object,0,5,"")
console.log("calls",count)

exercise("éß|漢字:🐏é::Y",0,12,"")
exercise("éàbc:çde:xyz",1,12,"東京")
exercise("漢字Ééü:xx:𝄞",2,8,"")
let src="aa:"+String.fromCharCode(0xd803)+":bbb"+String.fromCharCode(0xdf02)+":c"
let z=split(src,0,src.length,"",true)
console.log(z.length,z.charCodeAt(3),z.charCodeAt(8))

let mid="start"+String.fromCharCode(0xd803)+"middle"+String.fromCharCode(0xdf02)+"end"
let p=split(mid,0,mid.length,"",true)
console.log("mid",p.length,p.charCodeAt(5),p.charCodeAt(12))
"#,
        |log| {
            assert!(log.contains("mid 16 55299 57090"), "{log}");
            assert!(log.contains("11 55299 57090"), "{log}");
            assert!(
                log.contains("alpha|bêta||01234567891|z 4\nxyzpha|bêta||01234567891 3\np 0"),
                "{log}"
            );
            assert!(
                log.contains("palpha| 1\nundefinedundefinedundefined 0\nwx🐏🦊|東京é 1"),
                "{log}"
            );
            assert!(
                log.contains(
                    "value\n7ab|cdef|ghi 2\n30abcd 0\ncaught 37\nab|cd 1\ncaught 41\ncalls 15"
                ),
                "{log}"
            );
        },
    );
}

/// @ref LLP 0037.000#3 — follow two allocations of the same closure.
/// Both captures must stay live. Replacing an entry with a previously
/// unseen closure, accessor or proxy must execute its effects once.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn closure_origins() {
    let dir = workspace("origins");
    fs::write(
        dir.join("main.mjs"),
        r#"
function make(scale){
  return function step(i){return i*scale+1}
}
const after={n:0}
function apply(fn, count) {
  let sum=0
  let i=0
  while(i<count){sum+=fn(i++)}
  return sum+after.n
}
function invoke(o,x){return o.run(x)}
function loop(o,n){
  let total=0
  for(let j=0;j<n;++j)total+=invoke(o,j)
  return total
}
let hits=0
const box={base:3,run(x){hits++;return this.base+x}}
const a=make(2),b=make(7)
const items=[a,b]
for(let i=0;i<4;i++)console.log("ok",i,apply(items[i%2],4),loop(box,5),hits)
const alt=function(i){if(i===3)throw 103;hits++;return i+100}
Object.defineProperty(items,"0",{value:alt})
try {apply(items[0],6)} catch(e){console.log("thrown",e,hits)}
let reads=0
Object.defineProperty(box,"run",{get(){reads++;return reads<4?b:alt},configurable:true})
try{loop(box,6)}catch(e){console.log("changed",e,reads,hits)}
const proxy=new Proxy(box,{get(o,k){reads++;if(reads>9)throw 52;return o[k]}})
try{loop(proxy,10)}catch(e){console.log("proxy",e,reads,hits)}
Object.defineProperty(box,"run",{get(){throw 71}})
try{loop(box,6)}catch(e){console.log("getter",e,reads,hits)}
console.log("last",apply(a,5),apply(b,6),hits,reads)
"#,
    )
    .unwrap();
    let reference = compile(&dir, "empty");
    let control = compile(&dir, "ordinary");
    let linked = compile(&dir, "origins");
    assert_eq!(reference["ibcSha256"], linked["ibcSha256"]);
    assert_eq!(control["ibcSha256"], linked["ibcSha256"]);
    let target = linked["functions"]
        .as_array()
        .unwrap()
        .iter()
        .position(|f| f["name"] == "step")
        .unwrap();
    let direct = format!("_cfid == {target}u && _cfm->aot_fn == ibex_aot_fn_{target},");
    let before = fs::read_to_string(dir.join("ordinary.c")).unwrap();
    let after = fs::read_to_string(dir.join("origins.c")).unwrap();
    assert!(after.matches(&direct).count() > before.matches(&direct).count());
    assert!(after.contains("else if (__builtin_expect(_cfm->aot_fn != NULL"));
    let loops = compile(&dir, "check-static");
    assert_eq!(reference["ibcSha256"], loops["ibcSha256"]);
    let apply = loops["functions"]
        .as_array()
        .unwrap()
        .iter()
        .position(|f| f["name"] == "apply")
        .unwrap();
    let code = fs::read_to_string(dir.join("check-static.c")).unwrap();
    assert!(
        code.contains(&format!("ibex_aot_loop_path_{apply}(")),
        "missing loop with a captured continuation"
    );
    compare_budgets(&dir, &["ordinary", "origins", "check-static"], |log| {
        assert_eq!(
            log.trim(),
            "ok 0 16 25 5\nok 1 46 25 10\nok 2 16 25 15\nok 3 46 25 20\n\
             thrown 103 23\nchanged 103 4 23\nproxy 52 11 26\ngetter 71 11 26\nlast 25 111 26 11"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#137 — validate the location and writability
// independently. A late miss must preserve the completed increment.
#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn static_cursor() {
    let dir = workspace("static-cursor");
    let source = r#"
class Reader {
  constructor(v) {
    this.view=v
    this.stats={n:0}
    this.other={n:7}
    this.pos=0
  }
  byte() {
    const x=this.view.getUint8(this.pos)
    this.pos++
    return x
  }
  take() {
    const r=this.byte()
    this.stats.n++
    return r+this.other.n
  }
  scan(n) {
    let v=0, i=0
    while(i++<n) v+=this.take()
    return v
  }
}
const a=new Uint8Array([0,1,255,3,4,5,6,7,8,9,10,11,12,13,14,15])
const r=new Reader(new DataView(a.buffer))
for(let j=0;j<3;j++)console.log("ok",r.scan(2),r.pos,r.stats.n)
r.other=r.stats
console.log("alias",r.scan(2),r.pos,r.stats.n)
r.other={get n(){console.log("read",r.pos);if(r.pos===10)throw 51;return 2}}
try{r.scan(3)}catch(e){console.log("caught",e,r.pos,r.stats.n)}
r.other={n:7}
const saved=r.view
r.view={getUint8(i){console.log("changed",i);return 19}}
console.log("new",r.scan(1),r.pos)
r.view=saved
Object.defineProperty(r.stats,"n",{get(){return 17},set(x){throw x}})
try {r.scan(2)}catch(e){console.log("set",e,r.pos)}
r.stats={n:0}
r.view={get getUint8(){throw 77}}
try {r.scan(1)}catch(e){console.log("method",e,r.pos)}
r.view=new DataView(a.buffer)
Object.freeze(r)
try {r.scan(1)}catch(e){console.log("frozen",e.name,r.pos)}
"#;
    link_and_compare(&dir, "check-static", source, |log| {
        assert_eq!(
            log.trim(),
            "ok 15 2 2\nok 272 4 4\nok 23 6 6\nalias 28 8 8\nread 9\nread 10\n\
            caught 51 10 10\nchanged 10\nnew 26 11\nset 18 12\nmethod 77 12\nfrozen TypeError 12"
        );
    });
}

// @ref LLP 0037.000#135 — check a short grant before, during and
// after both the comparison and the fallback string collector.
#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn static_leaves() {
    let dir = workspace("static-leaves");
    link_and_compare(&dir, "check-leaves", include_str!("leaves.js"), |log| {
        assert_eq!(
            log.trim(),
            "yes 2\nAC 4\nyes 6\nwatch 7\nwatch 8\ncaught 40 8\nread 97 1 9\nchanged 10"
        );
    });
}

// @ref LLP 0037.000#134 — isolate the feedback source for a derived receiver.
// Both tests use the same call, caches and numeric field predictions.
pub(super) fn predict_length(dir: &Path, caller_name: &str, method: &str, producer: bool) {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let (caller, child) = predict(dir, caller_name, method, 20_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    for id in [caller, child] {
        for i in 0..view.function_meta(id).unwrap().num_ics {
            data.push_str(&format!("ic {id} {i} 1\n"));
        }
        for inst in analyze_function(&view, id).unwrap().insts {
            let mask = match inst.op {
                DecodedOp::GetLength { .. } if !producer => 32u64 | (1u64 << 32),
                DecodedOp::GetById { .. } if id == child => 32u64 | (1u64 << 32),
                DecodedOp::GetById { .. } if producer => 32u64 | (16u64 << 32),
                DecodedOp::PutById { .. } if id == child => 32u64 | (1u64 << 16),
                _ => continue,
            };
            data.push_str(&format!("values {id} {} {mask} 0 10000\n", inst.pc));
        }
    }
    fs::write(path, data).unwrap();
}

// @ref LLP 0037.000#134 — the field has samples, the length read does not.
// A changed receiver or getter must still take the ordinary path.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn length_from_producer() {
    let dir = workspace("producer-length");
    fs::write(
        dir.join("main.mjs"),
        r#"
class Stack {
  constructor(x) { this.pos=x }
  get length() { return this.pos+1 }
  step() { this.pos+=1; return this.pos }
}
function walk(n,other) {
  let total=0
  for(let i=0;i<n;i++) {
    const s=this.stack
    total+=s.step()
    total+=s.length
    if (i===1) this.stack=other
  }
  return total
}
const one=new Stack(0), box={stack:one,walk}, two=new Stack(7)
console.log("warm",box.walk(3,one),box.walk(4,one))
console.log("switch",box.walk(5,two),one.pos,two.pos)
two.pos=268435454
console.log("wide",box.walk(2,two))
two.pos=1.25
console.log("fraction",box.walk(2,two))
two.pos=-1
Object.defineProperty(two,"length",{configurable:true,get(){console.log("trap",this.pos);throw "E"}})
try{box.walk(2,two)}catch(e){console.log(e,two.pos)}
delete two.length
Object.defineProperty(Stack.prototype,"length",{get(){return 10}})
console.log("changed",box.walk(3,two))
"#,
    )
    .unwrap();
    let expected = compile(&dir, "empty");
    let modes = ["check-static-length", "check-index", "check-producer"];
    for mode in modes {
        if mode == "check-index" {
            predict_length(&dir, "walk", "step", true);
        }
        assert_eq!(expected["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert_eq!(
            c.contains("ib4_same(data[1].index, offsets["),
            mode == "check-producer"
        );
    }
    check_entry(&dir, "check-static-length");
    check_entry(&dir, "check-producer");
    compare_budgets(&dir, &modes, |log| {
        assert_eq!(
            log.trim(),
            "warm 15 48\nswitch 93 9 10\nwide 1073741824\nfraction 13\ntrap 0\nE 0\nchanged 36"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#96 — check that the cursor advances only over runs
// whose last row overwrites the preceding writes. Keep the real iterator.
#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn linked_rejections() {
    let scan = include_str!("../../../ibex-vm/src/modules_rt/edit_rows/band/scan.js")
        .split_once("const seen")
        .unwrap()
        .0;
    let source = [
        scan,
        r#"
const keys = new Map(), rows = new Uint8Array(16), log = []
for (const key of ['x','y','z','gone','q','r','s','a','ab','']) keys.set(key,1)
keys.delete('gone')
for (let i=0; i<4; ++i) rows[i]=rows[i*4]=i
let mutate=false
function visit(key, row) {
    log.push(key+row)
    if (mutate && key==='a') { keys.delete('ab'); keys.set('t',1) }
}
for (let pass=0; pass<3; ++pass) {
    mutate=pass===2
    const it=keys.keys()
    scan('abc',rows,0,it,1,4,'',visit)
    console.log(rows.join(''),it.next().done)
}
keys.set({length:1, get 0(){throw 57}},1)
try { scan('abc',rows,0,keys.keys(),1,4,'',visit) }
catch(e) { console.log(e,log.join(','),rows.join('')) }
const wrap = new Uint8Array(8)
wrap.fill(255)
const other = new Map()
other.set('x',1); other.set('y',1)
scan('abc',wrap,3,other.keys(),1,4,'',function(k){console.log(k,wrap.join(','))})
"#,
    ]
    .concat();
    link_and_compare(
        &workspace("linked-rejections"),
        "check-rejections",
        &source,
        |log| {
            assert_eq!(
                log.trim(),
                "0123100020003000 true\n\
                 0123100020003000 true\n\
                 0123110020003000 true\n\
                 57 a2,ab3,empty1,a2,ab3,empty1,a2,empty1,a2,empty1 0123110020003000\n\
                 x 255,255,255,255,255,0,1,2\n\
                 y 255,255,255,255,255,0,1,2"
            );
        },
    );
}
