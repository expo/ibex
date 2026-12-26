//! @ref LLP 0037.000#244 — require native hits, then invalidate the predicted callee.
use super::*;

#[test]
fn untrained_packed_rows() {
    let policy = [
        ("IBEX_AOT_IBEX4", "change"),
        ("IBEX_AOT_IBEX4_REACH", "loops"),
        ("IBEX_AOT_IBEX4_PROJECTION", "rows"),
    ];
    if policy
        .iter()
        .any(|&(k, v)| std::env::var(k).as_deref() != Ok(v))
    {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "inferred::untrained_packed_rows", "--nocapture"])
            .envs(policy)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let driver = r#"
const xs=[{one:1,two:2},{one:3,two:4},{one:5,two:6}];
const a=[null,null,null], b=[null,null,null], log=[];
for (let i=0;i<18;i++) {
  if (!mapRows(xs,a,b,split,'key')) throw 7;
}
log.push(a.join(''),b.join(''));
const alias=xs.slice();
mapRows(alias,alias,alias,split,'key');
log.push(alias.join(''));
// An indirect replacement can escape the set of predicted origins.
const other=[(row,k)=>({one:row.two,two:row.one})].pop();
mapRows(xs,a,b,other,'key');
log.push(a.join(''));
Object.defineProperty(xs[1],'one',{get(){log.push(a[0]);throw 81}});
try { mapRows(xs,a,b,split,'key') } catch(e) { log.push(e,b[1]); }
const partial=[{one:7,two:8}, , {one:9,two:10}];
const proto=Object.create(Array.prototype);
Object.defineProperty(proto,'1',{get(){
  log.push(a[0],b[0]);
  return {one:11,two:12};
}});
Object.setPrototypeOf(partial,proto);
mapRows(partial,a,b,split,'key');
log.push(a.join(':'),b.join(':'));
print(log.join(','));
"#;
    let ibc = compile_js(&[PACKED_MAP, driver].concat());
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "135,246,246,246,1,81,3,7,8,7:11:9,8:12:10");
    let code = ibex_aot::emit_c_module_with_options(&ibc, &ibex_aot::EmitOptions { ordinary: true, ..Default::default() }).unwrap();
    let row = "budget-=cost; r";
    assert!(code.contains("row_store(vm,cage,") && code.contains(row));
    let marked = code.replace(row, &format!("fputs(\"row\\n\",stderr); {row}"));
    let dir = TempDir::new("inferred");
    let bin = dir.path().join("rows").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{marked}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    assert!(run.status.success());
    let events = String::from_utf8_lossy(&run.stderr);
    assert!(
        events.lines().filter(|l| *l == "row").count() > 20,
        "{events}"
    );
    for stress in [true, false] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 2, 3, 4, 7, 13, 61] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false),
            "step {step}"
        );
    }
}
