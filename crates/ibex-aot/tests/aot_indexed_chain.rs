//! @ref LLP 0004#bounded-prototype-method-chains-2026-12-12 — a later
//! accessor must see each indexed mutation exactly once, including aliases.
use ibex_aot::{CompileAotOptions, emit_c_module};
use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};
use std::process::Command;
use std::sync::{Arc, Mutex};

#[test]
fn indexed_chain_replays_once_after_a_getter_miss() {
    let source = r#"
        function Counter(a) { this.a=a; this.k=0; }
        Counter.prototype.advance=function(index) {
            var a=this.a;
            a[index]=a[index]+1;
            a[index]=a[index]+2;
            this.k++;
            return this.value();
        };
        Counter.prototype.value=function(){return this.k;};
        function exercise(c) {
            var sum=0;
            for(var i=0;i<60;i++) sum+=c.advance(0);
            print(c.a[0],c.k,sum);
        }
        function check(a) {
            var c=new Counter(a);
            exercise(c);
            var calls=0;
            Object.defineProperty(c,"value",{get:function(){
                calls++;
                return function(){return this.a[0];};
            }});
            exercise(c);
            print(calls);
        }
        check([0.25,1.5]);
        check([0,1.5]);
        var sparse=[0,1];
        delete sparse[0];
        check(sparse);
        check([0,"x"]);
        var counter=new Counter([0,1.5]);
        exercise(counter);
        var reads=0, writes=0, value=0;
        Object.defineProperty(counter,"k",{
            get:function(){ reads++; return value; },
            set:function(n){ writes++; value=n; }
        });
        exercise(counter);
        print(reads,writes,value);
        var frozen=new Counter([0,1.5]);
        Object.freeze(frozen);
        try { exercise(frozen); } catch (e) { print(frozen.a[0],frozen.k); }
    "#;
    check_program(
        source,
        &[
            "if(!mc_get_index(cage,",
            "if(!mc_put_index(vm,cage,t,",
            "if (mc_try(",
            "mc_write(t,slot",
            "=mc_slot(vm,cage,t,&ics[",
        ],
    );
}

#[test]
fn region_rechecks_polymorphic_edges_and_replays_only_the_failed_iteration() {
    check_program(
        r#"
        var bonus=2;
        function Driver() { this.head=null; this.current=null; this.total=0; }
        function Node(d,next,op) { this.d=d; this.next=next; this.op=op; }
        function A() {}
        function B() {}
        A.prototype.cost=function(){return bonus;};
        B.prototype.cost=function(){return 3;};
        Node.prototype.advance=function(){
            this.d.total++;
            this.d.total=this.d.total+this.op.cost();
            return this.next;
        };
        Driver.prototype.run=function(){
            this.current=this.head;
            while(this.current!=null) {
                this.current=this.current.advance();
            }
        };
        var d=new Driver(),a=new A(),b=new B(),hits=0;
        var last=new Node(d,null,b);
        d.head=last;
        for(var i=0;i<80;i++)d.head=new Node(d,d.head,i%2?a:b);
        function check(){d.run();print(d.total,hits);}
        check();check();check();
        bonus=5;check();
        A.prototype.cost=function(){return 9;};
        check();
        Object.defineProperty(last,"next",{get:function(){hits++;return null;}});
        check();
        Object.defineProperty(b,"cost",{get:function(){hits++;return function(){return 8;};}});
        check();
    "#,
        &["mr_loop_", "mc_bind(vm,", "mc_bound(cage,", "mr_global(vm,"],
    );
}

#[test]
fn region_owner_alias_needs_identity_and_writable_fields() {
    check_program(
        r#"
        function Owner() { this.head=null; this.cursor=null; this.total=0; }
        function Link(owner,next) { this.owner=owner; this.next=next; }
        Owner.prototype.count=function() {
            if(this.cursor!=null) this.total++;
            else this.total=this.total+3;
        };
        Link.prototype.step=function() {
            this.owner.count();
            return this.next;
        };
        Owner.prototype.walk=function() {
            this.cursor=this.head;
            while(this.cursor!=null) {
                this.cursor=this.cursor.step();
            }
        };
        var first=new Owner(), second=new Owner(), end=new Link(first,null);
        first.head=end;
        for(var i=0;i<60;i++)first.head=new Link(first,first.head);
        function check(){first.walk();print(first.total,second.total);}
        check();check();check();
        end.owner=second;
        check();
        end.owner=first;
        var count=Owner.prototype.count;
        function substitute(){this.total+=5;} Owner.prototype.count=substitute;
        check();
        Owner.prototype.count=count;
        check();
        var reads=0,writes=0,n=0;
        Object.defineProperty(first,"total",{
            get:function(){reads++;return n;},
            set:function(v){writes++;n=v;}
        });
        check();
        print(reads,writes,n);
    "#,
        &["mr_loop_", "owner.slot[", "tv!=owner->object", "owner.permitted|="],
    );
}

#[test]
fn region_checks_predicted_constants_and_slots_at_entry() {
    check_program(
        r#"
        var LIMIT=3, FLAG=LIMIT|4;
        function Driver() { this.head=null; this.current=null; this.total=0; }
        function W(v) { this.v=v; }
        function Node(d,next,w) { this.d=d; this.next=next; this.w=w; }
        Node.prototype.advance=function(){
            if(this.w.v>LIMIT) this.d.total=this.d.total+(this.w.v&FLAG);
            else this.d.total++;
            return this.next;
        };
        Driver.prototype.run=function(){
            this.current=this.head;
            while(this.current!=null) {
                this.current=this.current.advance();
            }
        };
        var d=new Driver(), last=new Node(d,null,new W(9));
        d.head=last;
        for(var i=0;i<80;i++)d.head=new Node(d,d.head,new W(i));
        function check(){d.run();print(d.total);}
        check();check();
        globalThis.LIMIT=50;check();
        last.w={pad:1,v:100};check();
        globalThis.LIMIT=3;check();
    "#,
        &["mr_loop_", "mr_get_c(cage,", "if(globals[", "owner.ps["],
    );
}

