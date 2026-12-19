//! @ref LLP 0024#11-typed-tier-2026-12-12 — a nested loop must preserve
//! fuel for the caller's next unchecked call.
use super::*;

#[test]
fn nested_leaf_loop_reserves_the_callers_continuation() {
    // At step 59 the first inner loop used to return one unit. The next
    // call spent it, and the outer backedge wrapped the unsigned budget.
    let src = &format!("function unused(o) {{ {} }}", "o.a = o.b + o.c; if (o.a > o.d) o.b = o.e;".repeat(80));
    let src = &(src.to_owned() + r#"
        function Leaf(v) { this.v = v; }
        Leaf.prototype.walk = function(x) { while (x > 0) x=x-1; return this.v; };
        Leaf.prototype.step = function(x) { this.v=this.v+x; return this.v; };
        function Driver(leaf) { this.leaf=leaf; this.acc=0; }
        Driver.prototype.run = function(n) {
            var i=0;
            while (i<n) {
                this.acc=this.acc+this.leaf.walk(53);
                this.acc=this.acc+this.leaf.step(1);
                i=i+1;
            }
            return this.acc;
        };
        var d=new Driver(new Leaf(1));
        print(d.run(3000));
    "#);
    let opt = CompileOptions {
        is_script: true,
        ..Default::default()
    };
    let ibc = compile_source(src, &opt).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.matches("budget--;t=ty_").count() >= 2);
    // A recursive root can also call walk. Its unbounded entry path
    // disallows batching in the other root that shares this loop.
    let shared = src.replace(
        "var d=",
        r#"
        Driver.prototype.recur=function(n) {
            var x=0;
            while (x<n) x=x+this.leaf.walk(53);
            if (n>1) return this.recur(n-1);
            return x;
        };
        var d="#,
    ) + "print(d.recur(3));";
    let mixed = ibex_aot::emit_c_module(&compile_source(&shared, &opt).unwrap()).unwrap();
    assert!(mixed.matches("static int32_t ty_try_").count() >= 3);
    assert!(!mixed.contains("budget--;t=ty_"));

    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("nested_budget");
    let bin = dir.path().join("nested_budget");
    compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    for step in [7, 59, 257] {
        let out = Command::new(&bin)
            .args([
                "--no-lockdown",
                "--print-fuel",
                "--step-fuel",
                &step.to_string(),
            ])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel(&err), (fuel, Some(fuel / step)), "step={step}");
    }
}
