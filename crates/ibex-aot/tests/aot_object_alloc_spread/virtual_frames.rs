//! @ref LLP 0037.000#86 — materialize after a store without repeating it.
use super::*;
use ibex_aot::analyze::{DecodedOp::*, analyze_function};

const SOURCE: &str = r#"
function factory(after) {
  class Bag {
    constructor() {
      this.success=0;
      this.failure=0;
      this.summary={score:0};
      this.list=[{key:new Uint8Array([2,0,1]),result:97},
                 {key:new Uint8Array([2,4,6]),result:41}];
    }
    choose(input,offset,count) {
      outer: for (const row of this.list) {
        let key=row.key;
        for(let i=0;i<count;i++) {
          if(key[i]!==input[offset+i]) continue outer;
        }
        return row.result;
      }
      return null;
    }
    consume(input,offset,count) {
      const v=this.choose(input,offset,count);
      if(v!=null) {
        this.success++;
        return v;
      }
      this.failure++;
      const amount=after(this,input,offset);
      this.summary.score+=amount;
      return amount;
    }
  }
  return new Bag();
}
function invoke(b,input) {
  return b.consume(input,1,3);
}
let observed=0;
const b=factory(function (obj,input,offset) {
  observed++;
  let sum=0;
  for(let k=0;k<37;k++)sum+=k;
  if(obj.failure===4) throw "cold";
  if(obj.failure===15) {
    let score=obj.summary.score;
    Object.defineProperty(obj.summary,"score",{
      get(){return score;},
      set(v){score=v; if(obj.failure===19) throw "setter";}
    });
  }
  return sum+input[offset]+obj.failure;
});
let total=0;
let x=new Uint8Array([9,2,4,6]);
for(let i=0;i<72;i++) {
  x[2]=i%3===2?3:4;
  try {total+=invoke(b,x);} catch(e){print(e,observed,b.failure);}
}
print(b.success,b.failure,observed,total,b.summary.score);
const other=factory(function(obj){return -obj.failure;});
for(let i=0;i<6;i++) print(invoke(other,x),other.failure);
b.success=268435455;
x[2]=4;
print(invoke(b,x),b.success);
const original=b.choose;
b.choose=function(){observed++;return 311;};
print(invoke(b,x),observed);
b.choose=original;
Object.defineProperty(b,'success',{get(){return 8},set(v){observed+=v;throw 777;}});
try {invoke(b,x);}catch(e){print(e,observed);}
Object.defineProperty(b.list[0],'key',{get(){throw 212;}});
try {invoke(b,x);}catch(e){print(e,observed);}
"#;

fn emit_for(ibc: &[u8]) -> (String, String) {
    let view = ibex_bc::verify_module_header(ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let mut fb = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(ibc),
        ..Default::default()
    };
    for (caller, target) in [("invoke", "consume"), ("consume", "choose")] {
        let owner = id(caller);
        let f = analyze_function(&view, owner).unwrap();
        let inst = f
            .insts
            .iter()
            .find(|i| matches!(i.op, Call { argc: 3, .. }))
            .unwrap();
        fb.mono_calls
            .insert((owner, (inst.pc + inst.len - 1) as u32), (id(target), 1000));
    }
    let emit = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ..Default::default()
    };
    let text = ibex_aot::emit_c_module_with_options(ibc, &emit).unwrap();
    let tag = format!("unsigned status=ibex_aot_virtual_{}(", id("consume"));
    (text, tag)
}

#[test]
fn publish_after_counter_before_reentrant_call() {
    let ibc = compile_js(SOURCE);
    let (text, tag) = emit_for(&ibc);
    assert!(text.contains(&tag), "missing profiled writer");
    let expected = run_interpreted(&ibc, false, false);
    assert!(
        expected.0.starts_with("cold 4 4\nsetter 19 19\n48 24 24"),
        "{expected:?}"
    );
    let trace = text.replace(
        "if (status) {\n            budget=left;",
        r#"if (status) {
        if (status>=3u) fputs("resume\n",stderr);
        if (status==2u) fputs("commit\n",stderr);
        budget=left;"#,
    );
    let trace = trace
        .replace(
            "if(st!=DISPATCH_OK) return st;\n        window",
            // The callback increments observed before its loop. Count only a pause
            // in that child after entry, not exhaustion while pushing the frame.
            r#"if(st==DISPATCH_BUDGET && vm->fp==fp+1 &&
               vm->cur_ip!=vm->funcs[vm->fp->fn_id].code) fputs("callback pause\n",stderr);
        if(st==DISPATCH_THROW) fputs("callback throw\n",stderr);
        if(st!=DISPATCH_OK) return st;
        fputs("published\n",stderr);
        window"#,
        )
        .replace(
            "return ibex_aot_finish_interpreted(vm,result);",
            "fputs(\"recover\\n\",stderr); return ibex_aot_finish_interpreted(vm,result);",
        );
    let dir = TempDir::new("virtual");
    let bin = dir.path().join("check").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let output = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&output.stderr);
    assert!(
        events.matches("commit").count() > 35 && events.matches("resume").count() > 16,
        "{events}"
    );
    assert!(
        events.matches("published").count() > 16 && events.matches("recover").count() >= 4,
        "{events}"
    );
    // The setter throws in the suffix, independently of the callback.
    assert_eq!(events.matches("callback throw").count(), 1, "{events}");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    let mut paused_in_callback = false;
    for grant in [5, 17, 31, 71, 127, 511] {
        let out = Command::new(&bin)
            .args(["--no-lockdown", "--print-fuel", "--step-fuel"])
            .arg(grant.to_string())
            .output()
            .unwrap();
        let trace = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "grant {grant}: {trace}");
        paused_in_callback |= trace.lines().any(|line| line == "callback pause");
        let fuel = trace
            .lines()
            .find_map(|line| line.strip_prefix("fuel_spent="))
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert_eq!(
            (String::from_utf8_lossy(&out.stdout).trim().to_owned(), fuel),
            run_step_fuel_interp(&ibc, grant, false),
            "grant {grant}"
        );
    }
    assert!(
        paused_in_callback,
        "no published callback suspended in its loop"
    );
}
