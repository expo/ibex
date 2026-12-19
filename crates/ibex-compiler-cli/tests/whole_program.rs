//! @ref LLP 0024#33-static-whole-program-aot — exercise default AOT, optional memoization and their exits.
use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Private,
    Fuel,
    NormalFuel(u64),
    Packed,
    Local,
    Output,
    WholeDisabled,
}

fn check(name: &str, source: &str, expected: &str, mode: Mode) -> String {
    run_case(name, source, expected, mode, false)
}

fn check_memo(name: &str, source: &str, expected: &str, mode: Mode) -> String {
    check(name, source, expected, mode);
    run_case(name, source, expected, mode, true)
}

fn run_case(name: &str, source: &str, expected: &str, mode: Mode, memoize: bool) -> String {
    static RUNTIME: std::sync::Once = std::sync::Once::new();
    RUNTIME.call_once(|| {
        if ibex_aot::find_aot_rt_lib().is_none() {
            assert!(Command::new("cargo")
                .args(["build", "--release", "-p", "ibex-aot-rt"])
                .status()
                .unwrap()
                .success());
        }
    });
    let dir = std::env::temp_dir().join(format!("ibex-whole-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let (js, bin, c) = (
        dir.join("input.js"),
        dir.join("program"),
        dir.join("program.c"),
    );
    std::fs::write(&js, source).unwrap();
    let mut compiler = Command::new(env!("CARGO_BIN_EXE_ibex3c"));
    compiler.env_remove("IBEX_AOT_WHOLE").env_remove("IBEX_AOT_MEMO");
    if memoize {
        compiler.env("IBEX_AOT_MEMO", "1");
    }
    if mode == Mode::WholeDisabled {
        compiler.env("IBEX_AOT_WHOLE", "0");
    }
    let built = compiler
        .args(["--script", "--aot", "--ubsan"])
        .arg(&js)
        .arg("-o")
        .arg(&bin)
        .arg("--emit-c")
        .arg(&c)
        .output()
        .expect("run ibex3c");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let emitted = std::fs::read_to_string(&c).expect("emitted C");
    if !memoize || mode == Mode::WholeDisabled {
        for marker in ["#define IBEX_WORD_HISTORY", "#define SPEC_REUSE", "sr_begin(&cx",
            "return lc_entry(vm,fp,", "copies_->tracked=1;", "saved_0="] {
            assert!(!emitted.contains(marker), "unexpected memoization: {marker}");
        }
    }
    if mode == Mode::WholeDisabled {
        assert!(!emitted.contains("static int32_t wh_root_"));
    } else if mode == Mode::Local {
        assert_eq!(emitted.contains("return lc_entry(vm,fp,"), memoize);
    } else if mode == Mode::Packed {
        // The entire eligible call tree is covered by the word kernel.
        assert!(!emitted.contains("static int32_t wh_root_"));
        assert_eq!(emitted.contains("#define IBEX_WORD_HISTORY"), memoize);
        assert!(emitted.contains("#define IBEX_WORD_NEON"));
        assert!(emitted.contains("wp_lookup(&miss"));
    } else {
        assert!(
            emitted.contains("static int32_t wh_root_"),
            "no whole-program entry"
        );
    }
    if mode == Mode::Private {
        assert!(
            emitted.contains("vm->nursery_ptr=mark_;"),
            "no private region"
        );
    }
    let mut normal_fuel = None;
    for (args, stress) in [
        (&["--no-lockdown"][..], "0"),
        (&["--no-lockdown", "--step-fuel", "59"], "0"),
        (&["--no-lockdown"], "1"),
    ] {
        let run = Command::new(&bin)
            .args(args)
            .arg("--print-fuel")
            .env("IBEX_GC_STRESS", stress)
            .env("UBSAN_OPTIONS", "halt_on_error=1")
            .output()
            .expect("run program");
        assert!(
            run.status.success(),
            "{args:?} stress={stress}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        if mode != Mode::Output && stress == "0" {
            // The stepped run uses normal AOT. Compare loops and calls
            // including the ones folded into a view or copied schedule.
            let stderr = String::from_utf8_lossy(&run.stderr);
            let fuel = stderr
                .lines()
                .find_map(|l| l.strip_prefix("fuel_spent="))
                .expect("fuel counter");
            let fuel = fuel.parse::<u64>().unwrap();
            if let Mode::NormalFuel(expected) = mode {
                if args.len() == 1 {
                    assert_eq!(fuel, expected);
                }
            } else {
                assert_eq!(fuel, *normal_fuel.get_or_insert(fuel), "{args:?}");
            }
        }
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            expected,
            "{args:?} stress={stress}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    emitted
}

#[test]
fn repeated_private_lists_preserve_an_escaping_list() {
    check(
        "lists",
        r#"
        function Link(value, next) { this.value = value; this.next = next; }
        function sum() {
            var h = null, s = 0;
            for (var i = 1; i <= 128; i++) h = new Link(i, h);
            while (h !== null) { s += h.value; h = h.next; }
            return s;
        }
        function keep() { return new Link(99, null); }
        var k = keep(), t = 0;
        for (var j = 0; j < 1000; j++) t += sum();
        print(t, k.value);
    "#,
        "8256000 99\n",
        Mode::Private,
    );
}

#[test]
fn changes_to_methods_constructors_and_builtins_are_visible() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixture = root.join("tests/fixtures/typed-world-changes.js");
    let source = std::fs::read_to_string(&fixture).unwrap();
    let expected = std::fs::read_to_string(fixture.with_extension("out")).unwrap();
    check("mutations", &source, &expected, Mode::Output);
}

#[test]
fn nested_loop_grant_covers_calls_after_the_inner_loop() {
    check(
        "nested",
        r#"
        function Box(x) { this.x = x; }
        function inc(x) { return x + 1; }
        function walk(n) {
            var x = 0;
            for (var k = 0; k < n; k++) x = inc(x);
            return inc(x);
        }
        function run() {
            var b = 0;
            for (var j = 0; j < 420; j++) b += new Box(inc(inc(walk(53)))).x;
            return b;
        }
        print(run(), run());
        "#,
        "23520 23520\n",
        Mode::Private,
    );
}

const COLLECTION: &str = r#"
    function Entry(n) { this.n = n; }
    function Shelf() { this.items = new Array(); }
    Shelf.prototype.count = function() { return this.items.length; };
    Shelf.prototype.item = function(i) { return this.items[i]; };
    Shelf.prototype.add = function(x) { this.items.push(x); };
    function make() { return new Shelf(); }
    function run() {
        var shelf = make();
        for (var i = 1; i <= 16; ++i) shelf.add(new Entry(i));
        var s = 0;
        for (var j = 0; j < 300; ++j) s += shelf.sum();
        return s;
    }
"#;

#[test]
fn stable_array_view_preserves_fuel_and_bounds() {
    let code = check(
        "view-read",
        &format!(
            "{COLLECTION}{}",
            r#"
        Shelf.prototype.sum = function() {
            var s = 0;
            for (var i = 0; i <= this.count(); ++i) {
                var cell = this.item(i);
                if (cell !== undefined) s += cell.n;
            }
            return s;
        };
        for (var x = 0; x < 2; ++x) print(run());
    "#
        ),
        "40800\n40800\n",
        Mode::Fuel,
    );
    assert!(code.contains("wh_array(cage,-1,1)"));
    assert!(code.contains("const WhView view=wh_view("));
}

#[test]
fn transitive_growth_through_an_alias_disables_the_view() {
    let code = check(
        "view-grow",
        &format!(
            "{COLLECTION}{}",
            r#"
        function grow(alias) {
            if (alias.count() == 16) alias.add(new Entry(17));
        }
        Shelf.prototype.sum = function() {
            var s = 0;
            for (var i = 0; i < this.count(); ++i) {
                s += this.item(i).n;
                grow(this);
            }
            return s;
        };
        for (var x = 0; x < 2; ++x) print(run());
    "#
        ),
        "45900\n45900\n",
        Mode::Fuel,
    );
    assert!(code.contains("wh_array(cage,-1,1)"));
    assert!(!code.contains("const WhView view=wh_view("));
}

#[test]
fn copies_read_current_values_and_discard_changed_or_oversized_paths() {
    let code = check(
        "copies",
        r#"
        function Cell(n) { this.n = n; }
        function Edge(a,b) { this.a = a; this.b = b; }
        Edge.prototype.move = function () { this.b.n = this.a.n; };
        function Table() { this.rows = new Array(); }
        Table.prototype.size = function() { return this.rows.length; };
        Table.prototype.row = function(i) { return this.rows[i]; };
        Table.prototype.add = function(x) { this.rows.push(x); };
        Table.prototype.applyAll = function () {
            for(var i=0;i<this.size();++i) {
                var next = this.row(i);
                next.move();
            }
        };
        function makeTable() { return new Table(); }
        function run(n) {
            var t=makeTable(), first=new Cell(0), last=first, edge=null, other=new Cell(-1);
            for(var i=0; i<n; i++) {
                var value=new Cell(1);
                var link=new Edge(last,value);
                if(i==0) edge=link;
                t.add(link);
                last=value;
            }
            var sum=0;
            for(var k=1; k<=400; ++k) {
                if(k==201) edge.a=other;
                first.n=k;
                t.applyAll();
                sum+=last.n;
            }
            return sum;
        }
        for(var j=0;j<2;j++) print(run(12), run(130), run(260));
        "#,
        "19900 19900 19900\n19900 19900 19900\n",
        Mode::Fuel,
    );
    assert!(code.contains("wh_record(copies_,"));
    assert!(code.contains("wh_replay(cage,copies_,"));
    assert!(code.contains(",&local_);"));
}

#[test]
fn fixed_point_tracks_writes_through_aliases() {
    let code = check_memo(
        "steady",
        r#"
        function Cell(n) { this.n=n; }
        function Link(a,b) { this.a=a; this.b=b; }
        Link.prototype.update = function() { this.b.n=this.a.n*3+1; };
        function List() { this.rows=new Array(); }
        List.prototype.size=function() { return this.rows.length; };
        List.prototype.get=function(i) { return this.rows[i]; };
        List.prototype.add=function(x) { this.rows.push(x); };
        List.prototype.update=function(){
            for(var i=0; i<this.size(); i++) {
                var row=this.get(i);
                row.update();
            }
        };
        function make() { return new List(); }
        function run() {
            var rows=make(), a=new Cell(2), b=new Cell(0);
            for(var i=0; i<10; i++) rows.add(new Link(a,b));
            var sum=0;
            for(var j=0; j<2000; j++) {
                if(j==1000) a.n=3;
                rows.update();
                sum+=b.n;
            }
            return sum;
        }
        for(var q=0;q<2;q++) print(run());
        "#,
        &"17000\n".repeat(2),
        Mode::Fuel,
    );
    assert!(code.contains("copies_->tracked=1;"));
}

#[test]
fn suffix_preserves_string_encodings_and_decimal_boundaries() {
    let code = check(
        "labels",
        r#"
        function label(n) { return "é-" + n; }
        function wide(n) { return "🎵-" + n; }
        function simple(n) { return "k" + n; }
        function run() {
            var s=0;
            for(var i=0;i<2000;i++) s+=label(i).length;
            return s;
        }
        for(var q=0;q<2;q++) print(run(), label(-12), label(0), label(9), label(10), label(99), label(100), label(999), label(1000), label(9999), label(10000), wide(42), simple(42));
        "#,
        &"10890 é--12 é-0 é-9 é-10 é-99 é-100 é-999 é-1000 é-9999 é-10000 🎵-42 k42\n".repeat(2),
        Mode::Fuel,
    );
    assert!(code.contains("wh_suffix(cage,s"));
}

#[test]
fn same_receiver_getters_respect_mutation_through_an_alias() {
    let code = check_memo(
        "read",
        r#"
        function Pair(l,r,flag){this.l=l; this.r=r; this.flag=flag;}
        function Cell(x){this.x=x;}
        Pair.prototype.pick=function(){return this.flag ? this.l : this.r;};
        Pair.prototype.flip=function(){this.flag=!this.flag;};
        function repeat(p) {var a=p.pick();a.x=9;return a.x+p.pick().x;}
        function cross(p,alias) {var a=p.pick();alias.flip();return a.x+p.pick().x;}
        function run(){
            var p=new Pair(new Cell(3),new Cell(6),true);
            return repeat(p)*100+cross(p,p);
        }
        for(var i=0;i<12;i++) print(run());
        "#,
        &"1815\n".repeat(12),
        Mode::Fuel,
    );
    assert!(code.contains("saved_0="));
}

#[test]
fn work_stack_preserves_order_on_spare_and_full_backing() {
    let code = check(
        "stack",
        r#"
        function Item(v) { this.v=v; }
        function Bag() { this.x=new Array(); }
        Bag.prototype.add=function(v) { this.x.push(v); };
        Bag.prototype.take=function() { return this.x.pop(); };
        Bag.prototype.count=function() { return this.x.length; };
        function drain(b, item) {
            var n=0;
            b.add(item);
            while(b.count()>0) {
                var top=b.take();
                n=n*10+top.v;
            }
            return n;
        }
        function first(item) {
            var b=new Bag();
            b.add(item);
            while(b.count()>0) {
                var top=b.take();
                return top.v;
            }
            return 0;
        }
        function run(size) {
            var b=new Bag();
            for(var i=1;i<=size;i++) b.add(new Item(i));
            return drain(b,new Item(7))+b.count();
        }
        for(var i=0;i<2;i++) print(run(0),run(2),run(4),first(new Item(8)));
        "#,
        &"7 721 74321 8\n".repeat(2),
        Mode::Fuel,
    );
    assert!(code.contains("wh_balanced(cage,WH_GET("));
    assert!(code.contains("fuel>132u)){fuel-=4u;"));
}

#[test]
fn native_stack_charges_only_the_backedge() {
    let code = check(
        "array",
        r#"
        function Item(v) { this.v=v; }
        function drain(b, item) {
            var n=0;
            b.push(item);
            while(b.length>0) {
                var top=b.pop();
                n=n*10+top.v;
            }
            return n;
        }
        function run(size) {
            var b=new Array();
            for(var i=1;i<=size;i++) b.push(new Item(i));
            return drain(b,new Item(7))+b.length;
        }
        for(var i=0;i<12;i++) print(run(0),run(2),run(4));
        "#,
        &"7 721 74321\n".repeat(12),
        Mode::Fuel,
    );
    assert!(code.contains("wh_balanced(cage,s"));
    assert!(code.contains("goto forwarded_"));
}

#[test]
fn certified_calls_commit_once_or_retry_after_overflow_and_refill() {
    // Both workers alias the same engine. The second input overflows after
    // writes to the list and backing array, and after at least one refill.
    // The typed tier may grow with the ordinary code, so a tiny module gets no graph.
    let pad = "o.a = o.b + o.c; o.d = o.a + o.b; o.e = o.d + o.c; o.f = o.e + o.a;";
    let pad: String = (0..8).map(|i| format!("function pad{i}(o) {{ {pad} }}\n")).collect();
    let source = pad + r#"
        function Engine() {
            this.count = 0;
            this.head = null;
            this.cur = null;
        }
        Engine.prototype.run = function () {
            for (var j = 0; j < 20000; j++) { this.cur = this.head; }
            this.cur = this.head;
            while (this.cur != null) {
                if (this.cur.isSkip()) {
                    this.cur = this.cur.link;
                } else {
                    this.cur = this.cur.step();
                }
            }
        };
        function Node(link, state, worker) {
            this.link = link;
            this.state = state;
            this.worker = worker;
            this.buf = new Array(4);
        }
        Node.prototype.isSkip = function () {
            return (this.state & 4) != 0 || this.state == 2;
        };
        Node.prototype.step = function () {
            this.state = this.state | 4;
            return this.worker.work(this);
        };
        function WorkerA(eng, v) { this.eng = eng; this.v = v; }
        WorkerA.prototype.work = function (node) {
            for (var i = 0; i < 4; i++) {
                this.v++;
                node.buf[i] = this.v;
            }
            this.eng.count++; return node.link;
        };
        function WorkerB(eng, v) { this.eng = eng; this.v = v; }
        WorkerB.prototype.work = function (node) {
            this.v = (this.v >> 1) ^ 3;
            this.eng.count++; return node.link;
        };
        function run(start) {
            var e = new Engine();
            var b = new Node(null, 1, new WorkerB(e, 10));
            var a = new Node(b, 1, new WorkerA(e, 1));
            e.head = a;
            e.count = start;
            e.run();
            return e.count + a.buf[3] + b.state;
        }
        new Engine(); var init = new Array(); init.push(0);
        for (var i = 0; i < 5; i++) print(run(0), run(268435455));
    "#;
    let expected = "12 268435467\n".repeat(5);
    let code = check("graph", &source, &expected, Mode::Fuel);
    assert!(code.contains("NgResult ng_run("));
    assert!(code.contains("ng_call(wh_vm,wh_fp,"));

    // Invalidate a method on just one arm of the polymorphic call.
    let change = r#"
        var calls = 0;
        var before = WorkerB.prototype.work;
        Object.defineProperty(WorkerB.prototype, "work", {
            configurable: true, get: function () { calls++; return before; }
        });
        print(run(0), calls);
    "#;
    let code = check(
        "graph-getter",
        &format!("{source}{change}"),
        &format!("{expected}12 1\n"),
        Mode::Fuel,
    );
    assert!(code.contains("NgResult ng_run("));
}

#[test]
fn integer_closure_updates_keep_only_the_final_store() {
    let code = check(
        "cell",
        r#"
        var update = (function() {
            var state = 17;
            return function () {
                state = (state + 123456789) | 0;
                state = (state ^ 1324567890) | 0;
                state = ((state + 93) ^ (state << 2)) | 0;
                state = ((state ^ 72) + (state >>> 13)) | 0;
                return state;
            };
        })();
        function run(n) {
            var last;
            for (var i = 0; i < n; ++i) last = update();
            return last;
        }
        print(update(), run(50), run(5000), update());
        "#,
        "1863186845 2144360648 777739432 -1772443289\n",
        Mode::Fuel,
    );
    assert!(code.contains("=carried_;"));
}

#[test]
fn closure_updates_are_visible_at_calls() {
    check(
        "cell-reader",
        r#"
        var read;
        var change = (function() {
            var n = 0;
            read = function () { return n; };
            return function (x) {
                n = (x + 123456789) | 0;
                n = n ^ 19;
                var seen = read();
                n = (n + 72) | 0;
                return seen;
            };
        })();
        print(change(22), read());
        "#,
        "123456824 123456896\n",
        Mode::Fuel,
    );
}

#[test]
fn forwarded_constructor_charges_the_wrapper_and_initializer() {
    // Interpreter cost includes both calls. Stepping through apply has
    // separate pause accounting, so only check output in that mode.
    let code = check(
        "forwarded",
        r#"
        function make() { return function() { this.initialize.apply(this, arguments); }; }
        var Point = make();
        Point.prototype = {
            initialize: function(x,y,z) { this.x = x; this.y = y; this.z = z; },
            scale: function(k) { return new Point(this.x*k, this.y*k, this.z*k); }
        };
        function run(p) {
            var total=0;
            for(var i=0;i<200;i++) total+=p.scale(i).x;
            return total;
        }
        print(run(new Point(2,3,4)));
        "#,
        "39800\n",
        Mode::NormalFuel(805),
    );
    assert!(code.contains("fuel-=2u;{WhS"));
}

#[test]
fn recursive_results_track_aliases_values_and_getters() {
    let source = r#"
        var observed = 0;
        function walk(tree, n, x) {
            var leaf = tree.values[0];
            if (n <= 0) return leaf.value * x + (leaf === tree.alias ? 1 : 0);
            return walk(tree, n - 1, x + 1) + tree.bias;
        }
        function sum(tree) {
            if (tree.verbose) print(tree);
            var total = 0;
            for (var j = 0; j < 20; ++j) total += walk(tree, 5, j);
            observed = total;
            return total;
        }
        function run() {
            var leaf = {value: 2}, t = { values: [leaf], alias: leaf, bias: 1 };
            print(sum(t), sum(t), sum(t));
            t.alias = {value: 2};
            print(sum(t), sum(t), sum(t));
            leaf.value = 7;
            print(sum(t), sum(t), sum(t));
            var hits = 0;
            Object.defineProperty(leaf, "value", {get: function() { hits++; return 3; }});
            print(sum(t), hits, observed);
        }
        run();
        "#;
    let expected = "700 700 700\n680 680 680\n2130 2130 2130\n970 20 970\n";
    let code = check_memo("tree", source, expected, Mode::Fuel);
    run_case("tree-disabled", source, expected, Mode::WholeDisabled, true);
    assert!(code.contains("sr_begin(&cx"));
}

#[test]
fn recursive_global_writes_are_never_reused() {
    let code = check_memo(
        "liveWrite",
        r#"
        var ticks = 0;
        function advance(depth) {
            if (depth <= 0) { ticks += 1; return 2; }
            return advance(depth - 1) + 1;
        }
        function work() {
            if (ticks < 0) print(ticks);
            var sum = 0;
            for (var i = 0; i < 10; ++i) sum += advance(i);
            return sum;
        }
        function id(x) { return x+1; }
        print(id(0), work(), work(), work(), ticks);
        "#,
        "1 65 65 65 30\n",
        Mode::Fuel,
    );
    assert!(!code.contains("sr_begin(&cx"));
}

#[test]
fn packed_calls_recheck_scalars_and_array_contents() {
    check_memo(
        "packed",
        r#"
        function mix(i,f,other,j,carry,n) {
            var a=this.values, b=other.values;
            var lo=f&16383, hi=f>>14;
            while (--n>=0) {
                var x=a[i]&16383, y=a[i++]>>14;
                var mid=hi*x+y*lo;
                var t=lo*x+((mid&16383)<<14)+b[j]+carry;
                carry=(t>>28)+(mid>>14)+hi*y;
                b[j++]=t&268435455;
            }
            return carry;
        }
        function sum(o,out) {
            var a=o.values, b=out.values;
            for (var i=0; i<o.size; ++i) {
                b[i+o.width]=o.mix(0,a[i],out,i,0,o.width);
            }
            return i;
        }
        function run() {
            var o={values:[13,21,34,55], width:4, size:4, mix:mix};
            var result={values:null}, total=0;
            for (var pass=0;pass<70;++pass) {
                var a=new Array(8);
                for (var j=7;j>=0;--j) a[j]=0;
                if(pass===31) o.values[2]=89;
                if(pass===44) o.size=3;
                if(pass===51) a[1]=7;
                if(pass===52) delete a[1];
                if(pass===53) a[1]=1.25;
                if(pass===54) a[1]=-1;
                result.values=a;
                total+=sum(o,result)+a[1]+a[2]+a[4];
            }
            print(total);
        }
        run();
        "#,
        "663153\n",
        Mode::Packed,
    );
}

#[test]
fn local_callbacks_recheck_arguments_fields_and_getters() {
    check_memo(
        "local_cases",
        r#"
        var config = { offset: 2 }, hits = 0;
        function twice(fn, n) { return fn(n) + fn(n + 1); }
        function compute(n) {
            var total = 0;
            var callback = function (x) { total += x + config.offset; return total; };
            return twice(callback, n) + twice(callback, n + 1);
        }
        var warm = [];
        warm.push(0);
        print(compute(3), compute(3), compute(3), compute(4), compute(4), compute(4));
        config.offset = 5;
        print(compute(4), compute(4));
        Object.defineProperty(config, "offset", {get: function() { hits++; return hits; }});
        print(compute(4), compute(4), hits);
        "#,
        "57 57 57 67 67 67\n97 97\n67 107 8\n",
        Mode::Local,
    );
}

#[test]
fn local_records_recheck_inherited_setters() {
    check_memo(
        "local_construct",
        r#"
        var actions = 0;
        function Item(x) { this.x = x; }
        function build(fn, x) {
            var items = new Array(1);
            items[0] = new Item(fn(x));
            return items;
        }
        function read(a) { return a[0] instanceof Item ? a[0].x : 0; }
        function price(n) {
            return read(build(function(x) { return x + 7; }, n));
        }
        print(price(5), price(5), price(5));
        Object.defineProperty(Item.prototype,"x",{set:function(x){actions += x;},get:function(){return 27;}});
        print(price(5), price(5), actions);
        "#,
        "12 12 12\n27 27 24\n",
        Mode::Local,
    );
}

#[test]
fn local_callbacks_cannot_publish_mutations() {
    check_memo(
        "local_impure",
        r#"
        var state = { count: 0 };
        function evalOne(fn, n) { return fn(n); }
        function run(n) {
            var callback = function (x) { state.count += x; return state.count; };
            return evalOne(callback, n) + evalOne(callback, n + 1);
        }
        var warm = [];
        warm.push(0);
        print(run(3), run(3), run(3), state.count);
        "#,
        "10 24 38 21\n",
        Mode::Local,
    );
}

#[test]
fn local_four_argument_calls_recheck_has_instance() {
    check_memo(
        "local_instance",
        r#"
        var checks = 0;
        function Box(value) { this.value = value; }
        function make(fn, n) { return new Box(fn(n, 2, 3, 4)); }
        function pick(b) { return b instanceof Box ? b.value : 0; }
        function value(n) {
            var offset = n + 1;
            return pick(make(function(a,b,c,d) { return offset + a + b * c + d; }, n));
        }
        var warm = [];
        warm.push(0);
        Box.prototype.label = 5;
        print(value(3), value(3), value(3));
        Object.defineProperty(Box, Symbol.hasInstance, { value: function(x) { checks++; return false; } });
        print(value(3), value(3), checks);
        "#,
        "17 17 17\n0 0 2\n",
        Mode::Local,
    );
}

#[test]
fn whole_program_keeps_the_affine_array_entry() {
    let source = r#"
        function make(n) {
            function scale(x, y, k) {
                for (var i = 0; i < n; ++i) x[i] += k * y[i];
            }
            return scale;
        }
        var scale = make(3);
        var xs = [1.5, 2.5, 3.5];
        scale(xs, xs, 2);
        print(xs[2]);
    "#;
    let ibc = ibex_compile::compile_source(source, &ibex_compile::CompileOptions {
        is_script: true,
        ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module_with_options(&ibc, &ibex_aot::EmitOptions {
        whole: true,
        ..Default::default()
    }).unwrap();
    let (before, _) = code.split_once("/* unit-stride affine array loop */").unwrap();
    let (id, _) = before.rsplit_once("ibex_aot_fn_").unwrap().1.split_once('(').unwrap();
    assert!(id.parse::<u32>().is_ok());
    assert!(!code.contains(&format!("static int32_t wh_root_{id}(")));
}

#[test]
fn repeated_implicit_coercions_observe_the_previous_capture_write() {
    check(
        "coercion",
        r#"
        function count() {
            var calls = 0;
            var obj = { valueOf: function() { calls++; return 0x100; } };
            var value = (obj << 28) | (obj >>> 4);
            print(value, calls);
        }
        count();
        "#,
        "16 2\n",
        Mode::Output,
    );
}

#[test]
fn a_callee_that_may_be_missing_is_checked_before_the_call() {
    check(
        "missing",
        r#"
        function A() {}
        function B() {}
        A.prototype.go = function () { return "a"; };
        function call(o) { return o.go(o); }
        // `!==` sets the high bit of the typeof tag.
        function guarded(o) { var g = o.go; return typeof g !== "function" ? "none" : g(o); }
        function result(f, o) { try { return f(o); } catch (e) { return e.name; } }
        var out = [];
        for (var i = 0; i < 6; i++) {
            var o = i % 2 ? new B() : new A();
            out.push(result(call, o), result(guarded, o));
        }
        print(out.join());
        "#,
        "a,a,TypeError,none,a,a,TypeError,none,a,a,TypeError,none\n",
        Mode::Output,
    );
}

#[test]
fn an_entry_compiled_for_a_class_declines_objects_made_once() {
    check(
        "made-once",
        r#"
        function P(x) { this.x = x; }
        P.prototype.sum = function (n) { var s = 0; for (var i = 0; i < n; i++) s += this.x; return s; };
        var one = new P(3), two = new P(-1);
        function sum(p) { return p.sum(4); }
        function caught(p) { try { return p.sum(4); } catch (e) { return e.name; } }
        var out = [];
        for (var i = 0; i < 3; i++) out.push(sum(new P(1)), caught(one), caught(two));
        print(out.join());
        "#,
        "4,12,-4,4,12,-4,4,12,-4\n",
        Mode::Output,
    );
}

#[test]
fn narrower_typed_facts_that_fail_to_type_keep_the_previous_ones() {
    check(
        "typed-facts",
        r#"
        function C0() {}
        C0.prototype.x = 4;
        C0.prototype.add = function (n) { return n; };
        function C1(b) { this.z = b; this.y = b; }
        C1.prototype.go = function (o) { return o.add(o.x); };
        function f(list) {
            var s = 0, acc = new C1(2);
            for (var i = 0; i < list.length; i++) { var it = list[i]; s += it.go(acc); acc.y = it.z; }
            return s;
        }
        function g(list) { try { return f(list); } catch (e) { return e.name; } }
        print(g([new C1(1)]), g([]), new C1(1).go(new C0()));
        "#,
        "TypeError 0 4\n",
        Mode::Output,
    );
}

#[test]
fn a_typeof_guard_around_a_definition_keeps_its_functions_known() {
    check(
        "typeof-guard",
        r#"
        if (typeof P == "undefined") {
            var P = function (x) { this.x = x; };
            P.prototype.sum = function (n) { var s = 0; for (var i = 0; i < n; i++) s += this.x; return s; };
        }
        if (typeof P == "undefined") { P = null; }
        function run(n) { var s = 0; for (var i = 0; i < n; i++) { var p = new P(i); s += p.sum(3); } return s; }
        print(run(10), run(20));
        "#,
        "135 570\n",
        Mode::Output,
    );
}