// @ref LLP 0024#11-typed-tier-2026-12-12 — every way out of typed code ends in the interpreter
#[test]
fn typed_methods_deopt_to_the_interpreter_at_the_failing_instruction() {
    // One run per exit: a double and a string where an integer was, an instance with another
    // shape, a throw and an integer overflow inside a callee, and a replaced method.
    check_typed(
        r#"var LIMIT = 7;
function Node(next, v) { this.next = next; this.v = v; this.hits = 0; }
Node.prototype.bump = function (by) { this.hits = this.hits + by; return this.v; };
Node.prototype.check = function () { if (this.v == LIMIT) throw "limit " + this.hits; return this.next; };
function List() { this.head = null; this.sum = 0; this.steps = 0; }
List.prototype.push = function (v) { this.head = new Node(this.head, v); };
List.prototype.walk = function (by) {
  var n = this.head;
  while (n != null) {
    this.sum = this.sum + n.bump(by);
    this.steps = this.steps + 1;
    n = n.check();
  }
  return this.sum;
};
function run(tag, list, by) {
  var out;
  list.sum = 0;
  try { out = list.walk(by); } catch (e) { out = "caught " + e; }
  console.log(tag, out, list.sum, list.steps, list.head.hits);
}
var a = new List();
for (var i = 0; i < 5; i++) a.push(i);
run("plain", a, 1);
run("again", a, 2);
a.head.next.v = 1.5;              // a double where an integer was
run("double", a, 1);
a.head.next.v = "s";              // string concatenation
run("string", a, 1);
a.head.next.v = 1;
a.head.next.next.extra = 1;       // an instance with another shape
run("shape", a, 1);
a.head.v = LIMIT;                 // the callee throws
run("throw", a, 1);
a.head.v = 4;
a.head.hits = 268435455;          // small-integer overflow in the callee
run("overflow", a, 1);
a.head.hits = 0;
var proto = Node.prototype;
proto.bump = function (by) { this.hits = this.hits + 10 * by; return this.v + 100; };
run("rebound", a, 1);
var b = new List();
for (var j = 0; j < 400; j++) b.push(j & 3);
run("long", b, 1);
"#,
        &["goto D7;", "ty_frame(vm,fp+1,"],
    );
}

// @ref LLP 0024#112-classes-and-allocation — allocation, added fields, prototype defaults
#[test]
fn typed_methods_allocate_and_add_fields_through_learned_transitions() {
    // Nodes get `left` and `right` after construction (prototype default null); keys mix fractions
    // and small integers, and a string key deopts at the comparison.
    check_typed(
        r#"function Tree() {}
Tree.prototype.root = null;
Tree.prototype.add = function (key) {
  var n = this.root;
  if (n === null) { this.root = new Tree.Node(key); return 1; }
  while (true) {
    if (key < n.key) {
      if (n.left === null) { n.left = new Tree.Node(key); return 1; }
      n = n.left;
    } else if (key > n.key) {
      if (n.right === null) { n.right = new Tree.Node(key); return 1; }
      n = n.right;
    } else return 0;
  }
};
Tree.Node = function (key) { this.key = key; this.count = 0; };
Tree.Node.prototype.left = null;
Tree.Node.prototype.right = null;
function keys(n, out) { if (n) { keys(n.left, out); out.push(n.key); keys(n.right, out); } return out; }
var t = new Tree(), seed = 5, added = 0;
for (var i = 0; i < 3000; i++) { seed = (seed * 69069 + 1) & 0xfffffff; added += t.add(i % 7 ? seed / 0x10000000 : i % 13); }
t.add(0.5); t.add(-1.25); t.add(7);
added += t.add("s");                     // a string key deopts at the comparison
added += t.add(0.123456);
var k = keys(t.root, []);
var sorted = true;
for (var j = 1; j < k.length; j++) if (!(k[j - 1] < k[j])) sorted = false;
console.log(added, k.length, sorted, k[0], k[k.length - 1]);
"#,
        &["ty_new(vm,cage,", "ty_add(vm,r", "ty_pd[", "ty_lt(cage,"],
    );
}

// @ref LLP 0004#budget-refill-and-backing-storage — a declined refill must
// resume before construction, with exactly the original operands.
#[test]
fn typed_allocation_crosses_fuel_slices() {
    check_typed(
        r#"
        function Link(value, next) { this.value = value; this.next = next; }
        Link.prototype.read = function() { return this.value; };
        function prepend(x, tail) { return new Link(x, tail); }
        function grow(count) {
            var head = null;
            while (count > 0) {
                head = prepend(count, head);
                count--;
            }
            return head;
        }
        var p = grow(12000), sum = 0;
        while (p !== null) { sum += p.read(); p = p.next; }
        print(sum);
        "#,
        &["ibex_aot_refill_fuel(vm,budget,1u);if(nb_)budget=nb_;", "ty_new(vm,cage,"],
    );
}

// @ref LLP 0024#11-typed-tier-2026-12-12 — global functions, variables, typeof, instanceof
#[test]
fn typed_plain_functions_call_each_other_and_read_globals() {
    // Recursion through global functions, a global counter, typeof and instanceof against a class
    // and against a builtin; an array element reaches the generic instanceof path. The last run
    // replaces a callee, which the root's witness check has to see.
    check_typed(
        r#"function Pair(car, cdr) { this.car = car; this.cdr = cdr; }
Pair.prototype.toString = function () { return "(" + this.car + " . " + this.cdr + ")"; };
var Vec = Array;
var steps = 0;
function isNum(x) { return typeof x === "number"; }
function same(a, b) { return a === b || (a instanceof Vec && b instanceof Vec); }
function assq(k, al) {
  while (al !== null) { steps++; if (same(al.car.car, k)) return al.car; al = al.cdr; }
  return false;
}
function count(term, env) {
  var n = 0;
  while (term !== null) {
    var x = term.car;
    if (x instanceof Pair) n += count(x, env);
    else if (isNum(x)) n += x;
    else { var hit = assq(x, env); n += hit === false ? 0 : hit.cdr; }
    term = term.cdr;
  }
  return n;
}
var env = new Pair(new Pair("a", 1), new Pair(new Pair("b", 2), new Pair(new Pair("c" + "", 3), null)));
var t = null;
for (var i = 0; i < 400; i++) t = new Pair(i % 3 ? ["a", "b", "c"][i % 3] : new Pair(i, new Pair("c", null)), t);
var junk;                                    // a minor collection moves everything out of the
for (var z = 0; z < 300000; z++) junk = {z: z};  // nursery, so entries take the witness check
var total = 0;
for (var r = 0; r < 50; r++) total += count(t, env);
t = new Pair([1], t);                        // an array element: instanceof Vec on the generic path
total += count(t, env);
console.log(total, steps);
var real = assq;                             // replaced behind the tier's back: entry must notice
globalThis["as" + "sq"] = function (k, al) { steps += 1000; return real(k, al); };
total += count(t, env);
console.log(total, steps);
"#,
        &["ty_inst(vm,cage,", "ty_inst_dyn(vm,cage,", "ty_gc[", "STAG_BOXED_DOUBLE||sv_is_fraction", "ty_fast(vm,fp,ty_dep_", "TY_FASTCC TyRet tg_"],
    );
}

