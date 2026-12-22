//! @ref LLP 0037.000.000#3 — bind only checked synthetic properties.
//! A changed receiver can require executing a guest getter instead.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
#[ignore = "links a diagnostic runtime and compares every budget"]
fn fixed_view_metadata() {
    let dir = workspace("metadata");
    fs::write(
        dir.join("main.mjs"),
        r#"
function measure(){return this.bytes.byteLength + this.bytes.byteOffset}
function sum(n,other) {
    let s=0
    for(let i=0;i<n;i++){
        s+=this.measure()
        if(i===1)this.bytes=other
    }
    return s
}
let buf=new Uint8Array(12)
let a=new Uint8Array(buf.buffer,1,4)
let b=new Uint8Array(buf.buffer,0,3)
let obj={bytes:a,measure,sum}
console.log("warm",obj.sum(3,a),obj.sum(3,a),obj.sum(3,a))
console.log("replace",obj.sum(4,b),obj.sum(4,b))
let other={get byteLength(){console.log("getter");throw 32}}
try {obj.sum(4,other)} catch(e){console.log("caught",e)}
"#,
    )
    .unwrap();
    let (caller, child) = predict(&dir, "sum", "measure", 60_000);
    let path = dir.join("predicted.pgo");
    let mut data = fs::read_to_string(&path).unwrap();
    let bytes = fs::read(dir.join("guest.ibc")).unwrap();
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let f = analyze_function(&view, child).unwrap();
    let owner = f
        .insts
        .iter()
        .find_map(|i| match i.op {
            DecodedOp::LoadThis(r) => Some(r),
            _ => None,
        })
        .unwrap();
    for inst in f.insts {
        let DecodedOp::GetById { ic, obj, .. } = inst.op else {
            continue;
        };
        let (kind, mask) = if obj == owner {
            (1, 32u64 | (16u64 << 32))
        } else {
            (8, 128u64 | (1u64 << 32))
        };
        data.push_str(&format!(
            "ic {child} {ic} {kind}\nvalues {child} {} {mask} 0 30000\n",
            inst.pc
        ));
    }
    for ic in 0..view.function_meta(caller).unwrap().num_ics {
        data.push_str(&format!("ic {caller} {ic} 1\n"));
    }
    fs::write(path, data).unwrap();
    let reference = compile(&dir, "empty");
    let modes = ["extent", "check-extent"];
    for mode in modes {
        assert_eq!(reference["ibcSha256"], compile(&dir, mode)["ibcSha256"]);
        let c = fs::read_to_string(dir.join(format!("{mode}.c"))).unwrap();
        assert_eq!(c.matches("=ib4_extent(vm,").count(), 2);
    }
    check_entry(&dir, "check-extent");
    compare_budgets(&dir, &modes, |log| {
        assert!(
            log.contains("warm 15 15 15\nreplace 16 12\ngetter\ncaught 32"),
            "{log}"
        );
    });
    fs::remove_dir_all(dir).unwrap();
}
