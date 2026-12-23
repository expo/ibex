//! @ref LLP 0037.000#189 — a register call can fall through to a native or retry.
use super::*;

#[test]
fn changing_callee_before_native_probe() {
    // Isolate the optional compiler policy from parallel tests.
    if std::env::var("IBEX_AOT_IBEX4_ROUTE").as_deref() != Ok("guest") {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "compact::changing_callee_before_native_probe"])
            .env("IBEX_AOT_IBEX4_ROUTE", "guest")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let code = verify_aot_parity(
        "changing_call",
        r#"
let ticks = 0;
function visit(fn, ops, a, b, c, d) {
  let x = 0;
  try {
    x = fn(a.n);
    x = ops[0](x);
    x = ops[1](x);
    x = ops[2](x);
    x = ops[3](x);
    x = fn(x); x = fn(x); x = fn(x); x = fn(x);
    x = fn(x); x = fn(x); x = fn(x);
    x = ops[4](x);
    console.log(a.n, b.n, c.n, d.n, x);
  } catch (err) {
    console.log(a.n, b.n, c.n, d.n, x, err === "fault", err instanceof TypeError);
  }
}
const a = {n:-4}, b = {n:2}, c = {n:3}, d = {n:4};
function step(x) { ticks++; return {x:x+1}.x; }
function fail(x) { ticks++; a.n = x; throw "fault"; }
function bump(n, x) { d.n += 2; return x+n; }
const proxy = new Proxy(step, {apply(target, self, args) { ticks++; return target(args[0])+1; }});
const ops = [Math.abs, step, bump.bind(null, 5), proxy, Math.floor];
visit(step, ops, a, b, c, d);
ops[3] = fail;
visit(Math.abs, ops, a, b, c, d);
ops[2] = null;
visit(step, ops, d, c, b, a);
console.log(ticks, a.n, d.n);
"#,
        1,
    );
    assert!(code.contains("if (__builtin_expect(_rf == NULL, 0)) {\n      if (!_fl_hit"));
}