#[test]
fn typed_batched_fuel_exact_header_and_old_barrier_parity() {
    // Acyclic call DAG uses batched fuel (verified under --step-fuel 7/31), exact 64-bit header
    // rejects frozen objects cleanly, and old-to-young stores trigger the generational barrier.
    check_typed(
        r#"function Leaf(v) { this.v = v; this.ref = null; }
Leaf.prototype.step = function (x) { this.v = this.v + x; return this.v; };
function Driver(leaf) { this.leaf = leaf; this.acc = 0; this.saved = null; }
Driver.prototype.run = function (n, extra) {
  var i = 0;
  while (i < n) {
    this.acc = this.acc + this.leaf.step(1);
    this.saved = extra;
    this.leaf.ref = extra;
    i = i + 1;
  }
  return this.acc;
};
var l = new Leaf(0), d = new Driver(l);
var junk = [];
for (var k = 0; k < 200000; k++) junk.push({ k: k });
junk = null;
var fresh = { tag: 42 };
console.log(d.run(40, fresh), d.saved.tag, l.ref.tag);
Object.freeze(l);
var ok = true;
try { d.run(2, fresh); } catch (e) { ok = false; }
console.log(ok, l.v, d.acc);
"#,
        &["ibex_aot_refill_fuel(vm,", "IBEX_ALWAYS_INLINE TyRet ty_", "if(r"],
    );
}

#[test]
fn typed_closures_cells_varargs_and_array_ctor_parity() {
    // Exercises closures with upvalue cells, dynamic closure calls with >3 args, unescaped
    // varargs (including pause/resume materialization via ibex_aot_ty_fix_varargs), new Array(n),
    // and Mul -0 / overflow deopts under --step-fuel 7/31.
    check_typed(
        r#"function Pair(car, cdr) { this.car = car; this.cdr = cdr; }
Pair.prototype.getCar = function () { return this.car; };
function makeList() {
  var res = null;
  var args = arguments;
  for (var i = args.length - 1; i >= 0; i--) {
    res = new Pair(args[i], res);
  }
  return res;
}
function makeVec(n, fill) {
  var a = new Array(n);
  for (var i = 0; i < a.length; i++) a[i] = fill;
  return a;
}
function makeEngine(base) {
  var acc = base;
  var vec = makeVec(8, 0);
  function combine(a, b, c, d, e, f) {
    var m = a * b;
    acc = acc + m + c + d + e + f;
    return acc;
  }
  function run(n) {
    var lst = null;
    for (var i = 0; i < n; i++) {
      var step = function (k) {
        vec[k & 7] = combine(k, 2, 1, 1, 1, 1);
        return vec[k & 7];
      };
      var v = step(i);
      lst = makeList(v, i, lst);
    }
    var sum = 0, p = lst;
    while (p instanceof Pair) {
      sum = sum + p.car;
      p = p.cdr;
      if (p instanceof Pair) p = p.cdr;
      if (p instanceof Pair) p = p.car;
    }
    var negZero = combine(0, -1, 0, 0, 0, 0);
    return acc + vec[3] + sum + negZero;
  }
  return run;
}
function mulNegZero(a, b) {
  var r = 0;
  for (var i = 0; i < 3; i++) r = a * b;
  return r;
}
var eng = makeEngine(10);
console.log(eng(12), Object.is(mulNegZero(0, -1), -0), mulNegZero(20000, 20000));
"#,
        &["ty_dyn(", "ty_new_cell(", "ty_new_closure", "ty_new_array(", "ty_va_record("],
    );
}

#[test]
fn typed_private_cells_self_tail_calls_and_unrolled_recursion() {
    // `k` lives in a C local until `hit` captures its cell: the SMI overflow deopts with the
    // value still pending, and --step-fuel pauses inside the loop. `count` calls itself in tail
    // position through its own cell for more than TY_TAIL calls. `sumTree` recurses directly.
    check_typed(
        r#"function Pair(car, cdr) { this.car = car; this.cdr = cdr; }
Pair.prototype.getCar = function () { return this.car; };
function sumTree(t) { var a; if (!(t instanceof Pair)) return t; else { a = sumTree(t.car); return a + sumTree(t.cdr); } }
function build(d) { if (d === 0) return 1; return new Pair(build(d - 1), build(d - 1)); }
function walk(lst) {
  var count;
  count = function (l, acc) { if (l instanceof Pair) return count(l.cdr, acc + l.car); else return acc; };
  return count(lst, 0);
}
function seek(limit, big) {
  var search;
  search = function (k) { var hit; while (true) { if (k >= limit) { hit = function () { k = k + 1; return k; }; return hit() + hit(); } else k = k + big; } };
  return search(1) + search(2);
}
function run(n, lst, tree) {
  var s = 0;
  for (var i = 0; i < n; i++) s = sumTree(tree) + walk(lst);
  return s;
}
function run2(n) {
  var s = 0;
  for (var i = 0; i < n; i++) s = seek(100, 3) + seek(2000000000, 400000000);
  return s;
}
var lst = null;
for (var i = 0; i < 200; i++) lst = new Pair(i, lst);
console.log(run(12, lst, build(5)), run2(12));
"#,
        &["=SV_UNDEFINED,p", "TyRet tgi_"],
    );
}

fn check_program(source: &str, markers: &[&str]) {
    check_code(source, markers, false);
}

