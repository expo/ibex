//! @ref LLP 0037.000.000#4 — abort an incomplete iteration and
//! reproduce the exact committed prefix at each individual grant.
use super::*;
use std::fmt::Write;

fn profile(dir: &Path, only: Option<&str>) {
    assert!(
        Command::new(dir.join("ibex3c"))
            .current_dir(dir)
            .args(["main.mjs", "-o", "guest.ibc"])
            .status()
            .unwrap()
            .success()
    );
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let mut rows = format!("# hash={:016x}\n", graph.digest);
    for f in &graph.bodies {
        let id = f.fn_id;
        writeln!(rows, "fn {id}").unwrap();
        let caller = view.string_to_rust(f.meta.name_str).unwrap_or_default();
        if only.is_some_and(|name| caller != name) {
            continue;
        }
        for (which, edge) in graph.functions[id as usize].calls.iter().enumerate() {
            let name = match (caller.as_str(), which, edge.site.lookup) {
                ("label", 0, _) => "measure".into(),
                ("label", 1, _) => "reserve".into(),
                ("label", 2, _) => "header".into(),
                ("label", 3, _) => "choose".into(),
                ("header", 0, _) => "byte".into(),
                ("choose", 1, _) => "copy".into(),
                (_, _, Some((key, _))) => view.string_to_rust(key.into()).unwrap(),
                _ => continue,
            };
            let Some(target) = graph
                .bodies
                .iter()
                .find(|b| view.string_to_rust(b.meta.name_str).as_ref() == Some(&name))
            else {
                continue;
            };
            let i = &f.insts[edge.index];
            writeln!(
                rows,
                "call {id} {} {} 60000",
                i.pc + i.len - 1,
                target.fn_id
            )
            .unwrap();
        }
    }
    fs::write(dir.join("predicted.pgo"), rows).unwrap();
}

// @ref LLP 0037.000#244 — compile without a call file first. Require
// an actual cursor commit in each variant before comparing all budgets.
fn compare_writers(dir: &Path, check: impl Fn(&str)) {
    let expected = compile(dir, "empty");
    let modes = ["check-static-cursor", "check-cursor"];
    for mode in modes {
        if mode == "check-cursor" {
            profile(dir, None);
        } else {
            assert!(!dir.join("predicted.pgo").exists());
        }
        assert_eq!(expected["ibcSha256"], compile(dir, mode)["ibcSha256"]);
        check_entry(dir, mode);
    }
    compare_budgets(dir, &modes, check);
}

