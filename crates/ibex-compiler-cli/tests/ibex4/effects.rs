//! @ref LLP 0037.000.000#3 — recover a computed store through a
//! receiver that may alias a checked row or its containing array.
use super::*;
use ibex_aot::analyze::{DecodedOp as Op, analyze_function};

#[test]
#[ignore = "links the diagnostic runtime and compares every budget"]
fn indexed_alias() {
    let dir = workspace("indexed-alias");
    fs::write(
        dir.join("main.mjs"),
        r#"
function pick(xs){return xs[this.index]}
function visit(xs,out,key,value) {
    let sum=0
    for(let i=0;i<3;i++){
        let row=this.pick(xs)
        let a=row.x
        out[key]=value
        sum+=row.x+a
    }
    return sum
}
let s={index:0,pick,visit}
function record(x){return {x}}
let row=record(2),xs=[row],out={x:0}
console.log("warm",s.visit(xs,out,"x",4),s.visit(xs,out,"x",9),out.x)
console.log("same",s.visit(xs,row,"x",7),row.x)
console.log("array",s.visit(xs,xs,0,record(11)),xs[0].x)
let trap={set x(v){console.log("set",v);throw 42}}
try{s.visit(xs,trap,"x",3)} catch(e){console.log("caught",e)}
Object.defineProperty(xs,"0",{get(){console.log("read");return row}})
console.log("getter",s.visit(xs,out,"x",2))
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "visit", "pick", 60_000);
    let file = dir.join("predicted.pgo");
    let mut rows = fs::read_to_string(&file).unwrap();
    let module = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&module).unwrap();
    for id in [caller, child] {
        for inst in analyze_function(&view, id).unwrap().insts {
            let mask = match inst.op {
                Op::GetById { ic, .. } => {
                    rows.push_str(&format!("ic {id} {ic} 1\n"));
                    32u64 | (1u64 << 32)
                }
                Op::PutByVal { .. } => 32u64 | (4u64 << 16),
                Op::GetByVal { .. } => 64u64 | (1u64 << 16) | (16u64 << 32),
                _ => continue,
            };
            rows.push_str(&format!("values {id} {} {mask} 0 60000\n", inst.pc));
        }
    }
    fs::write(file, rows).unwrap();
    let reference = compile(&dir, "empty");
    let modes = ["check-separated", "check-dense", "check-stamp"];
    for mode in modes {
        assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert!(c.contains("/* disjoint store */"));
        if mode == "check-stamp" {
            assert!(c.contains("ib4_named_put(vm,c,"));
        }
        if mode == "check-dense" {
            assert!(c.contains("ib4_dense(c,layout->dense,"));
        }
        check_entry(&dir, mode);
    }
    compare_budgets(&dir, &modes, |s| {
        assert!(s.contains("warm 12 12 9\nsame 37 7\narray 58 11\nset 3\ncaught 42\nread\nread\nread\ngetter 42"),"{s}");
    });
    fs::remove_dir_all(dir).unwrap();
}