/// Like `check_program`, with every activation that has a method graph entering it.
fn check_typed(source: &str, markers: &[&str]) {
    // Ordinary code, for a graph that is too large next to its own small script.
    let pad = "o.a = o.b + o.c; if (o.a > o.d) o.b = o.e;".repeat(80);
    check_code(&format!("function unused(o) {{ {pad} }}\n{source}"), markers, true);
}

fn check_code(source: &str, markers: &[&str], typed: bool) {
    let ibc = compile_source(
        source,
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let mut code = emit_c_module(&ibc).unwrap();
    if typed {
        let hot = "#define TY_HOT(fm) ((fm).init_data == 1u)";
        assert!(code.contains(hot) && code.contains("_ty_root_"), "no method graph");
        code = code.replace(hot, "#define TY_HOT(fm) 1");
    }
    for marker in markers {
        assert!(code.contains(marker), "missing {marker}");
    }
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&lines);
    vm.print_sink = Some(Box::new(move |line| {
        output.lock().unwrap().push(line.to_owned())
    }));
    vm.run_module(ibc.clone()).unwrap();
    let expected = lines.lock().unwrap().join("\n");
    if ibex_aot::find_aot_rt_lib().is_none() {
        assert!(
            Command::new("cargo")
                .args(["build", "--release", "-p", "ibex-aot-rt"])
                .status()
                .unwrap()
                .success()
        );
    }
    // Tests on different threads can observe the same clock tick.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "ibex-indexed-chain-{}-{timestamp}-{seq}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let bin = dir.join("chain");
    let rt = ibex_aot::find_aot_rt_lib().unwrap();
    let opts = CompileAotOptions { ubsan: true, ..Default::default() };
    ibex_aot::link_c_with_runtime(&code, ibex_aot::fnv1a64(&ibc), &bin, &rt, &opts).unwrap();
    for step in [None, Some("7"), Some("31")] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        let result = cmd.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
    }
    std::fs::remove_file(bin).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn link_rewrites_after_break_preserve_stores_before_a_setter() {
    check_program(
        r#"
        function splice(tail, cur, anchor, dest) {
            var next;
            while(true) {
                next=cur.next;
                if(!next) break;
                cur.prev=tail;
                tail.next=cur;
                if(!tail.next) break;
                tail=cur;
                cur=next;
            }
            anchor.next=cur.next;
            dest.prev=anchor.next;
            cur.prev=dest.prev;
            return cur.prev;
        }
        function trial(getter){
            var a={next:null,prev:null}, b={next:null,prev:null}, c={next:null,prev:null};
            b.next=c;
            var anchor={next:a,prev:null},dest={},hits=0;
            if(getter) Object.defineProperty(dest, "prev", {
                get:function(){ hits++;return anchor.next===null?a:b; },
                set:function(v){ if(v===null) hits+=10; }
            });
            var q=splice(a,b,anchor,dest);
            print(a.next===b,b.prev===a,anchor.next===null,q===a,hits);
        }
        for(var i=0;i<20;i++) trial(i===18);
        "#,
        &["cached property loop exit", "field_exit_done_"],
    );
}

#[test]
fn region_keeps_overlapping_global_and_prototype_reads_live() {
    check_program(
        r#"
        var score=1;
        function Driver() { this.head=null; this.current=null; this.total=0; }
        function Node(d,next,p,op,repl) {
            this.d=d;this.next=next;this.p=p;this.op=op;this.repl=repl;
        }
        function Op() {}
        Op.prototype.cost=function(){return score;};
        function replacement(){return 9;}
        Node.prototype.advance=function(){
            this.d.total=this.d.total+this.op.cost();
            this.p.cost=this.repl;
            this.p.score=3;
            return this.next;
        };
        Driver.prototype.run=function(){
            this.current=this.head;
            while(this.current!=null) {
                this.current=this.current.advance();
            }
        };
        var d=new Driver(),op=new Op(),original=Op.prototype.cost;
        Op.prototype.score=0;
        for(var i=0;i<60;i++)
            d.head=new Node(d,d.head,Op.prototype,op,i%2?original:replacement);
        for(var j=1;j<6;j++){score=j; d.run();print(d.total);}
        "#,
        &[
            "mr_loop_",
            "const uint8_t *const *globals",
            "&fid,0)",
            "mr_permit(&layouts[",
        ],
    );
}

#[test]
fn nested_pairs_keep_identity_and_recheck_constructor_and_prototype() {
    check_program(
        r#"
        function Cell(head,tail) {this.head=head;this.tail=tail;}
        function Other(head,tail) {this.extra=true;this.head=head;this.tail=tail;}
        function nested(A,B,a,b,n) {return new A(a,n===0?null:new B(b,n));}
        var sum=0;
        for(var i=1;i<2000;i++){
         var p=nested(Cell,Cell,i,i+0.125,i);
         if(p===p.tail || p.head!==i || p.tail.head!==i+0.125 || p.tail.tail!==i)throw Error('wrong link');
         p.tail.head=0;sum+=p.head;
        }
        print(sum,nested(Cell,Other,1,2,3).tail.extra,nested(Cell,Cell,4,5,0).tail);
        var count=0;
        Cell.prototype={set head(v){count++;this.value=v;}};
        var x=nested(Cell,Cell,4,5,6);
        print(x.value,x.tail.value,count);
        "#,
        &["nested pair allocation"],
    );
}

#[test]
fn region_rebinds_layout_after_method_and_writable_slot_changes() {
    check_program(
        r#"
        function Driver() { this.head=null; this.current=null; }
        function Link(next) { this.next=next; this.n=0; this.total=0; }
        Link.prototype.step=function() {
            this.n++;
            this.total=this.total+this.n;
            return this.next;
        };
        Driver.prototype.run=function() {
            this.current=this.head;
            while(this.current!=null) {
                this.current=this.current.step();
            }
        };
        var d=new Driver(), last=new Link(null), original=Link.prototype.step;
        d.head=last;
        for(var i=0;i<80;i++)d.head=new Link(d.head);
        function check(){d.run();print(d.head.total,last.n,last.total);}
        check();check();check();
        Object.defineProperty(Link.prototype,"step",{value:function(){this.total+=10;return this.next;}});
        check();
        Link.prototype.step=original;
        check();
        var count=0,n=last.total;
        Object.defineProperty(last,"total",{
            get:function(){count++;return n;},
            set:function(value){count++;n=value;}
        });
        check();print(count);
        "#,
        &[
            "mr_bind_field(&layouts[",
            "mr_permit(&layouts[",
            // Constructor slots are predicted at compile time and checked against the binding.
            "].shape=0;",
            "recv+OFF_OBJ_SLOTS+",
        ],
    );
}

