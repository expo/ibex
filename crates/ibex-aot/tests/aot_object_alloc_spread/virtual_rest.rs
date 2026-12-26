//! @ref LLP 0037.000#87 — reuse only proofs that cannot run a getter or a replacement.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
fn virtual_rest_rechecks_captures_and_recovers_before_the_first_effect() {
    let ibc = compile_js(
        r#"
function probe() {
  "use strict";
  function read(i) { return this[i < 0 ? this.length + i : i] }
  const choices = [read], log = [];
  function choose() {
    if (Array.isArray(this) || typeof this === "string") return choices[0];
  }
  const bind = (key, select) => (flag, value, ...args) =>
    flag | 1 && value == null ? undefined : (select.call(value) ?? value[key]).apply(value, args);
  let fn = bind("at", choose);
  class Row {
    get answer() {
      let {data:xs, part:p} = this;
      return fn(0, xs, p === null ? -1 : -4) ?? null;
    }
    get part() {
      let {data:xs} = this, item = fn(0, xs, -2);
      return Array.isArray(item) ? item : null;
    }
  }
  const row = new Row(), token = {}, pair = [];
  const xs = row.data = [token, 2, pair, 5];
  for (let i=0; i<48; i++) {
    xs[2] = pair;
    if (row.part !== pair || row.answer !== token) throw 1;
    xs[2] = 3;
    if (row.answer !== 5) throw 2;
  }
  xs[3] = undefined;
  log.push(row.answer === null);
  xs[3] = 5;
  const saved = Array.isArray;
  Array.isArray = x => { log.push(6); return saved(x) };
  log.push(row.answer);
  Array.isArray = saved;
  choices[0] = i => i + 10;
  log.push(row.answer);
  choices[0] = read;
  read.apply = function(owner, args) { log.push(args.length); return args[0] };
  log.push(row.answer);
  delete read.apply;
  choose.call = function(){ return () => 11 };
  log.push(row.answer);
  delete choose.call;
  Object.defineProperty(xs, "2", { get() { log.push(12); throw 13 } });
  try { log.push(row.answer) } catch(e) { log.push(e) }
  Object.defineProperty(row, "part", { get() { log.push(14); return null } });
  log.push(row.answer);
  fn = (a,b,c) => 15;
  log.push(row.answer);
  print(log.join(','));
}
probe();
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let functions = (0..view.header.num_functions)
        .map(|id| analyze_function(&view, id).unwrap())
        .collect::<Vec<_>>();
    let target = functions
        .iter()
        .find(|f| matches!(f.insts[0].op, DecodedOp::NewRestArray { .. }))
        .unwrap()
        .fn_id;
    let mut feedback = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for f in &functions {
        for inst in &f.insts {
            if matches!(inst.op, DecodedOp::Call3 { .. }) {
                feedback
                    .mono_calls
                    .insert((f.fn_id, (inst.pc + inst.len - 1) as u32), (target, 1000));
            }
        }
    }
    let ordinary = ibex_aot::EmitOptions { ordinary: true, ..Default::default() };
    let options = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(feedback)),
        ..ordinary.clone()
    };
    let direct = "=vr_result; budget-=3u;";
    let both = "budget-=7u; SAVE_BUDGET();";
    let plain = ibex_aot::emit_c_module_with_options(&ibc, &ordinary).unwrap();
    assert!(!plain.contains(direct) && !plain.contains(both));
    let code = ibex_aot::emit_c_module_with_options(&ibc, &options).unwrap();
    assert!(code.contains(direct));
    assert!(code.contains(both));
    let trace = code
        .replace(direct, &format!("{direct} fputs(\"direct\\n\",stderr);"))
        .replace(both, &format!("{both} fputs(\"joined\\n\",stderr);"));
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "true,6,6,6,5,9,1,1,-1,11,12,13,14,5,14,15");
    let dir = TempDir::new("virtual-rest");
    let bin = dir.path().join("rest").with_extension(EXE_EXTENSION);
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
    // Only the Apple arm64 JIT-less runtime publishes these verified roles.
    if cfg!(all(target_arch = "aarch64", target_vendor = "apple")) {
        let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
        let events = String::from_utf8_lossy(&run.stderr);
        assert!(events.matches("direct").count() > 20, "{events}");
        assert!(events.matches("joined").count() > 60, "{events}");
    }
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [1, 3, 4, 7, 8, 19, 83] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false),
            "grant {grant}"
        );
    }
}
