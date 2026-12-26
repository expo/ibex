//! @ref LLP 0037.000#101 — recover before a getter or conversion, publish a fresh array once.
use super::*;

#[test]
fn string_operations_preserve_order_identity_and_publication() {
    check_strings(false);
}

// Keep many labels and one frequently used register. The mixed plan
// must handle both C locals and slots in the same function.
fn pressure() -> String {
    (0..72).map(|i| format!("if(hash<{i})hash++;")).collect()
}

fn check_strings(mixed: bool) {
    let params = (0..50)
        .map(|n| format!("p{n}"))
        .collect::<Vec<_>>()
        .join(",");
    let src = r#"
function make(){
    let pos=0, last=0, unit, row, hits=0;
    function scan(text, n, PARAMS){
        for(let i=0;i<n;i++){
            unit=text.charCodeAt(pos);
            row=["piece",text.slice(pos,last+1),pos,last];
        }
        return row;
    }
    const cc=String.prototype.charCodeAt, slice=String.prototype.slice;
    const a=scan("abc",80);
    pos=1; last=2;
    const b=scan("a文!",75);
    print(unit,a.join("/"),b.join("/"),a===b);
    b.push(9); print(b.length,a.length);
    pos=-1; print(scan("abc",2).join("/"),unit);
    pos=1.5; print(scan("abc",2).join("/"),unit);
    pos=0; last=0;
    const pinned=scan("abc",4);
    String.prototype.charCodeAt=cc.bind("Z");
    String.prototype.slice=slice.bind("Q");
    print(scan("abc",1).join("/"),unit);
    String.prototype.charCodeAt=cc;
    String.prototype.slice=slice;
    scan("abc",4);
    Object.defineProperty(String.prototype,"charCodeAt",{configurable:true,get(){
        hits++; pos=2; return cc;
    }});
    Object.defineProperty(String.prototype,"slice",{configurable:true,get(){
        hits++; pos=1; return slice;
    }});
    last=2;
    print(scan("abc",1).join("/"),unit,hits);
    const saved=row;
    Object.defineProperty(String.prototype,"slice",{configurable:true,get(){
        hits++; throw 31;
    }});
    try { scan("xyz",1) } catch(e) {print(e,unit,hits,row===saved,pinned.join("/"))}
    Object.defineProperty(String.prototype,"charCodeAt",{configurable:true,writable:true,value:cc});
    Object.defineProperty(String.prototype,"slice",{configurable:true,writable:true,value:slice});
    pos=0; last=99;
    const long=scan("Y".repeat(110),10);
    print(long[1].length,unit);
}
make();
"#;
    let src = if mixed {
        src.replace(", PARAMS", "").replace(
            "return row;",
            &format!(
                "if(n<0){{let hash=0; {} return hash;}} return row;",
                pressure()
            ),
        )
    } else {
        src.replace("PARAMS", &params)
    };
    let ibc = compile_js(&src);
    let ordinary = ibex_aot::EmitOptions { ordinary: true, ..Default::default() };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &ordinary).unwrap();
    assert!(code.contains("if (!sr_char("), "missing character path");
    assert!(code.contains("=sr_array("), "missing array path");
    let code = code
        .replace("=unit;\n", "=unit; ++char_hits;\n")
        .replace("u,items);", "u,items); ++array_hits;");
    let dir = TempDir::new("strings");
    let bin = dir.path().join("run").with_extension(EXE_EXTENSION);
    let prologue = r#"
#include <stdio.h>
static unsigned char_hits,array_hits;
__attribute__((destructor)) static void report_hits(void) {
    if (char_hits>100 && array_hits>100) fputs("both hit\n",stderr);
}
"#;
    ibex_aot::link_c_with_runtime(
        &format!("{prologue}\n{code}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let result = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && stderr.contains("both hit"),
        "{stderr}"
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "25991 piece/a/0/0 piece/文!/1/2 false\n5 4\npiece/c/-1/2 NaN\npiece/bc/1.5/2 98\npiece/Q/0/0 90\npiece/bc/1/2 99 2\n31 122 4 true piece/a/0/0\n100 89"
    );
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [3, 13, 127, 4096] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false)
        );
    }
}

#[test]
fn code_unit_branches() {
    let key = "IBEX_AOT_IBEX4_CHAR_BRANCHES";
    if std::env::var(key).as_deref() != Ok("both") {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "strings::code_unit_branches", "--nocapture"])
                .env(key, "both")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    check_strings(true);
    let src = r#"
function test(){
  let pos=0, value, log="";
  function scan(text,n){
    let hash=0;
    for(let i=0;i<n;i++){
      switch(value=text.charCodeAt(pos)){
        case 9:case 32: hash+=2;break;
        case 40:case 41: hash+=3;break;
        case 64: hash+=5;break;
        case 91:case 92:case 93: hash+=7;break;
        case 125:case 127: hash+=11;break;
        default: hash+=13;
      }
      pos++;
    }
    if(n<0){PRESSURE}
    return hash;
  }
  print(scan("@([]) \t\\}\x7f\x80文",12),value,pos);
  pos=-1;print(scan(" ",3),value,pos);
  pos=0;print(scan("@",1));
  const cc=String.prototype.charCodeAt;
  String.prototype.charCodeAt=cc.bind("[");
  pos=0;print(scan(" ",1),value);
  Object.defineProperty(String.prototype,"charCodeAt",{configurable:true,get(){
      pos=1;log+="g";return cc;
  }});
  print(scan("@]",1),value,log);
  Object.defineProperty(String.prototype,"charCodeAt",{configurable:true,writable:true,value(){
      log+="t";throw 89;
  }});
  try{scan("[",2)}catch(e){print(e,value,pos,log)}
  String.prototype.charCodeAt=cc;
}
test();
"#
    .replace("PRESSURE", &pressure());
    let ibc = compile_js(&src);
    let ordinary = ibex_aot::EmitOptions { ordinary: true, ..Default::default() };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &ordinary).unwrap();
    let decision = "switch ((uint32_t)u64_to_f64(unit))";
    assert!(code.contains(decision));
    assert!(code.contains(" = _fr["));
    let code = code.replace(decision, &format!("++decisions; {decision}"));
    let prologue = r#"
#include <stdio.h>
static unsigned decisions;
__attribute__((destructor)) static void report_hits(void) {
    if (decisions>=10) fputs("dispatch hit\n",stderr);
}
"#;
    let dir = TempDir::new("branches");
    let bin = dir.path().join("run").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("{prologue}\n{code}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let result = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && stderr.contains("dispatch hit"),
        "{stderr}"
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "84 25991 12\n28 NaN 2\n5\n7 91\n7 93 g\n89 93 2 gt"
    );
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in 1..=expected.1 {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false)
        );
    }
}