#[test]
fn traversal_layout_miss_preserves_committed_links() {
    check_program(
        r#"
        function reverse(cur, limit) {
            var prev=null, next;
            while(true) {
                if(limit<cur.value) break;
                next=cur.next;
                cur.next=prev;
                prev=cur;
                if(!next) break;
                if(limit<next.value) break;
                cur=next;
            }
            return prev;
        }
        function trial(mode) {
            var c={value:3,next:null}, b={value:2,next:c}, a={value:1,next:b}, hits=0;
            if(mode===1) c={next:null,value:3,other:true};
            if(mode===2) Object.defineProperty(c,"value",{
                get:function(){ hits++;return b.next===a ? 4 : 0; }
            });
            b.next=c;
            var result=reverse(a,3);
            print(result===b,result===c,a.next===null,b.next===a,c.next===b,hits);
        }
        for(var i=0;i<20;i++) trial(i===15?1:i===18?2:0);
        "#,
        &[
            "field_layout_",
            "field_mask",
            "field_expected",
            "field_hot_",
        ],
    );
}

#[test]
fn record_traversal_continues_at_calls_and_deopts_before_getters() {
    check_program(
        r#"
        function Item(key,next) {this.key=key;this.next=next;}
        var hits=0,ctor=Item;
        function visit(a,b) {
            if (!(a instanceof ctor)) return 0;
            if (!(b instanceof ctor)) return 1;
            if (a.key===b.key) {
                var x=a.next,y=b.next;
                if(x===null) return y===null;
                if(y===null) return false;
                return visit(x,y);
            }
            return false;
        }
        var k={},other={},left=new Item(k,null),right=new Item(k,null);
        var a=new Item(k,left),b=new Item(k,right);
        for(var i=0;i<20;i++)print(visit(a,b));
        right.key=other; print(visit(a,b));
        left.key=right.key="same"; print(visit(a,b));
        left.key=right.key=NaN; print(visit(a,b));
        left.key=right.key=k;
        Object.defineProperty(right,"next",{get:function(){hits++;return null;}});
        print(visit(a,b),hits);
        Object.defineProperty(b,"key",{get:function(){hits++;return other;}});
        print(visit(a,b),hits);
        ctor=function(){};print(visit(a,b),hits);
        "#,
        &["versioned record traversal"],
    );
}

#[test]
fn recursive_pair_predicate_rechecks_closure_and_child_shape() {
    check_program(
        r#"
        function Item(key,next) {this.key=key;this.next=next;}
        var hits=0,ctor=Item,visit;
        visit=function(a,b) {
            var x,y;
            if (!(b instanceof ctor)) return 0;
            else if (!(a instanceof ctor)) return false;
            else if (a.key===b.key) {
                x=a.next; y=b.next;
                while (true) {
                    if(x===null) return y===null;
                    else if(y===null) return false;
                    else if (visit(x.key,y.key)!==false) {
                        x=x.next; y=y.next;
                    } else return false;
                }
            } else return false;
        };
        var k={},other={},left=new Item(k,null),right=new Item(other,null);
        var a=new Item(k,new Item(left,null)),b=new Item(k,new Item(right,null));
        for(var i=0;i<20;i++)print(visit(a,b));
        right.key=k;print(visit(a,b));
        a.next.key=3;print(visit(a,b));a.next.key=left;
        right.key=other;
        var saved=visit;
        visit=function(){ hits++;return true; };
        print(saved(a,b),hits);visit=saved;
        Object.defineProperty(right,"key",{get:function(){hits++;return k;}});
        print(visit(a,b),hits);
        "#,
        &["shared recursive predicate"],
    );
}

#[test]
fn inlined_record_filter_rechecks_rebinding_and_inherited_setters() {
    let source = r#"
        function make(){return function(){this.init.apply(this,arguments);};}
        var Root={N:{Vec:make(),Record:make()}}, calls=0;
        Root.N.Vec.prototype={
         init:function(x,y){this.x=x?x:0;this.y=y?y:0;},
         mix:function(a,b){return new Root.N.Vec(a.x-b.x,a.y-b.y);},
         combine:function(v){return this.x*v.x+this.y*v.y;}
        };
        Root.N.Record.prototype={init:function(){this.extra=new Root.N.Vec(0,0);}};
        function Test(a){this.a=a;}
        Test.prototype={
         accept:function(u) {
           var result=new Root.N.Record();
           result.owner=this;
           var z=Root.N.Vec.prototype.mix(u.a,this.a);
           var q=z.combine(u.dir);
           var t=z.combine(z);
           if(q-t>0){result.ok=true;result.v=q;}
           else result.ok=false;
           return result;
         }
        };
        function run(u,list) {
         var count=0;
         for(var i=0;i<list.length;i++){
           var v=list[i].accept(u);
           if(v.ok)count+=v.v;
         }
         print(count,calls);
        }
        var pos=new Test(new Root.N.Vec(1,1)),neg=new Test(new Root.N.Vec(7,7)),list=[];
        for(var i=0;i<40;i++){list.push(neg);list.push(pos);}
        var arg={a:new Root.N.Vec(2,2),dir:new Root.N.Vec(4,4)};
        run(arg,list);run(arg,list);
        var orig=Test.prototype.accept;
        Test.prototype.accept=function(u){calls++;return {ok:true,v:2};};
        run(arg,list);
        Test.prototype.accept=orig;
        run(arg,list);
        var init=Root.N.Record.prototype.init;
        Root.N.Record.prototype.init=function(){calls++;this.extra=1;};
        run(arg,list);
        Root.N.Record.prototype.init=init;
        Object.defineProperty(neg,"a",{get:function(){calls++;return new Root.N.Vec(7,7);}});
        run(arg,list);
        Object.defineProperty(Root.N.Record.prototype,"ok",{set:function(v){calls++;this.w=v;},get:function(){calls++;return this.w;}});
        run(arg,list);
        "#;
    let observed = source
        .replace("result.owner=this;", "result.owner=this; u.observe;")
        .replace(
            "run(arg,list);run(arg,list);",
            r#"
          Object.defineProperty(arg,"observe",{get:function(){calls++;return 1;}});
          run(arg,list);run(arg,list);"#,
        );
    check_program(&observed, &[]);
    check_program(source, &[]);
}