#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn staged_writes() {
    let dir = workspace("staged-writes");
    fs::write(
        dir.join("main.mjs"),
        r#"
class Recorder {
    constructor() {
        this.p=0
        this.d=new DataView(new ArrayBuffer(40),2,32)
    }
    reserve(n) {
        const end=this.p+n
        if (this.d.byteLength<end) this.fail(end)
    }
    fail(n) { throw n }
    small(x) { this.reserve(1); this.d.setUint8(this.p,x); this.p++ }
    wide(x) { this.reserve(2); this.d.setInt16(this.p,x); this.p+=2 }
    real(x) { this.reserve(8); this.d.setFloat64(this.p,x); this.p+=8 }
    each(x) {
        this.small(67)
        if (Number.isSafeInteger(x)) this.wide(x)
        else this.real(x)
    }
    batch(rows) { for (const row of rows) this.each(row) }
}
let r=new Recorder()
r.batch([1,-7,2,3,4.25,5,6])
console.log("bytes",r.p,r.d.getInt16(4),r.d.getUint8(12),r.d.getFloat64(13),r.d.getInt16(25))
r.p=0
let rows=[9,10,11]
Object.defineProperty(rows,1,{get(){console.log("read",r.p);return -30}})
r.batch(rows)
console.log("values",r.p,r.d.getInt16(4))
r.p=26
try {r.batch([7,8,9])} catch(e){console.log("end",e,r.p,r.d.getInt16(30))}
r.p=28
try {r.batch([12,13])} catch(e){console.log("partial",e,r.p,r.d.getUint8(31))}
r.p=0
const save=DataView.prototype.setInt16
DataView.prototype.setInt16=function(i,x) { console.log("replaced",i,x); throw 15 }
try {r.batch([92])} catch(e){console.log("caught",e,r.p)}
DataView.prototype.setInt16=save
Object.defineProperty(r,"wide",{get(){console.log("method",r.p); throw 16}})
try {r.batch([9])} catch(e){console.log("caught",e,r.p)}
"#,
    )
    .unwrap();
    compare_writers(&dir, |s| {
        assert!(
            s.contains("bytes 27 -7 67 4.25 6\nread 3\nvalues 9 -30"),
            "{s}"
        );
        assert!(s.contains("end 33 32 8\npartial 34 32 67"), "{s}");
        assert!(
            s.contains("replaced 1 92\ncaught 15 1\nmethod 2\ncaught 16 2"),
            "{s}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "links a text writer with changing captures and compares every budget"]
fn staged_text() {
    let dir = workspace("staged-text");
    fs::write(
        dir.join("main.mjs"),
        r#"
function make(threshold,other){
    function measure(s) {
        const n=s.length
        let size=0,i=0
        while (i<n) {
            let k=s.charCodeAt(i++)
            if ((k & 0xffffff80) === 0) {size++;continue}
            else size+=2
        }
        return size
    }
    function copy(s,out,start) {
        const n=s.length
        let at=start,i=0
        while (i<n) {
            let k=s.charCodeAt(i++)
            if ((k & 0xffffff80) === 0) {out[at++]=k;continue}
            else {out[at++]=233;out[at++]=k}
        }
    }
    function choose(s,out,start) {
        if(s.length>threshold) other(s,out,start)
        else copy(s,out,start)
    }
    class Line {
        constructor(){
            this.i=0
            this.dst=new Uint8Array(36)
            this.dv=new DataView(this.dst.buffer)
        }
        reserve(n){const end=this.i+n;if(this.dv.byteLength<end)this.fail(end)}
        fail(n){throw n}
        byte(b){this.reserve(1);this.dv.setUint8(this.i,b);this.i++}
        header(n){if(n<9)this.byte(92+n);else this.fail(n)}
        label(s){
            const n=measure(s)
            this.reserve(3+n)
            this.header(n)
            choose(s,this.dst,this.i)
            this.i+=n
        }
        labels(items){for(const item of items)this.label(item)}
    }
    return new Line()
}
function slow(s,out,start){out[start]=11}
let a=make(5,slow),b=make(1,slow)
a.labels(["ab","cd","ab","cd","xy","uv","WX"])
b.labels(["cd","a","b","ø","x"])
console.log("first",a.i,a.dst[0],a.dst[19],a.dst[20])
console.log("other",b.i,b.dst[1],b.dst[4],b.dst[8],b.dst[9])
a.i=29
try{a.labels(["x","y","z"])}catch(e){console.log("short",e,a.i,a.dst[32])}
a.i=0
let saved=String.prototype.charCodeAt
String.prototype.charCodeAt=function(i){console.log("char",i);return 81}
a.labels(["w"])
String.prototype.charCodeAt=saved
console.log("letter",a.i,a.dst[1])
"#,
    )
    .unwrap();
    compare_writers(&dir, |s| {
        assert!(
            s.contains("first 21 94 87 88\nother 12 11 97 233 248"),
            "{s}"
        );
        assert!(
            s.contains("short 37 33 121\nchar 0\nchar 0\nletter 2 81"),
            "{s}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000.000#4 — an untaken method never fills its cache.
// Recover at the actual call after the earlier write, including faults.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn conditional_method() {
    let dir = workspace("conditional-method");
    fs::write(
        dir.join("main.mjs"),
        r#"
function touch(i){ this.count+=1; return i+1 }
function cold(i){ return i*31 }
function walk(n,trigger){
    let sum=0
    for(let i=0;i<n;i++){
        sum+=this.touch(i)
        if(i===trigger) sum+=this.cold(i)
    }
    return sum
}
const x={touch,cold,walk,count:0}
console.log("first",x.walk(4,-1),x.walk(5,-1),x.count)
// Keep the replacement outside the static set of closure origins.
// The loop must check the previously predicted target when first used.
x.cold=[function(i){ console.log("other",i,this.count); return 7 }].pop()
console.log("mid",x.walk(4,2),x.count)
Object.defineProperty(x,"cold",{get(){console.log("getter",this.count);throw "halt"}})
try{x.walk(4,1)}catch(e){console.log(e,x.count)}
"#,
    )
    .unwrap();
    // Leave the outer calls unsampled. The two loop sites should
    // look hot relative to the number of entries into walk.
    let control = compile(&dir, "empty");
    let modes = ["check-static-demand", "check-index", "check-demand"];
    for mode in modes {
        if mode == "check-index" {
            profile(&dir, Some("walk"));
        }
        assert_eq!(compile(&dir, mode)["ibcSha256"], control["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert_eq!(c.matches("ib4_bind_method(vm,layout,").count(), 2);
        assert_eq!(
            c.matches("if(!targets[").count(),
            if mode == "check-index" { 2 } else { 0 }
        );
    }
    check_entry(&dir, "check-static-demand");
    check_entry(&dir, "check-demand");
    compare_budgets(&dir, &modes, |log| {
        assert_eq!(
            log.trim(),
            "first 10 15 9\nother 2 12\nmid 17 13\ngetter 15\nhalt 15"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

// @ref LLP 0037.000#259 — a mandatory call through a handler cannot
// complete in the native-only arm. Preserve a path around a cold call.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn predicted_backedge() {
    for conditional in [false, true] {
        let dir = workspace(if conditional {
            "conditional-edge"
        } else {
            "mandatory-edge"
        });
        let source = r#"
function touch(i){this.count+=1; return i+1}
function visit(i){try{if(i===2) throw "halt"; return i}finally{this.seen+=1}}
function walk(n,at){
   let total=0
   for(let i=0;i<n;i++){
      GUARD this.visit(i)
      total+=this.touch(i)
   }
   return total
}
const x={visit,touch,walk,count:0,seen:0}
console.log(x.walk(2,-1),x.count,x.seen)
try{x.walk(4,2)}catch(e){console.log(e,x.count,x.seen)}
x.visit=[i=>i].pop()
console.log(x.walk(3,2),x.count,x.seen)
"#
        .replace("GUARD", if conditional { "if(i===at)" } else { "" });
        fs::write(dir.join("main.mjs"), source).unwrap();
        let control = compile(&dir, "empty");
        profile(&dir, Some("walk"));
        let modes = ["check-index", "check-demand"];
        for mode in modes {
            assert_eq!(compile(&dir, mode)["ibcSha256"], control["ibcSha256"]);
            let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
            assert_eq!(
                c.contains("ibex_aot_loop_path_"),
                conditional || mode == "check-index",
                "conditional={conditional}, {mode}"
            );
        }
        compare_budgets(&dir, &modes, |log| {
            assert_eq!(
                log.trim(),
                if conditional {
                    "3 2 0\nhalt 4 1\n6 7 1"
                } else {
                    "3 2 2\nhalt 4 5\n6 7 5"
                }
            );
        });
        fs::remove_dir_all(dir).unwrap();
    }
}

// @ref LLP 0037.000#263 — only the second site ever executes the
// original target. A successful checked entry needs its live cache.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn shared_method_sites() {
    let dir = workspace("shared-method-sites");
    fs::write(
        dir.join("main.mjs"),
        r#"
function touch(i){ this.count+=1; return i+1 }
function walk(n,trigger){
    let sum=0
    for(let i=0;i<n;i++){
        if(i===trigger) sum+=this.touch(i)
        sum+=this.touch(i)
    }
    return sum
}
const x={touch,walk,count:0}
console.log("first",x.walk(4,-1),x.walk(5,-1),x.count)
x.touch=[function(i){ this.count+=2; return 7 }].pop()
console.log("other",x.walk(2,1),x.count)
Object.defineProperty(x,"touch",{get(){console.log("getter",this.count);throw "halt"}})
try{x.walk(2,0)}catch(e){console.log(e,x.count)}
"#,
    )
    .unwrap();
    let control = compile(&dir, "empty");
    let mode = "check-static-sites";
    assert_eq!(compile(&dir, mode)["ibcSha256"], control["ibcSha256"]);
    let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert_eq!(c.matches("ib4_bind_method(vm,layout,").count(), 2);
    assert!(c.contains("if (!targets[0].closure) ib4_bind_method("));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert_eq!(
            log.trim(),
            "first 10 15 9\nother 21 15\ngetter 15\nhalt 15"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}
