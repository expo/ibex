//! @ref LLP 0037.000#95 — compare real warm hits and interruptions against the VM.
use super::*;

const SOURCE: &str = r#"
function main() {
  "use strict";
  function read(i) { return this[i < 0 ? this.length + i : i] }
  const table = [read], seen = [];
  function choose() {
    if (Array.isArray(this) || typeof this === "string") return table[0];
  }
  const bind = (key, select) => (flag, value, ...args) =>
    flag | 1 && value == null ? undefined : (select.call(value) ?? value[key]).apply(value, args);
  let fn = bind("at", choose);
  class Path { get last() { return fn(0, this.items, -1) } }
  const a = new Path(), b = new Path(), native = Array;
  a.items = [{}, 0]; b.items = [{}, 1, 2];
  function last(row) { return row.last }
  function warm() {
    for (let k=0; k<12; ++k) {
      a.items[1]=k;
      if(last(a)!==k || last(b)!==2) throw 99;
    }
  }
  warm();
  a.items = [47, 1, 2, 3];
  seen.push(last(a));
  a.items.pop();
  seen.push(last(a));
  a.items = [47, 0];
  warm();
  const saved = fn;
  fn = () => 10;
  seen.push(last(b));
  fn = saved;
  warm();
  table[0] = () => 11;
  seen.push(last(b));
  table[0] = read;
  warm();
  read.apply = () => 12;
  seen.push(last(b));
  delete read.apply;
  warm();
  choose.call = () => () => 13;
  seen.push(last(b));
  delete choose.call;
  warm();
  const proto = Function.prototype, apply = proto.apply, call = proto.call;
  proto.apply = () => 23;
  const x = last(b);
  proto.apply = apply;
  seen.push(x);
  warm();
  proto.call = () => () => 24;
  const y = last(a);
  proto.call = call;
  seen.push(y);
  warm();
  Array = {isArray() {seen.push(14); return true}};
  seen.push(last(b));
  Array = native;
  const test = native.isArray;
  warm();
  native.isArray = () => {seen.push(15); return true};
  seen.push(last(b));
  native.isArray = test;
  warm();
  Object.defineProperty(b.items, 2, {get() {seen.push(16); throw 17}});
  try { last(b) } catch(err) {seen.push(err)}
  const replacement = [0, 21];
  Object.defineProperty(a, "items", {get() {seen.push(20); return replacement}});
  seen.push(last(a));
  print(seen.join(","));
}
main();
"#;

// Probe the existing compact continuation immediately before entry. The
// second call must read the same value and charge the four guest entries.
const TRACE: &str = r#"
extern int ibex_aot_relative_hit(VmState *, CallFrame *, uint64_t, uint64_t *);
static uint32_t capture_word(const uint8_t *addr) {
    uint32_t value;
    memcpy(&value, addr, 4);
    return value;
}
static uint8_t *capture_location(VmState *vm, uint32_t closure) {
    uint8_t *cl = vm->cage_base + closure;
    uint8_t index = (uint8_t)vm->funcs[capture_word(cl + OFF_HDR_EXTRA)].init_data;
    return cl + OFF_CL_UPVALS + 4u * index;
}
static int32_t traced_get(VmState *vm, CallFrame *fp, uint64_t ov, Pic4 *pic, int gk,
    uint64_t site, uint64_t *out) {
    uint64_t v = *out;
    uint32_t before = vm->fuel_budget_left;
    int hit = gk == 2 && ibex_aot_relative_hit(vm, fp, ov, &v);
    if (hit) {
        // Model verified SetClosureUpval replacing either direct value capture.
        // Restore the real slot before any guest entry or safepoint.
        uint32_t cell = capture_word(capture_location(vm, (uint32_t)*out)) & ~STAG_MASK;
        uint32_t cl = capture_word(vm->cage_base + cell + OFF_UPVAL_VALUE);
        for (unsigned i = 0; i < 2; ++i) {
            uint8_t *slot = capture_location(vm, cl);
            uint32_t saved = capture_word(slot), nil = SV_NULL;
            uint64_t candidate = *out;
            memcpy(slot, &nil, 4);
            int stale = ibex_aot_relative_hit(vm, fp, ov, &candidate);
            memcpy(slot, &saved, 4);
            if (stale || candidate != *out || before != vm->fuel_budget_left) abort();
            cl = saved;
        }
    }
    int32_t status = ibex_aot_compact_get_id_slow(vm, fp, ov, pic, gk, site, out);
    if (hit) {
        if (status != DISPATCH_OK || *out != v || vm->fuel_budget_left != before-4) abort();
        fputs("verified hit\n", stderr);
    }
    return status;
}
"#;

#[test]
fn relative_getter_rechecks_dependencies_on_each_read() {
    let ibc = compile_js(SOURCE);
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "3,2,10,11,12,13,23,24,14,2,15,2,16,17,20,21");
    let options = ibex_aot::EmitOptions { ordinary: true, ..Default::default() };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &options)
        .unwrap()
        .replace("ibex_aot_compact_get_id_slow(vm, fp,", "traced_get(vm, fp,");
    let decl = "extern int32_t ibex_aot_compact_get_id_slow(";
    let start = code.find(decl).unwrap();
    let end = start + code[start..].find(';').unwrap() + 1;
    let (head, body) = code.split_at(end);
    let dir = TempDir::new("relative-dependencies");
    let bin = dir.path().join("getter").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n#include <stdlib.h>\n{head}\n{TRACE}\n{body}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let out = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let trace = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && trace.matches("verified hit").count() >= 32,
        "{trace}"
    );
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for step in [1, 3, 4, 5, 17, 41, 127] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step), false),
            run_step_fuel_interp(&ibc, step, false),
            "step {step}"
        );
    }
}