#[test]
fn traversal_entry_rechecks_both_calls_and_root_reads() {
    check_program(
        r#"
        function Entry(a, b) { this.key=a; this.value=b; }
        var box={Node:Entry}, calls=0;
        function List(head) { this.root=head; }
        List.prototype.empty=function(){return !this.root;};
        List.prototype.walk=function(){
            if(this.empty())return;
            var anchor=new box.Node(null,null);
            var tail=anchor, cur=this.root, next;
            while(true) {
                next=cur.next;
                if(!next) break;
                cur.prev=tail;
                tail.next=cur;
                if(!tail.next) break;
                tail=cur;
                cur=next;
            }
            return anchor.next;
        };
        var last={next:null,prev:null},first={next:last,prev:null}, l=new List(first);
        for(var i=0;i<80;i++) l.walk();
        function check(){print(l.walk()===first,first.prev.key,calls);}
        check();
        var old=List.prototype.empty;
        List.prototype.empty=function(){calls++;return false;};
        check();
        List.prototype.empty=old;
        box.Node=function(a,b){this.key=9;calls++;};
        check();
        box.Node=Entry;
        Object.defineProperty(l,'root',{get:function(){calls++;return first;}});
        check();
        "#,
        &["bound traversal entry", "cached property loop"],
    );
}

#[test]
fn carried_owner_fields_publish_before_a_split_call_replays() {
    check_program(
        r#"
        function Driver(){this.head=null;this.current=null;this.last=null;}
        function Node(d,next,n){this.d=d;this.next=next;this.n=n;}
        function Sink(){this.total=0;}
        Sink.prototype.add=function(n){this.total=this.total+n;};
        Node.prototype.advance=function(){
            this.sink.add(this.n);
            return this.next;
        };
        Driver.prototype.run=function(){
            this.current=this.head;
            while(this.current!=null){
                this.last=this.current;
                this.current=this.current.advance();
            }
        };
        var sink=new Sink(),d=new Driver(),end=new Node(d,null,3);
        d.head=end;end.sink=sink;
        for(var i=0;i<48;i++){d.head=new Node(d,d.head,i);d.head.sink=sink;}
        function go(){d.run();print(sink.total,d.current===null,d.last===end);}
        go();go();go();
        var reads=0;
        Object.defineProperty(end,"n",{get:function(){
            reads++;
            if(d.current!==end || d.last!==end)throw Error("stale owner field");
            return 7;
        }});
        go();
        Sink.prototype.add=function(n){this.total+=n*2;};
        go();print(reads);
        "#,
        &["owner->carry[", "--t->fuel;fid=r", "mr_loop_"],
    );
}

