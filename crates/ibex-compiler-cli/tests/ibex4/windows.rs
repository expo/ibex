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
    if mode == "check-steps" {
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
    link_and_compare(&dir, "check-steps", &source, |log| {
        assert!(log.contains("\"closed\",17]"), "{log}");
        assert!(log.contains("sparse 2\nreplaced 4"), "{log}");
        assert!(log.contains("reordered 14\nmissing TypeError"), "{log}");
    });
}
