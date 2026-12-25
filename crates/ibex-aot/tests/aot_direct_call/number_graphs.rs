use super::interpret_with_lockdown;
use super::method_graphs::{check_graph, compile_script};

/// A loop the graph always takes, so that a test still has a graph when it refuses the code under test.
const KEEP: &str = "function Keep() { this.v = 0.5; } Keep.prototype.run = function(n) { var t = 0.25; for (var i = 0; i < n; i++) t += this.v * i; return t; }; console.log(new Keep().run(1000));";

/// `check_graph`, and the same output and fuel as the interpreter. Returns how many activations
/// entered the graph in the C as emitted.
fn check_number(name: &str, source: &str, hits: usize, exits: usize) -> usize {
    let entered = check_graph(name, source, hits, exits);
    let (out, fuel) = interpret_with_lockdown(&compile_script(source), false);
    let dir = std::env::temp_dir().join(format!("ibex_number_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join(name).with_extension(std::env::consts::EXE_EXTENSION);
    let opts = ibex_aot::CompileAotOptions { rt_lib_path: Some(super::ensure_aot_rt_lib()), ..Default::default() };
    let ordinary = ibex_aot::EmitOptions { ordinary: true, ..Default::default() };
    ibex_aot::compile_aot_binary_with_emit(&compile_script(source), &bin, &opts, &ordinary).unwrap();
    let run = std::process::Command::new(&bin).args(["--no-lockdown", "--print-fuel"]).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim_end(), out.trim_end(), "{name} against the interpreter");
    assert!(String::from_utf8_lossy(&run.stderr).contains(&format!("fuel_spent={fuel}")), "{name}: fuel {fuel} in the interpreter");
    entered
}

/// Classes made by a factory, with a literal prototype and a constructor that only forwards.
const POINTS: &str = r#"
    var Maker = { create: function() { return function() { this.setup.apply(this, arguments); }; } };
    var Lib = {}; Lib.Geo = {};
    Lib.Geo.Point = Maker.create();
    Lib.Geo.Point.prototype = {
        x: 0, y: 0,
        setup: function(x, y) { this.x = x ? x : 0; if (!y) y = 0; this.y = y; },
        plus: function(a, b) { return new Lib.Geo.Point(a.x + b.x, a.y + b.y); },
        times: function(a, f) { return new Lib.Geo.Point(a.x * f, a.y * f); },
        size: function() { return Math.sqrt(this.x * this.x + this.y * this.y); }
    };
    Lib.Geo.Hit = Maker.create();
    Lib.Geo.Hit.prototype = { found: false, at: null, far: null, setup: function() { this.seen = new Lib.Geo.Point(0, 0.5); } };
    function Walk() { this.points = []; this.sum = 0; }
    Walk.prototype.probe = function(p, f) {
        var hit = new Lib.Geo.Hit();
        var q = Lib.Geo.Point.prototype.plus(p, Lib.Geo.Point.prototype.times(p, f));
        if (q.size() > 2) { hit.found = true; hit.at = q; hit.far = q.size(); }
        return hit;
    };
    Walk.prototype.run = function(n) {
        var total = 0.5;
        for (var i = 0; i < n; i++) {
            for (var j = 0; j < this.points.length; j++) {
                var hit = this.probe(this.points[j], i / n);
                total += hit.found ? hit.far + hit.at.x : hit.seen.y;
                this.sum = total;
            }
        }
        return total;
    };
    var w = new Walk();
    w.points.push(new Lib.Geo.Point(1.25, -1)); w.points.push(new Lib.Geo.Point(-0, 2)); w.points.push(new Lib.Geo.Point());
    function report(n) { var r; try { r = w.run(n); } catch (e) { r = e.message; } console.log(r, w.sum); }
    report(9); // Ordinary code builds an arguments object of each length once.
    report(9);
"#;

// @ref LLP 0024#118-numbers-in-registers — wrong guesses in the middle of a run
#[test]
fn number_graph_keeps_effects_when_a_field_is_no_number() {
    check_graph("numbers_fields", &format!("{POINTS}{}", r#"
        w.points[1].x = "3"; report(5);
        w.points[1].x = NaN; report(5);
        w.points[1].x = { valueOf: function() { if (this.n++ > 4) throw new Error("late"); return 1.5; }, n: 0 }; report(5);
        w.points[1] = Object.freeze(new Lib.Geo.Point(1e300, 1e300)); report(5);
    "#), 3, 23);
}

// @ref LLP 0024#118-numbers-in-registers — `new` through a forwarding constructor
#[test]
fn number_graph_sees_replaced_constructors_and_builtins() {
    check_graph("numbers_replaced", &format!("{POINTS}{}", r#"
        var P = Lib.Geo.Point.prototype, setup = P.setup, apply = Function.prototype.apply, sqrt = Math.sqrt, calls = 0;
        Math.sqrt = function(v) { calls++; return sqrt(v) + 1; }; report(4); Math.sqrt = sqrt; report(4);
        P.setup = function(x, y) { calls++; this.y = y; this.x = x; }; report(4); P.setup = setup; report(4); report(4);
        Function.prototype.apply = function(o, a) { calls++; return apply.call(this, o, a); }; report(4); Function.prototype.apply = apply; report(4); report(4);
        setup.apply = function(o, a) { calls++; o.x = a[0]; o.y = 7; }; report(4); delete setup.apply;
        Object.defineProperty(Lib.Geo.Hit.prototype, "far", { set: function(v) { calls++; }, get: function() { return 1; }, configurable: true }); report(4);
        console.log(calls);
    "#), 6, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a method found on the prototype of the prototype
#[test]
fn number_graph_follows_inherited_methods() {
    check_number("numbers_inherited", r#"
        function extend(to, from) { for (var k in from) to[k] = from[k]; return to; }
        function Base() {}
        Base.prototype = { wrap: function(t) { t = t % 2; return t < 1 ? t * 0.5 : t - 2; } };
        function Tile(d) { this.d = d; }
        Tile.prototype = extend(new Base(), { at: function(u) { return this.wrap(u * this.d); } });
        function Walk(t) { this.t = t; this.s = 0; }
        Walk.prototype.run = function(n) { var s = 0.25; for (var i = 0; i < n; i++) { s += this.t.at(i / 3); this.s = s; } return s; };
        var w = new Walk(new Tile(0.7));
        function report() { console.log(w.run(40), w.s); }
        report(); report();
        var wrap = Base.prototype.wrap, up = Object.getPrototypeOf(Tile.prototype), calls = 0;
        // A computed name, so that the compiler still expects the first `wrap`.
        Base.prototype["wr" + "ap"] = function(t) { calls++; return 1; }; report(); Base.prototype["wr" + "ap"] = wrap; report(); report();
        Object.setPrototypeOf(Tile.prototype, { wrap: function(t) { return 3; } }); report();
        Object.setPrototypeOf(Tile.prototype, up); report(); report();
        // Last, since a deleted property leaves a prototype the tier no longer reads. An assignment
        // would make the compiler expect an own `wrap` from the start.
        Object.defineProperty(Tile.prototype, "wrap", { value: function(t) { return 2; }, configurable: true }); report();
        delete Tile.prototype.wrap; report();
        console.log(calls);
    "#, 4, 0);
}

// @ref LLP 0024#118-numbers-in-registers — `this` copied into another register inside `new`
#[test]
fn number_graph_leaves_new_when_this_moves_to_another_register() {
    check_number("numbers_this_alias", &format!("{KEEP}{}", r#"
        var Cfg = { a: 100.25 };
        function U(a, b, q) { var p = this; this.a = a; this.b = b; if (a > b) p = q; this.s = p.a + 0.5; }
        U.prototype.grow = function(k) { return new U(this.a * k, this.b, Cfg); };
        function Walk(u) { this.u = u; this.t = 0; }
        Walk.prototype.run = function(n) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.u.grow(1.5); t += v.s; this.t = t; } return t; };
        var w = new Walk(new U(1.25, 1000, Cfg));
        for (var r = 0; r < 3; r++) console.log(w.run(2000), w.t);
        w.u = new U(5000, 1, Cfg); console.log(w.run(2000), w.t);
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a field the constructor reads before it sets it
#[test]
fn number_graph_reads_prototype_defaults_inside_new() {
    check_number("numbers_default", &format!("{KEEP}{}", r#"
        function P(x) { this.x = x * this.scale; this.y = x + 0.25; }
        P.prototype.scale = 2;
        P.prototype.next = function(k) { return new P(this.y * k); };
        function Walk(p) { this.p = p; this.t = 0; }
        Walk.prototype.run = function(n) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.p.next(1.5); t += v.x; this.t = t; } return t; };
        var w = new Walk(new P(1.5));
        for (var r = 0; r < 3; r++) console.log(w.run(2000), w.t);
        P.prototype.scale = 3.5; console.log(w.run(2000), w.t);
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a constructor that reads globals
#[test]
fn number_graph_reads_globals_inside_new() {
    check_number("numbers_ctor_globals", &format!("{KEEP}{}", r#"
        var seed = 0.5, Cfg = { k: 2.25 };
        function P(a) { this.a = a; this.b = seed; this.s = this.a + Cfg.k; }
        P.prototype.next = function(k) { return new P(this.s * k); };
        function Walk(p) { this.p = p; this.t = 0; }
        Walk.prototype.run = function(n) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.p.next(0.5); t += v.s + v.b; this.t = t; } return t; };
        var w = new Walk(new P(1.5));
        for (var r = 0; r < 3; r++) console.log(w.run(2000), w.t);
        seed = "s"; Cfg.k = 1.5; console.log(w.run(20), w.t);
    "#), 4, 20);
}

// @ref LLP 0024#118-numbers-in-registers — fields set in branches take the order they ran in
#[test]
fn number_graph_keeps_the_order_fields_were_set() {
    check_number("numbers_field_order", &format!("{KEEP}{}", r#"
        function W(a, b) { if (a > b) { this.hi = a; this.lo = b; } else { this.lo = a; this.hi = b; } this.m = (a + b) * 0.5; }
        W.prototype.mk = function(a) { return new W(a, this.m * 1.5); };
        function Walk(w) { this.w = w; this.last = null; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.w.mk(a); t += v.m; this.t = t; this.last = v; } return t; };
        var w = new Walk(new W(1, 3.5));
        for (var r = 0; r < 2; r++) { console.log(w.run(2000, 9), Object.keys(w.last).join()); console.log(w.run(2000, -9), JSON.stringify(w.last)); }
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — `Math` replaced by the code that reads it
#[test]
fn number_graph_sees_math_replaced_by_a_store() {
    check_number("numbers_math_store", &format!("{KEEP}{}", r#"
        var real = Math;
        function P(x) { this.x = x; }
        P.prototype.len = function() { return Math.sqrt(this.x * this.x + 0.5); };
        P.prototype.swap = function(m) { Math = m; return this.x; };
        function Walk(p) { this.p = p; this.t = 0; }
        Walk.prototype.run = function(n, m) { var t = 0.5; for (var i = 0; i < n; i++) { t += this.p.len(); if (i == 5) t += this.p.swap(m); this.t = t; } return t; };
        var w = new Walk(new P(1.5));
        console.log(w.run(2000, real), w.t);
        console.log(w.run(2000, { sqrt: function(v) { return 2; } }), w.t);
        Math = real; console.log(w.run(2000, real), w.t);
    "#), 3, 3);
}

// @ref LLP 0024#118-numbers-in-registers — after an exit the loop goes back into the graph
#[test]
fn number_graph_goes_back_into_its_loop_after_an_exit() {
    // A call allocates more than the nursery holds, so the graph leaves at a full nursery and
    // ordinary code hands the loop back at its next header.
    let entered = check_number("numbers_reenter", r#"
        function P(x, y) { this.x = x; this.y = y; }
        P.prototype.step = function(k) { return new P(this.y * k, this.x + 0.5); };
        function Walk(p) { this.p = p; this.t = 0; }
        Walk.prototype.run = function(n) { var t = 0.5, p = this.p; for (var i = 0; i < n; i++) { p = p.step(0.75); t += p.x; this.t = t; } return t; };
        var w = new Walk(new P(1.5, 2.5));
        console.log(w.run(300000), w.t);
        console.log(w.run(300000), w.t);
    "#, 2, 9);
    // A function enters its graph only where it starts, once its loops showed that it is hot, so
    // only the second call can. More than one entry means that the loop went back into the graph.
    assert!(entered > 1, "{entered}");
}

// @ref LLP 0024#118-numbers-in-registers — fields set in an `if` without `else`, around another field
#[test]
fn number_graph_keeps_order_past_an_if_without_else() {
    check_number("numbers_order_if", &format!("{KEEP}{}", r#"
        function W(a, x) { if (a > 0) { this.y = x; } this.x = x * 0.5; if (a <= 0) this.y = x; }
        W.prototype.mk = function(a) { return new W(a, this.x * 1.5); };
        function Walk(w) { this.w = w; this.last = null; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.w.mk(a); t += v.x; this.t = t; this.last = v; } return t; };
        var w = new Walk(new W(1, 3.0));
        for (var r = 0; r < 3; r++) { console.log(w.run(20000, 1), Object.keys(w.last).join()); console.log(w.run(20000, -1), Object.keys(w.last).join(), JSON.stringify(w.last)); }
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a field set only in an `else`
#[test]
fn number_graph_keeps_order_past_an_else() {
    check_number("numbers_order_else", &format!("{KEEP}{}", r#"
        function W(a, x) { this.m = 0; if (a > 0) { this.m = 1; } else { this.x = x; } this.y = x * 0.5; this.x = x; }
        W.prototype.mk = function(a) { return new W(a, this.y * 1.5); };
        function Walk(w) { this.w = w; this.last = null; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.w.mk(a); t += v.y; this.t = t; this.last = v; } return t; };
        var w = new Walk(new W(-1, 3.0));
        for (var r = 0; r < 3; r++) { console.log(w.run(20000, -1), Object.keys(w.last).join()); console.log(w.run(20000, 1), Object.keys(w.last).join(), JSON.stringify(w.last)); }
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a field set first in an `else`, then again
#[test]
fn number_graph_keeps_order_of_a_field_first_set_in_an_else() {
    check_number("numbers_order_else_first", &format!("{KEEP}{}", r#"
        function W(a, b) { var t = 0; if (a > b) { t = 1; } else { this.x = b; } this.y = a + t; this.x = a; this.m = (a + b) * 0.5; }
        W.prototype.mk = function(a) { return new W(a, this.m * 1.5); };
        function Walk(w) { this.w = w; this.last = null; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.w.mk(a); t += v.m; this.t = t; this.last = v; } return t; };
        var w = new Walk(new W(1, 3.5));
        for (var r = 0; r < 2; r++) { console.log(w.run(20000, 9), Object.keys(w.last).join()); console.log(w.run(20000, -9), JSON.stringify(w.last)); }
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a field set inside a conditional expression
#[test]
fn number_graph_keeps_order_past_a_conditional_expression() {
    check_number("numbers_order_ternary", &format!("{KEEP}{}", r#"
        function W(a, b) { var t = a > b ? 1 : (this.x = b); this.y = a + t; this.x = a; this.m = (a + b) * 0.5; }
        W.prototype.mk = function(a) { return new W(a, this.m * 1.5); };
        function Walk(w) { this.w = w; this.last = null; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.w.mk(a); t += v.m; this.t = t; this.last = v; } return t; };
        var w = new Walk(new W(1, 3.5));
        for (var r = 0; r < 2; r++) { console.log(w.run(20000, 9), Object.keys(w.last).join()); console.log(w.run(20000, -9), JSON.stringify(w.last)); }
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — `new D(this)` inside a constructor
#[test]
fn number_graph_passes_this_to_a_nested_new() {
    check_number("numbers_new_this_argument", &format!("{KEEP}{}", r#"
        function D(o, v) { this.o = o; this.v = v; }
        D.prototype.get = function() { return this.v + 0.5; };
        function W(a, b) { this.m = (a + b) * 0.5; this.d = new D(this, a); }
        W.prototype.mk = function(a) { return new W(a, this.m * 1.5); };
        function Walk(w) { this.w = w; this.last = null; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.w.mk(a); t += v.m + v.d.get(); this.t = t; this.last = v; } return t; };
        var w = new Walk(new W(1, 3.5));
        for (var r = 0; r < 3; r++) { console.log(w.run(20000, 9), w.last.d.o === w.last, typeof w.last.d.o); }
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — more classes than a graph takes, the dropped ones a parent
#[test]
fn number_graph_drops_classes_with_their_parents_renumbered() {
    let many: String = (1..=31).map(|k| format!("function A{k}(v) {{ this.v = v; }} A{k}.prototype = {{ m: function() {{ return this.v + {k}; }} }};\n")).collect();
    check_number("numbers_many_classes", &format!("{KEEP}{many}{}", r#"
        function B(v) { this.v = v; }
        B.prototype = { val: function() { return this.v * 1.5; } };
        function C(v, w) { this.v = v; this.w = w; }
        C.prototype = new B(0);
        C.prototype.inc = function(d) { return this.v + this.w + d; };
        function Run(o) { this.o = o; this.s = 0; }
        Run.prototype.go = function(n) { var s = 0.25; for (var i = 0; i < n; i++) { s += this.o.val() + this.o.inc(0.5); this.s = s; } return s; };
        var c = new Run(new C(2.5, 1));
        for (var t = 0; t < 3; t++) console.log(c.go(5000), new A1(1).m(), new A31(1).m());
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a constructor that makes an instance of its own class
#[test]
fn number_graph_leaves_a_recursive_constructor_to_ordinary_code() {
    check_number("numbers_recursive_new", &format!("{KEEP}{}", r#"
        function W(a, x) { this.x = x * 0.5; this.n = a > 1 ? new W(a - 1, x) : null; }
        W.prototype.mk = function(a) { return new W(a, this.x * 1.5); };
        function E(a, x) { this.x = x; this.w = new F(a, x); }
        function F(a, x) { this.x = x + 0.5; this.e = a > 1 ? new E(a - 1, x) : null; }
        E.prototype.mk = function(a) { return new E(a, this.x * 0.5); };
        function Walk(w, e) { this.w = w; this.e = e; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { t += this.w.mk(a).x + this.e.mk(a).x; this.t = t; } return t; };
        var w = new Walk(new W(1, 3.0), new E(1, 2.0));
        for (var r = 0; r < 3; r++) console.log(w.run(2000, 2));
    "#), 1, 0);
    // Compiled, never called: a `new` of the class itself, through a cycle of three, and through a
    // forwarding constructor, none of them behind a branch.
    check_number("numbers_recursive_new_always", &format!("{KEEP}{}", r#"
        function W(a, x) { this.x = x * 0.5; this.n = new W(a - 1, x); }
        W.prototype.mk = function(a) { return new W(a, this.x * 1.5); };
        function P(a, x) { this.x = x; this.q = new Q(a, x); } function Q(a, x) { this.x = x; this.r = new R(a, x); } function R(a, x) { this.x = x; this.p = new P(a, x); }
        P.prototype.mk = function(a) { return new P(a, this.x * 1.5); };
        function Fw() { this.init.apply(this, arguments); } Fw.prototype.init = function(a, x) { this.x = x; this.n = new Fw(a, x); };
        Fw.prototype.mk = function(a) { return new Fw(a, this.x); };
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — constructors that each make two of the next class
#[test]
fn number_graph_inlines_nested_new_only_a_few_levels_deep() {
    let chain: String = (1..20).map(|k| format!("function C{k}(x) {{ this.x = x; this.a = new C{}(x + 1); this.b = new C{}(x + 2.5); }} C{k}.prototype.get = function() {{ return this.x; }};\n", k + 1, k + 1)).collect();
    check_number("numbers_new_chain", &format!("{KEEP}{chain}{}", r#"
        function C20(x) { this.x = x; } C20.prototype.get = function() { return this.x * 0.5; };
        function Walk(c) { this.c = c; this.t = 0; }
        Walk.prototype.run = function(n, x) { var t = 0.5; for (var i = 0; i < n; i++) { t += this.c.make(x).get(); this.t = t; } return t; };
        function Maker() {} Maker.prototype.make = function(x) { return new C16(x); };
        var w = new Walk(new Maker());
        for (var r = 0; r < 3; r++) console.log(w.run(200, 1.5));
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — a nested `new` on a branch that does not run
#[test]
fn number_graph_charges_fuel_only_for_the_new_that_ran() {
    check_number("numbers_branch_new", &format!("{KEEP}{}", r#"
        function D(v) { this.v = v; }
        D.prototype.get = function() { return this.v; };
        function W(a, x) { this.x = x * 0.5; this.d = a > 0 ? new D(x) : null; }
        W.prototype.mk = function(a) { return new W(a, this.x * 1.5); };
        function Walk(w) { this.w = w; this.t = 0; }
        Walk.prototype.run = function(n, a) { var t = 0.5; for (var i = 0; i < n; i++) { var v = this.w.mk(a); t += v.x; this.t = t; } return t; };
        var w = new Walk(new W(1, 3.0));
        for (var r = 0; r < 3; r++) console.log(w.run(2000, -1), w.run(2000, 1));
    "#), 1, 0);
}

// @ref LLP 0024#118-numbers-in-registers — entry checks a class's path once, so typed code must not store to it
#[test]
fn number_graph_leaves_a_store_to_a_constructors_holder_to_ordinary_code() {
    check_number("numbers_store_to_holder", &format!("{KEEP}{}", r#"
        function Lib() { this.P = null; this.k = 0.5; }
        var ns = new Lib();
        ns.P = function(x) { this.x = x; }; ns.P.prototype.get = function() { return this.x * 0.5; };
        function Other(x) { this.x = x + 100; } Other.prototype.get = function() { return this.x * 3.5; };
        var First = ns.P;
        Lib.prototype.run = function(n, f) { var t = 0.5; for (var i = 0; i < n; i++) { var v = new ns.P(i * 0.5); t += v.get(); if (i == 500) this.P = f; } return t; };
        for (var r = 0; r < 20; r++) { ns.P = First; console.log(ns.run(2000, First)); }
        ns.P = First; console.log(ns.run(2000, Other));
        ns.P = First; console.log(ns.run(2000, Other));
    "#), 1, 0);
    // The same with integers, through a method that only makes the store.
    check_number("numbers_store_to_holder_int", &format!("{KEEP}{}", r#"
        function Lib() { this.P = null; this.k = 1; }
        var ns = new Lib();
        ns.P = function(x) { this.x = x; }; ns.P.prototype.get = function() { return this.x + 1; };
        function Other(x) { this.x = x + 100; } Other.prototype.get = function() { return this.x + 7; };
        var First = ns.P;
        Lib.prototype.one = function(i) { return new ns.P(i).get(); };
        Lib.prototype.set = function(f) { this.P = f; return 1; };
        Lib.prototype.run = function(n, f) { var t = 0; for (var i = 0; i < n; i++) { t = t + this.one(i); if (i == 500) this.set(f); } return t; };
        for (var r = 0; r < 20; r++) { ns.P = First; console.log(ns.run(2000, First)); }
        ns.P = First; console.log(ns.run(2000, Other));
        ns.P = First; console.log(ns.run(2000, Other));
    "#), 1, 0);
}