#[test]
fn closed_world_graph_certification_matches_and_bails_on_mutations() {
    let source = r#"
        function Engine() {
            this.count = 0;
            this.items = new Array(2);
            this.head = null;
            this.cur = null;
        }
        Engine.prototype.run = function () {
            this.cur = this.head;
            while (this.cur != null) {
                if (this.cur.isSkip()) {
                    this.cur = this.cur.link;
                } else {
                    this.cur = this.cur.step();
                }
            }
        };
        Engine.prototype.pick = function (idx) {
            var n = this.items[idx];
            if (n == null) return null;
            this.count++;
            return n.link;
        };
        function Node(link, state, worker) {
            this.link = link;
            this.state = state;
            this.worker = worker;
            this.buf = new Array(4);
        }
        Node.prototype.isSkip = function () {
            return (this.state & 4) != 0;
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
            return this.eng.pick(0);
        };
        function WorkerB(eng, v) { this.eng = eng; this.v = v; }
        WorkerB.prototype.work = function (node) {
            this.v = (this.v >> 1) ^ 3;
            return this.eng.pick(1);
        };
        function build() {
            var e = new Engine();
            var n1 = new Node(null, 1, new WorkerB(e, 10));
            var n0 = new Node(n1, 1, new WorkerA(e, 1));
            e.head = n0;
            e.items[0] = n0;
            e.items[1] = n1;
            return [e, n0, n1];
        }
        for (var k = 0; k < 4; k++) {
            var g = build();
            g[0].run();
            print(g[0].count, g[1].buf[3], g[1].state, g[2].state);
        }
        // Mutation 1: non-SMI in SMI field -> certifier bails, fallback exact.
        var g1 = build();
        g1[1].state = 1.5;
        g1[0].run();
        print(g1[0].count, g1[1].state);
        // Mutation 2: getter on certified field -> certifier bails, getter fires.
        var g2 = build(), hits = 0;
        Object.defineProperty(g2[2], "state", {
            get: function () { hits++; return 4; },
            set: function () { hits++; }
        });
        g2[0].run();
        print(g2[0].count, hits);
        // Mutation 3: >64 reachable nodes -> certifier bails cleanly.
        var g3 = build(), hd = g3[1];
        for (var j = 0; j < 70; j++) hd = new Node(hd, 4, g3[2].worker);
        g3[0].head = hd;
        g3[0].run();
        print(g3[0].count, g3[1].buf[3]);
        // Mutation 4: aliased ArrOfFixed and ArrOfSmi -> certifier bails cleanly.
        var g4 = build();
        g4[1].buf = g4[0].items;
        g4[0].run();
        print(g4[0].count, g4[0].items[0]);
        // Mutation 5: second Engine instance reachable -> root_cnt > 1 rejects scalarization.
        var g5 = build(), other = build()[0];
        g5[2].worker.eng = other;
        g5[0].run();
        print(g5[0].count, other.count);
        // Mutation 6: mid-run SMI overflow deopt flushes scalarized root fields to heap.
        var g6 = build();
        g6[0].count = 268435455;
        g6[0].run();
        print(g6[0].count, g6[0].cur === null);
        "#;
    check_typed(source, &["ty_certify_", "tycr_", "ctx->rf["]);

    // An opt-in whole-program entry must leave the specialized loop reachable.
    let ibc = compile_source(source, &CompileOptions {
        is_script: true,
        ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module_with_options(&ibc, &ibex_aot::EmitOptions {
        whole: true,
        ..Default::default()
    }).unwrap();
    let (_, root) = code.split_once("static int ty_certify_").unwrap();
    let (id, _) = root.split_once('(').unwrap();
    assert!(code.contains("static int32_t wh_root_"));
    assert!(!code.contains(&format!("#define ty_root_{id} wh_root_")));
}

#[test]
fn typed_fixed_param_closures_and_instanceof_narrowing() {
    check_typed(
        r#"
        function Pair(a, b) { this.car = a; this.cdr = b; }
        Pair.prototype.getCar = function () { return this.car; };
        function walk(list, bias) {
            var sum = 0;
            var step = function (cur, acc) {
                if (cur instanceof Pair) {
                    return step(cur.cdr, acc + cur.car + bias);
                }
                return acc;
            };
            // Ordinary code keeps counted loops.
            var k = 0;
            while (k != 2) { sum += step(list, 0); k = k + 1; }
            return sum;
        }
        var p = new Pair(1, new Pair(2, new Pair(3, null)));
        for (var i = 0; i < 4; i++) print(walk(p, i), p.getCar());
        // Exotic subclass: different shape inheriting Pair.prototype -> must deopt cleanly.
        var sub = Object.create(Pair.prototype);
        sub.extra = 9;
        sub.car = 10;
        sub.cdr = p;
        print(walk(sub, 1));
        "#,
        &["TY_FASTCC", "ty_learn(vm,r"],
    );
}

#[test]
fn fast_traversal_entry_scalarizes_sentinel_and_resumes_mid_loop_bails() {
    check_program(
        r#"
        function Tree() { this.root = null; }
        Tree.Node = function (k, v) { this.key = k; this.value = v; };
        Tree.Node.prototype.left = null;
        Tree.Node.prototype.right = null;
        Tree.prototype.isEmpty = function () { return !this.root; };
        Tree.prototype.splay = function (key) {
            if (this.isEmpty()) return;
            var dummy, left, right;
            dummy = left = right = new Tree.Node(null, null);
            var current = this.root;
            while (true) {
                if (key < current.key) {
                    if (!current.left) break;
                    if (key < current.left.key) {
                        var tmp = current.left;
                        current.left = tmp.right;
                        tmp.right = current;
                        current = tmp;
                        if (!current.left) break;
                    }
                    right.left = current;
                    right = current;
                    current = current.left;
                } else if (key > current.key) {
                    if (!current.right) break;
                    if (key > current.right.key) {
                        var tmp = current.right;
                        current.right = tmp.left;
                        tmp.left = current;
                        current = tmp;
                        if (!current.right) break;
                    }
                    left.right = current;
                    left = current;
                    current = current.right;
                } else {
                    break;
                }
            }
            left.right = current.left;
            right.left = current.right;
            current.left = dummy.right;
            current.right = dummy.left;
            this.root = current;
        };
        Tree.prototype.insert = function (k, v) {
            if (this.isEmpty()) { this.root = new Tree.Node(k, v); return; }
            this.splay(k);
            if (this.root.key == k) return;
            var n = new Tree.Node(k, v);
            if (k > this.root.key) { n.left = this.root; n.right = this.root.right; this.root.right = null; }
            else { n.right = this.root; n.left = this.root.left; this.root.left = null; }
            this.root = n;
        };
        var t = new Tree();
        var keys = [0.5, 0.25, 0.75, 0.125, 0.375, 0.625, 0.875, 0.0625, 0.9375];
        for (var i = 0; i < keys.length; i++) t.insert(keys[i], i);
        for (var r = 0; r < 6; r++) {
            for (var i = 0; i < keys.length; i++) t.splay(keys[i]);
        }
        print(t.root.key, t.root.value);
        // Mid-loop bail after rotation: add extra property to a deep node (3rd shape).
        t.splay(0.5);
        var deep = t.root.left;
        while (deep.left) deep = deep.left;
        deep.extra = 42;
        t.splay(0.0625);
        print(t.root.key, t.root.extra);
        // Getter on a deep node -> must fire and leave tree consistent.
        var hits = 0;
        t.splay(0.9375);
        var target = t.root.left;
        while (target.left) target = target.left;
        var origKey = target.key;
        Object.defineProperty(target, "key", { get: function () { hits++; return origKey; } });
        t.splay(0.0625);
        print(t.root.key, hits > 0);
        // Force minor GC so Tree/Tree.Node become tenured and populate the witness cache.
        var junk = [];
        for (var g = 0; g < 80000; g++) junk.push({ a: g, b: g });
        junk = null;
        t.splay(0.25);
        t.splay(0.75);
        // Constructor replacement -> tenured witness detects change and bails cleanly.
        var calls = 0, oldCtor = Tree.Node;
        Tree.Node = function (k, v) { calls++; this.key = k; this.value = v; };
        Tree.Node.prototype = oldCtor.prototype;
        t.splay(0.5);
        print(t.root.key, calls);
        "#,
        &["_fe_", "_fe_resume_"],
    );
}

#[path = "aot_indexed_chain/links.rs"]
mod links;

#[path = "cases/record_scan.rs"]
mod record_scan;

#[path = "aot_indexed_chain/arguments.rs"]
mod arguments;

// @ref LLP 0004#settled-decisions-post-blind-panel — after exhausting the
// per-function ICs, the compiler lowers further named reads to GetByVal.
#[test]
fn computed_reads_recheck_a_borrowed_named_cache() {
    let source = format!(
        "function last(o){{return o.value;}}
         function read(o){{var n=0;{}return n+last(o);}}
         var proto={{value:3}}, o=Object.create(proto), hits=0;
         print(read(o),read(o));
         o.value=4;print(read(o));delete o.value;
         Object.defineProperty(proto,'value',{{get:function(){{hits++;return 5;}}}});
         print(read(o),hits);",
        // Enough distinct names to leave the read of `value` without an inline cache of its own.
        (0..270).map(|i| format!("n+=o.p{i}|0;")).collect::<String>() + "n+=o.value;"
    );
    check_program(&source, &["/* borrowed named read */"]);
}

// @ref LLP 0033#4-the-region-compiler — a successful clone guard is scoped
// to one invocation. A later getter must still run once per construction.
#[test]
fn shared_path_guards_expire_before_a_constructor_getter() {
    check_program(
        r#"
        function create(){return function(){this.initialize.apply(this,arguments);};}
        var Box={A:create(),B:create()};
        Box.A.prototype={initialize:function(x){this.x=x;},mul:function(k){return this.x*k;}};
        Box.B.prototype={initialize:function(x){this.x=x;},add:function(k){return this.x+k;}};
        function calc(i) {var a=new Box.A(i);var b=new Box.B(i);return a.mul(i)+b.add(3);}
        function run(n){var s=0;for(var i=0;i<n;i++)s+=calc(i);return s;}
        print(run(60),run(61));
        var hits=0,old=Box.B;
        Object.defineProperty(Box,'B',{get:function(){hits++;return old;}});
        print(run(62),hits);
        "#,
        &["cx->pok[SPEC_NP + "],
    );
}

// @ref LLP 0033#4-the-region-compiler — a region returns numbers and booleans unboxed
#[test]
fn region_entries_box_results_by_type() {
    check_program(
        r#"
        var Class = { create: function() { return function() { this.initialize.apply(this, arguments); }; } };
        var V = Class.create();
        V.prototype = { initialize: function(x, y) { this.x = x; this.y = y; }, add: function(o) { return new V(this.x + o.x, this.y + o.y); } };
        function inside(list, v) { var d = null; for (var i = 0; i < list.length; i++) { d = list[i].add(v); } return d.x * d.x + d.y * d.y < 9; }
        function sum(list, v) { var s = 0; for (var i = 0; i < list.length; i++) { var d = list[i].add(v); s += d.x / d.y; } return s; }
        var l = [new V(1, 2), new V(0, 1)], out = [];
        for (var k = 0; k < 400; k++) { out.push(inside(l, new V(k % 3, 0))); }
        var zero = new V(0, 0), z = [new V(0, 0)];
        for (k = 0; k < 400; k++) out.push(sum(k & 1 ? z : l, zero));
        print(out.slice(0, 6).join(), typeof out[3], out.slice(400, 404).join());
        "#,
        &["ETAG_BOOL | (uint64_t)(r != 0)", "*out_ret = f64_to_u64(r)"],
    );
}

// @ref LLP 0033#4-the-region-compiler — a call that bails at compile time keeps its callee to itself
#[test]
fn region_calls_do_not_reuse_the_callee_of_an_unsupported_call() {
    check_program(
        r#"
        var two = { run: function(n) { return n * 2; } }, three = { run: function(n) { return n * 3; } };
        function Sum() { this.value = 0; }
        Sum.prototype.unit = 1;
        function pick(o, list, limit) {
            var sum = new Sum();
            for (var i = 0; i < list.length; i++) {
                if (i > limit) return o.missing(i);
                var item = list[i], run = item.run;
                sum.value += run(i);
            }
            return sum.value;
        }
        var list = [two, three, two, three, three], out = 0;
        for (var k = 0; k < 400; k++) out += pick(two, list, 9);
        print(out);
        "#,
        // The stale callee was uninitialized, so only optimized builds printed a wrong sum.
        &["= spec_fid(cx, x0_r"],
    );
}

// @ref LLP 0033#4-the-region-compiler — an unsupported `new` must not fall into the next block
#[test]
fn region_stops_at_an_unsupported_constructor() {
    check_program(
        r#"
        function Sum() { this.value = 1; }
        function pick(list, make) {
            var s = 5;
            for (var i = 0; i < list.length; i++) {
                if (make) s = new Sum();
                if (list[i] > 100) return s;
            }
            return s;
        }
        var total = 0;
        for (var k = 0; k < 300; k++) { var r = pick([1, 2, 3], k & 1); total += typeof r === "object" ? r.value : 10; }
        print(total);
        "#,
        &[],
    );
}

// @ref LLP 0033#4-the-region-compiler — regions pay off by removing allocations
#[test]
fn only_functions_that_allocate_get_a_region() {
    let has_region = |read: &str| {
        let source = format!(
            "function Pair(a, b) {{ this.a = a; this.b = b; }} Pair.prototype.c = 0;
            function next(p) {{ return new Pair(p.a + 1, p.b); }}
            function sum(list) {{ var s = 0; for (var i = 0; i < list.length; i++) s += {read}.a; return s; }}
            print(sum([{{ a: 1, b: 2 }}]));"
        );
        let ibc = compile_source(&source, &CompileOptions { is_script: true, ..Default::default() }).unwrap();
        emit_c_module(&ibc).unwrap().contains("int ibex_aot_spec_entry_3(")
    };
    assert!(!has_region("list[i]"));
    assert!(has_region("next(list[i])"));
}

// @ref LLP 0024#112-classes-and-allocation — a fresh instance must be told apart from another class
#[test]
fn typed_reads_tell_a_fresh_instance_from_another_class() {
    check_typed(
        r#"
        function First(a, b) { this.y = b; this.x = 0; }
        First.prototype.z = 4;
        function Second(a) { this.x = a; }
        Second.prototype.x = 3;
        var kept = new First(3, 1);
        function last(n) { var o = new Second(1); for (var i = 0; i < n; i++) o = new First(0, i); return o.x; }
        var out = [];
        for (var k = 0; k < 8; k++) out.push(last(3), last(0));
        print(out.join());
        "#,
        &[],
    );
}

/// `go` loads the method before the argument. Reading `x` on a `B` leaves typed code in between.
#[test]
fn typed_calls_keep_the_method_when_reading_an_argument_bails_out() {
    let source = r#"
        function A() { this.x = 1; }
        A.prototype.f = function (v) { return 1; };
        function B() { this.y = 2; }
        B.prototype.f = function (v) { return 2; };
        function R() { this.i = 0; }
        R.prototype.go = function (o) { return o.f(o.x); };
        R.prototype.run = function (a, b) {
            var s = 0;
            while (this.i < 300) {
                this.i = this.i + 1;
                if (this.i > 250) s = s + this.go(b); else s = s + this.go(a);
            }
            return s;
        };
        print(new R().run(new A(), new B()));
        Object.defineProperty(B.prototype, "x", { get: function () { throw "x"; } });
        Object.defineProperty(B.prototype, "f", { get: function () { throw "f"; } });
        try { print(new R().run(new A(), new B())); } catch (e) { print(e); }
    "#;
    check_typed(source, &[]);
}
