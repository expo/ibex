//! Record loops next to the two other owners of number slots: inline fractions and typed code.
use super::*;

fn check(source: &str, name: &str, is_script: bool, markers: &[&str]) {
    let ibc = compile_source(source, &CompileOptions { is_script, ..Default::default() }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    for marker in markers {
        assert!(code.contains(marker), "{marker}");
    }
    let (expected, _) = run_interpreted(&ibc);
    let dir = TempDir::new(name);
    let bin = dir.path().join(name);
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for args in [&[][..], &["--step-fuel", "7"][..]] {
        let result = Command::new(&bin).args(args).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
    }
}

// The private boxes in `y` select the in-place path while every `x` stays an inline fraction.
// @ref LLP 0024#32-merging-main-with-the-runtime-jit-2026-12-15 — a fraction is not a box
#[test]
fn record_loop_keeps_fractions_inline_next_to_private_boxes() {
    check(r#"
        function step(rows, dx, dy) {
            for (let i = 0; i < rows.length; i++) { const p = rows[i]; p.x = p.x + dx; p.y = p.y + dy; }
        }
        function drive(rows) {
            for (let k = 0; k < 40; k++) { step(rows, 0.0625, 0.25); step(rows, -0.0625, 0.5); }
            step(rows, 0.0625, 0.25);
            let s = 0;
            for (let i = 0; i < rows.length; i++) { const p = rows[i]; s = s + p.x * p.y; }
            return s;
        }
        const rows = [];
        for (let i = 0; i < 40; i++) rows.push({ x: (i + 1) / 64, y: i + 0.1 });
        print(drive(rows), rows.map(p => p.x + ":" + p.y).join());
    "#, "fraction_rows", false, &["numeric record loop"]);
}

// `run` copies the raw slot of a box that `step` allocated and would otherwise update in place.
// @ref LLP 0031.020#revised-ownership-boundary — typed code gives a box a second owner
#[test]
fn record_loop_leaves_boxes_shared_by_typed_code_alone() {
    check(r#"
        function Point(x, y) { this.x = x; this.y = y; }
        Point.prototype.get = function(n) { while (n > 0) n = n - 1; return this.x; };
        function Copy(p) { this.p = p; this.v = 0; this.n = 0; }
        Copy.prototype.run = function(k) {
            var i = 0;
            while (i < k) { this.v = this.p.get(2); this.n = this.n + 1; i = i + 1; }
            return this.n;
        };
        function step(rows, dx, dy) {
            for (var i = 0; i < rows.length; i++) { var p = rows[i]; p.x = p.x + dx; p.y = p.y + dy; }
        }
        var rows = [], copies = [];
        for (var i = 0; i < 40; i++) { rows.push(new Point(i + 0.3, i + 0.7)); copies.push(new Copy(rows[i])); }
        function drive(rows, copies) {
            var ok = 0;
            for (var k = 0; k < 200; k++) {
                step(rows, 0.25, 0.5);
                step(rows, 0.25, 0.5);
                var c = copies[k % 40];
                c.run(3);
                var before = c.v + 0;
                step(rows, 1.5, 2.5);
                if (c.v === before && before !== rows[k % 40].x) ok++;
            }
            return ok;
        }
        print(drive(rows, copies), copies[3].v, rows[3].x);
    "#, "shared_boxes", true, &["numeric record loop", "#define TY_ROOT_", "#define AOT_SHARES_SLOTS"]);
}
