//! @ref LLP 0037.000.000#4 — exercise both sides of the first
//! committed write. A replay doubles the counter in the backing buffer.
use super::*;

#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn alias_after_write() {
    let dir = workspace("restart");
    fs::write(
        dir.join("main.mjs"),
        r#"
function store(v,n,stop,cb){
    if (n<0) return cb(-1)
    const x=v.getUint8(n)
    v.setUint8(n,x+1)
    if (stop) return cb(x)
    return x
}
let target=store
function invoke(v,n,stop,cb){return target(v,n,stop,cb)}
target=store
const buf=new ArrayBuffer(4)
const v=new DataView(buf), alias=new Uint8Array(buf)
function observe(x) {
    console.log("observe",x,alias[0])
    if(x>=0) throw x
    return 99
}
for(let i=0;i<4;i++) console.log("value",invoke(v,0,false,observe))
console.log("before",invoke(v,-1,true,observe))
try {invoke(v,0,true,observe)} catch(e) {console.log("after",e,alias[0])}
try {invoke(v,4,true,observe)} catch(e) {console.log("bounds",alias[0])}
v.setUint8=function(n,val){console.log("other",n,val);alias[0]=22}
console.log("replaced",invoke(v,0,false,observe),alias[0])
"#,
    )
    .unwrap();
    let (_, id) = predict(&dir, "invoke", "store", 60_000);
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = ibex_aot::program::Program::analyze(&view, None).unwrap();
    let path = dir.join("predicted.pgo");
    let mut profile = fs::read_to_string(&path).unwrap();
    let f = &graph.bodies[id as usize];
    let sites = &graph.functions[id as usize].calls;
    assert_eq!(sites.len(), 4);
    for (site, bid) in [(1, 425), (2, 435)] {
        let op = &f.insts[sites[site].index];
        profile.push_str(&format!(
            "values {id} {} 0 {bid} 60000\n",
            op.pc + op.len - 1
        ));
    }
    fs::write(path, profile).unwrap();
    let expected = compile(&dir, "empty");
    let mode = "check-restart";
    assert_eq!(expected["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let code = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
    assert!(
        code.contains("ib4_native_id(c,cv,435u)") && code.contains("if (!*committed) return 0;")
    );
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains("value 0\nvalue 1\nvalue 2\nvalue 3\nobserve -1 4\nbefore 99"),
            "{log}"
        );
        assert!(
            log.contains("observe 4 5\nafter 4 5\nbounds 5\nother 0 6\nreplaced 5 22"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}

/// @ref LLP 0037.000.000#3 — the child consumes the same shared fuel
/// before and after committing an observable write.
#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn interval() {
    let dir = workspace("interval");
    fs::write(
        dir.join("main.mjs"),
        r#"
function search(points, value, mark) {
    if (mark) mark.count++
    let low = 0
    let high = points.length - 2
    while (low < high) {
        const mid = low + ((high - low) >> 1)
        if (value < points[mid]) high = mid - 1
        else if (value >= points[mid + 1]) low = mid + 1
        else { low = mid; break }
    }
    return low
}
let fn = search
function locate(points, value, mark) { return fn(points, value, mark) }
fn = search
const a = [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20]
const m = {count:0}
for (let i=0; i<4; i++) console.log("result", locate(a, i*5, i<2 ? null : m))
console.log("marks", m.count)
Object.defineProperty(a,"4",{get(){console.log("get");throw "stop"}})
try {locate(a,8,m)} catch(e) {console.log("caught",e,m.count)}
"#,
    )
    .unwrap();
    predict(&dir, "locate", "search", 60_000);
    let reference = compile(&dir, "empty");
    let mode = "check-search";
    assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
    let code = fs::read_to_string(dir.join("check-search.c")).unwrap();
    assert!(code.contains("while (lo < hi && (*left) > 1u)"));
    check_entry(&dir, mode);
    compare_budgets(&dir, &[mode], |log| {
        assert!(
            log.contains("result 0\nresult 2\nresult 5\nresult 7\nmarks 2\nget\ncaught stop 3"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}
