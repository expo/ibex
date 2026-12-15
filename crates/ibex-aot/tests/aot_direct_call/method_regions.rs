use super::*;

#[test]
fn compact_method_hints_preserve_shadowing_global_reads_and_fuel() {
    // Exercise both NewClosure/PutById and the LoadStr/PutByVal fallback
    // after the script exhausts its 256 ICs. Two different closures share
    // one method atom. The dynamic lookup must still observe overrides.
    let mut src = String::from(r#"
        var settings = { mode: 1 };
        function A() { this.left = 3; this.right = 5; this.kind = 1; }
        function B() { this.left = 7; }
        A.prototype.choose = function () {
            return this.kind == settings.mode ? this.left : this.right;
        };
        var padding = {};
    "#);
    for i in 0..260 {
        src.push_str(&format!("padding.n = {i};\n"));
    }
    src.push_str(r#"
        B.prototype.choose = function () { return this.left; };
        function apply(o) {
            return o.choose()+o.choose()+o.choose()+o.choose()+o.choose()
                 + o.choose()+o.choose()+o.choose()+o.choose()+o.choose();
        }
        var a = new A(), b = new B(), hits = 0;
        console.log(apply(a), apply(b), apply(a), apply(b));
        settings = {mode: 2};
        console.log(apply(a));
        Object.defineProperty(settings, 'mode', {get: function () { hits++; return 1; }});
        console.log(apply(a), hits);
        var replacement = function () { return 11; };
        a.choose = replacement;
        console.log(apply(a));
        Object.defineProperty(b, 'choose', {get: function () { hits++; return replacement; }});
        console.log(apply(b), hits);
        a.choose = {};
        try { apply(a); } catch (e) { console.log(e.name); }

        function Box() { this.xs = []; }
        Box.prototype.add = function(x) { this.xs.push(x); };
        function View(box) { this.box = box; }
        View.prototype.insert = function(x) { this.box.add(x); };
        View.prototype.before = function(a,b) { return a < b; };
        View.prototype.pick = function(a,b) { return this.before(a,b) ? a : b; };
        function fill(view,a,b) {
            view.insert(view.pick(a,b)); view.insert(view.pick(b,a));
            view.insert(view.pick(a,b)); view.insert(view.pick(b,a));
            view.insert(view.pick(a,b)); view.insert(view.pick(b,a));
        }
        var view = new View(new Box());
        fill(view,4,7); fill(view,2,1);
        view.before = function(a,b) { return a > b; };
        fill(view,4,2);
        view.box.xs.push = function(x) { hits++; this[0] = x; };
        fill(view,9,8);
        console.log(view.box.xs.join(","), hits);
    "#);
    let ibc = compile_source(&src, &CompileOptions {
        is_script: true,
        ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.matches("_fl_hit = ibex_aot_fast_leaf_").count() >= 20);
    assert!(code.matches("inline method wrapper").count() >= 12);
    assert!(code.contains("const uint8_t *_g = cage + vm->global_obj"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("compact_methods");
    let bin = dir.path().join("methods");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()),
        ubsan: true,
        ..Default::default()
    }).unwrap();
    for (step, gc) in [(None, false), (None, true), (Some("1"), false), (Some("17"), true)] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        if gc {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(parse_fuel(&err).0, fuel);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    }
}

#[test]
fn forwarding_constructor_checks_both_methods_and_ignores_init_return() {
    let source = r#"
        function make() { return function() { this.setup.apply(this, arguments); }; }
        var C = make();
        var replacement = {x:-100};
        function setup(x,y) { this.x=x; this.y=y; return replacement; }
        C.prototype = {setup:setup};
        function use(C) {
            var n=0;
            for(var i=0;i<128;i++) { var v=new C(i,i+1); n+=v.x+v.y; }
            print(n);
        }
        use(C);
        // Share the forwarding body across more prototype shapes than the PIC
        // can hold. Replacing the megamorphic target keeps its slot intact.
        var D;
        for(var j=0;j<6;j++) {
            D=make();
            D.prototype={setup:setup};
            use(D);
        }
        D.prototype.setup = function(x,y){this.x=7;this.y=x;};
        use(D);
        C.prototype.setup = function(x,y){ this.x=y; this.y=y; };
        use(C);
        var count=0;
        Object.defineProperty(setup, 'apply', {value:function(dst,a) {
            count++; dst.x=a[0]; dst.y=7;
        }});
        C.prototype.setup = setup;
        use(C);
        Object.defineProperty(C.prototype, 'setup', { get:function() {
            count++; return setup;
        } });
        use(C);
        print(count);
    "#;
    let ibc = compile_ts(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("forwarding constructor"));
    assert!(code.contains("aot_forward_init"));
    assert!(code.contains("aot_forward_apply"));
    // A primitive constructor return is ignored. The explicit return forces
    // ordinary dispatch, providing a fuel reference even under GC stress.
    let control = compile_ts(&source.replace("this, arguments);", "this, arguments); return 42;"));
    assert!(!ibex_aot::emit_c_module(&control).unwrap().contains("forwarding constructor"));
    let (expected, _) = run_interpreted(&ibc);
    let dir = TempDir::new("ctor_forward");
    let run = |program: &[u8], name: &str| {
        let bin = dir.path().join(name);
        compile_aot_binary(program, &bin, &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
        }).unwrap();
        [false, true].map(|stress| {
            let mut cmd = Command::new(&bin);
            if stress { cmd.env("IBEX_GC_STRESS","1"); }
            let out = cmd.arg("--print-fuel").output().unwrap();
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{err}");
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
            parse_fuel(&err).0
        })
    };
    assert_eq!(run(&ibc, "ctor"), run(&control, "control"));
}

#[test]
fn nested_method_miss_restores_mutations_before_fallback() {
    let ibc = compile_ts(r#"
function Counter() { this.n = 0; this.link = null; }
// Push both methods into prototype overflow storage.
Counter.prototype.p0=0; Counter.prototype.p1=1;
Counter.prototype.p2=2; Counter.prototype.p3=3;
Counter.prototype.tick = function(x) {
    this.n++;
    this.link = x;
    return this.link.step(this);
};
Counter.prototype.step = function(c) { this.n++; return this.n + c.n; };
function work(a,b) { var sum=0; for(var i=0;i<80;i++) sum += a.tick(b); print(sum); }
var a = new Counter(), b = new Counter();
work(a,b);
work(a,a);
for(var j=0;j<20;j++) Counter.prototype["extra"+j]=j;
a.n=268435454; b.n=-268435456;
work(a,b);
print(a.n,b.n);
a.n=-0; b.n=0.25;
work(a,b);
print(a.n,b.n);
var orig = Counter.prototype.step;
Counter.prototype.step = function(c) { this.n += 3; return c.n; };
work(a,b);
Counter.prototype.step = orig;
work(a,b);
var seen=0;
Object.defineProperty(b,'step',{get:function(){ seen++; return function(c){return c.n;}; }});
work(a,b);
print(a.n, b.n, seen, a.link===b);
"#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("if (mc_try(mc_direct_"));
    assert!(code.contains("mc_int("));
    assert!(code.contains("reuse packed field"));
    assert!(code.contains("aot_proto_method("));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("method_chain");
    let bin = dir.path().join("main");
    compile_aot_binary(&ibc,&bin,&CompileAotOptions {
        rt_lib_path:Some(ensure_aot_rt_lib()), ubsan:true, ..Default::default()
    }).unwrap();
    for step in [None, Some("7"), Some("31")] {
        let mut cmd=Command::new(&bin);
        if let Some(step)=step {cmd.args(["--step-fuel",step]);}
        let result=cmd.arg("--print-fuel").output().unwrap();
        let err=String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(),"{err}");
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(),expected);
        assert_eq!(parse_fuel(&err).0,fuel);
    }
}

#[test]
fn method_chain_branches_match_truthiness_of_every_field_kind() {
    let ibc = compile_ts(r#"
function Box(v) { this.v = v; this.hits = 0; this.link = null; }
Box.prototype.check = function() { if (this.v) this.hits++; if (!this.v) this.hits += 2; return this.hits; };
Box.prototype.tick = function(x) { this.link = x; return this.link.check(); };
function work(a, b) { var sum = 0; for (var i = 0; i < 80; i++) sum += a.tick(b); print(sum); }
var vals = [true, false, null, undefined, 0, 1, -1, '', 'x', 0.5, NaN, {}];
for (var k = 0; k < vals.length; k++) { var b = new Box(vals[k]); work(new Box(0), b); print(b.hits); }
"#);
    assert!(ibex_aot::emit_c_module(&ibc).unwrap().contains("mc_truthy(vm,cage,r"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("method_chain_truthy");
    let bin = dir.path().join("main");
    compile_aot_binary(&ibc,&bin,&CompileAotOptions {
        rt_lib_path:Some(ensure_aot_rt_lib()), ubsan:true, ..Default::default()
    }).unwrap();
    let result=Command::new(&bin).arg("--print-fuel").output().unwrap();
    let err=String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(),"{err}");
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(),expected);
    assert_eq!(parse_fuel(&err).0,fuel);
}

#[test]
fn recursive_literals_preserve_identity_fuel_and_rebinding() {
    let source = r#"
        function make(n, text) {
            if (n == 0) return {text: "<" + text + ">", flag: true, a: [17, 8], b: [3], n: 17};
            return {left: make(n-1,text), mid: make(n-1,text), right: make(n-1,text), count: 3};
        }
        for (var i=0; i<3; ++i) {
            var tree = make(3,"abc");
            var a = tree.mid.left.right, b = tree.left.left.right;
            a.a[0] = 77;
            b.b[0] = 12;
            console.log(a === b, a.a === b.a, a.text, b.text, a.b[0], b.a[0]);
            var shallow = make(1, "z");
            console.log(a.n, b.flag, tree.mid.count, shallow.right.text, shallow.count);
        }
        var calls = 0;
        var tag = {toString: function(){calls++;return "dynamic";}};
        console.log(make(2,tag).right.mid.text, calls);
        var original = make;
        make = function(n,s){calls++;return s+n;};
        console.log(original(3,"alt").mid,calls);
    "#;
    let ibc = compile_source(source, &CompileOptions {
        is_script: true,
        ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("recursive literal builder"));
    assert!(code.contains("_internal - _leaves"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("recursive_literals");
    let bin = dir.path().join("tree");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()),
        ubsan: true,
        ..Default::default()
    }).unwrap();
    for (step, gc) in [(None, false), (None, true), (Some("1"), false), (Some("41"), false)] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        if gc {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(parse_fuel(&err).0, fuel);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    }
}

#[test]
fn surviving_recursive_groups_keep_distinct_arrays_and_young_edges() {
    // Keep enough trees alive to promote a full nursery, then repeatedly
    // replace them. The old roots must retain later stores of young objects.
    let source = r#"
        function build(depth, tag) {
            if (depth == 0) return {a:[1,2,3,4,5], name:"["+tag+"]"};
            return {left:build(depth-1,tag), right:build(depth-1,tag)};
        }
        var keep=[], i;
        for (i=0;i<6000;i++) {
            var k=i%1152, tree=build(5,"item"+i);
            var a=tree.left.right.left.right.left.a;
            a[0]=i;
            a[1]={index:i};
            a[2]=i+0.25;
            a.push(6);
            tree.extra={value:i+1};
            keep[k]=tree;
        }
        var sum=0;
        for (i=0;i<keep.length;i++) {
            var root=keep[i], leaf=root.left.right.left.right.left;
            if (leaf.name!="["+ "item"+(root.extra.value-1)+"]" ||
                leaf.a[0]!=root.extra.value-1 || leaf.a[1].index!=leaf.a[0] ||
                leaf.a[2]!=leaf.a[0]+0.25 || leaf.a[4]!=5 || leaf.a[5]!=6 ||
                root.left.right.left.right.right.a[0]!=1)
                throw Error("tree identity or relocation");
            sum+=root.extra.value;
        }
        console.log(sum);
    "#;
    let ibc = compile_source(source, &CompileOptions {
        is_script: true,
        ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("_closed ? ibex_aot_reserve_group"));
    assert!(code.contains("const uint32_t _sv_bytes0"));
    // A tag stored only on internal nodes can also point into the nursery.
    let tagged = source.replace("return {left:build", "return {tag:tag,left:build");
    let tagged_ibc = compile_source(&tagged, &CompileOptions {
        is_script: true,
        ..Default::default()
    }).unwrap();
    let tagged_code = ibex_aot::emit_c_module(&tagged_ibc).unwrap();
    assert!(tagged_code.contains("(uint32_t)_text0 - _saved < _prefix"));
    assert!(tagged_code.contains("else if ((uint32_t)_text0 - vm->nursery_start < vm->nursery_size) _closed = 0"));
    assert!(tagged_code.contains("memcpy(cage + _old, cage + _live, _prefix)"));
    let dir = TempDir::new("surviving_groups");
    let bin = dir.path().join("groups");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    let expected = (6000 - 1152 + 1..=6000).sum::<usize>();
    let out = Command::new(&bin).args(["--max-heap-mb", "16", "--stats"]).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected.to_string());
    assert!(!err.contains("major_gcs=0 "), "{err}");
}

#[test]
fn nested_forwarding_rechecks_child_and_parent_before_commit() {
    let source = r#"
        function make() { return function(){ this.init.apply(this, arguments); }; }
        var C = make(), Parent = make(), ns = {Child:C};
        C.prototype = {init:function(x,y){ this.x=x; this.y=y; }};
        Parent.prototype = {init:function(x){ this.child = new ns.Child(x,0); }};
        function use(P) {
            var n=0;
            for (var i=0;i<64;i++) {
                var a=new P(i), b=new P(i);
                a.child.y++;
                n+=b.child.x+b.child.y;
            }
            print(n);
        }
        use(Parent);
        C.prototype.init=function(x,y){this.x=y; this.y=x+3;};
        use(Parent);
        var calls=0;
        Object.defineProperty(Parent.prototype, "child", {
            set:function(v){calls++; this.saved=v;}, get:function(){return this.saved;}
        });
        use(Parent);
        Object.defineProperty(ns, "Child", {get:function(){calls++;return C;}});
        use(Parent);
        print(calls);
    "#;
    let ibc = compile_source(source, &CompileOptions {
        is_script: true, ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("nested initializer"));
    let (expected, _) = run_interpreted(&ibc);
    let dir = TempDir::new("nested_forward");
    let bin = dir.path().join("nested");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for stress in [false,true] {
        let mut cmd = Command::new(&bin);
        if stress { cmd.env("IBEX_GC_STRESS","1"); }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    }
}

#[test]
fn property_loop_resumes_after_stores_and_keeps_fuel() {
    let source = r#"
        function reverse(head, limit) {
            var prev=null, cur=head;
            while (true) {
                if (!cur) break;
                if (cur.value > limit) break;
                if (cur.next && cur.next.value > limit) break;
                var next=cur.next;
                cur.next=prev;
                cur.prev=next;
                if (cur.value > limit) break;
                prev=cur;
                cur=next;
            }
            return prev;
        }
        var a=null, hits=0, keep;
        for(var i=0;i<60;i++){
            var n=i%2 ? {value:i+.25,next:a,prev:null} : {value:i+.25,prev:null,next:a};
            if(i==32) keep=n;
            a=n;
        }
        for(var j=0;j<20;j++) a=reverse(a,100.5);
        var frac={value:0.5,next:{value:0.875,next:null,prev:null},prev:null};
        print(reverse(frac,0.75)===null,reverse(frac,1).value);
        var edge={value:NaN,next:{value:-0,next:null,prev:null},prev:null};
        var reversed=reverse(edge,0);
        print(1/reversed.value, reversed.next.value);
        var coerced=0;
        var limit={valueOf:function(){coerced++;return Infinity;}};
        print(reverse(reversed,limit)===edge,coerced);
        Object.defineProperty(keep,"prev",{set:function(v){hits++;this.saved=v;}});
        a=reverse(a,100.5);
        print(a.value,a.next.value,hits,keep.saved.value,keep.next.value);
        Object.defineProperty(keep,"value",{get:function(){hits++;return 32.25;}});
        a=reverse(a,100.5);
        print(a.value,a.next.value,hits,keep.saved.value,keep.next.value);

        function attach(tail, cur) {
            var next;
            while (true) {
                if (!cur) break;
                next=cur.next;
                cur.prev=tail;
                tail.next=cur;
                if (!tail.next) break;
                tail=cur;
                cur=next;
            }
            return tail;
        }
        var setterHits=0;
        function link(head) {
            var first={next:null,prev:null}, last={next:null,prev:null};
            first.next=last;
            var end=attach(head,first);
            print(head.next===first,first.prev===head,end===last,last.prev===first,setterHits);
        }
        for(var i=0;i<8;i++) link({value:i});
        var shadow={value:0};
        Object.defineProperty(shadow,"next",{
            get:function(){return this.saved;},
            set:function(v){setterHits++;this.saved=v;}
        });
        link(shadow);
    "#;
    let ibc = compile_ts(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("cached property loop"));
    assert!(code.contains("double field_input_"));
    assert!(code.contains("double field_num_"));
    assert!(code.contains("if (sv_is_fraction(sv)) field_num_"));
    assert!(code.contains("slot = e->slot; memcpy(o + OFF_HDR_EXTRA"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("property_loop");
    let bin = dir.path().join("loop");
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
    for (step, stress) in [
        (None, false),
        (Some("1"), false),
        (Some("17"), false),
        (None, true),
    ] {
        let mut cmd = Command::new(&bin);
        if let Some(step) = step {
            cmd.args(["--step-fuel", step]);
        }
        if stress {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let out = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
        assert_eq!(parse_fuel(&err).0, fuel);
    }
}

#[test]
fn forwarding_numeric_defaults_recheck_transitions_and_nan() {
    let source = r#"
        function make() {return function(){this.init.apply(this,arguments);};}
        var A=make(), B=make(), C=make(), calls=0;
        A.prototype={init:function(x,y,z){x=x||0;y=y||0;z=z||0;this.x=x;this.y=y;this.z=z;}};
        B.prototype={init:function(x,y,z){this.x=x||0;this.y=y||0;this.z=z||0;}};
        C.prototype={init:function(x,y,z){this.x=x?x:0;this.y=y?y:0;this.z=z?z:0;}};
        function exercise(C) {
            var n=0;
            for(var i=1;i<=200;i++){
                var a=new C(i+0.125,-i,i);
                n+=a.x+a.y+a.z;
            }
            var b=new C(-0,0/0,1/0), c=new C("x",false,null);
            print(n,1/b.x,1/b.y,b.z,c.x,c.y,c.z);
        }
        exercise(A);exercise(B);exercise(C);
        Object.defineProperty(A.prototype,"z",{
            get:function(){return this.other;},
            set:function(v){calls++; this.other=v;}
        });
        exercise(A); print(calls);
    "#;
    let ibc = compile_ts(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.matches("numeric = argc == 3u").count() >= 3);
    let (expected, _) = run_interpreted(&ibc);
    let dir = TempDir::new("ctor_numeric");
    let bin = dir.path().join("numeric");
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
    for stress in [true, false] {
        let mut cmd = Command::new(&bin);
        if stress {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    }
}


#[test]
fn scalar_receiver_rechecks_methods_and_getters() {
    let source = r#"
        function make(){return function(){this.init.apply(this,arguments);};}
        var Root={N:{Vec:make()}}, calls=0, Ops={sqrt:Math.sqrt};
        Root.N.Vec.prototype={
         init:function(x,y){this.x=x?x:0;this.y=y?y:0;},
         mix:function(a,b){return new Root.N.Vec(a.x-b.x,a.y-b.y);},
         norm:function(){return Ops.sqrt(this.x*this.x+this.y*this.y);},
         unit:function(){var n=this.norm();return new Root.N.Vec(this.x/n,this.y/n);},
         scale:function(a,b){var v=new Root.N.Vec(0,0);v.x=a.x*b;v.y=a.y*b;return v;},
         rotate:function(v){return new Root.N.Vec(-this.x*v.y,this.y*v.x);},
         combine:function(v){return this.x*v.x+this.y*v.y;}
        };
        function nested(a,b,k) {
            return Root.N.Vec.prototype.mix(a,Root.N.Vec.prototype.scale(b,k));
        }
        function pair(u,w){
         var z=Root.N.Vec.prototype.mix(u.a,w.a);
         var q=z.combine(u.dir);
         var t=z.combine(z);
         return q+t;
        }
        var a=new Root.N.Vec(2.5,5), b=new Root.N.Vec(1,2.25);
        var u={a:a,dir:b}, w={a:b};
        function composed(a,b,k) {
            return Root.N.Vec.prototype.mix(a,Root.N.Vec.prototype.mix(b,Root.N.Vec.prototype.scale(a,k)));
        }
        function projected(u,w) {
            var p=new Root.N.Vec(u.a.x,u.a.y);
            var q=p.rotate(w.a);
            var x=u.dir.combine(p);
            var y=u.dir.combine(q);
            return x+y;
        }
        function projections() {
            var sum=0;
            for(var i=0;i<80;i++)sum+=projected(u,w);
            print(sum,calls);
        }
        projections();
        var rotate=Root.N.Vec.prototype.rotate;
        Root.N.Vec.prototype.rotate=function(v){calls++;return v;};
        projections();
        Root.N.Vec.prototype.rotate=rotate;
        function exerciseNested(a,b,k) {
            var sum=0;
            for(var i=0;i<80;i++){
                var chain=composed(a,b,k);
                sum+=chain.x+chain.y;
                var v=nested(a,b,k);
                sum+=v.x+v.y;
            }
            print(sum,calls);
        }
        exerciseNested(a,b,0.875);
        exerciseNested(a,b,NaN);
        exerciseNested(a,b,-0);
        exerciseNested({get x(){calls++;return 0.125;},y:1},b,0.1);
        var original=Root.N.Vec.prototype.scale;
        Root.N.Vec.prototype.scale=function(a,b){calls++;return a;};
        exerciseNested(a,b,2);
        Root.N.Vec.prototype.scale=original;
        function exercise(){var sum=0;for(var i=0;i<100;i++)sum+=pair(u,w);print(sum,calls);}
        exercise();
        function scale(a) {
            var sum=0;
            for(var i=1;i<=100;i++){
                var v=Root.N.Vec.prototype.scale(a,i);
                sum+=v.x+v.y;
            }
            print(sum,calls);
        }
        scale(a);
        scale({x:2.5,get y(){calls++;return 5;}});
        scale({x:{valueOf:function(){calls++;return 3;}},y:-0});
        scale({x:NaN,y:Infinity});
        function normalized(a,b){
            var v=Root.N.Vec.prototype.mix(a,b);
            var out=v.unit();
            return out.x+out.y;
        }
        function check(){var sum=0;for(var i=0;i<100;i++)sum+=normalized(a,b);print(sum,calls);}
        check();
        var sqrt=Math.sqrt;
        Ops.sqrt=function(x){calls++;return 2;};
        check();
        Ops.sqrt=sqrt;
        check();
        Root.N.Vec.prototype.norm=function(){calls++;return 1;};
        check();
        var old=Root.N.Vec.prototype.combine;
        Root.N.Vec.prototype.combine=function(v){calls++;return v.y;};
        exercise();
        Root.N.Vec.prototype.combine=old;
        exercise();
        Object.defineProperty(u,'dir',{get:function(){calls++;return b;}});
        projections();
        exercise();
        Root.N.Vec.prototype.combine=function(v){calls++;return v.x;};
        exercise();
    "#;
    let ibc = compile_source(source, &CompileOptions {
        is_script: true, ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("three scalar factories"));
    assert!(code.contains("paired scalar arguments"));
    assert!(code.contains("scalar numeric receiver"));
    assert!(code.contains("scalar factory argument"));
    assert!(code.contains("numeric factory"));
    assert!(code.contains("budget-=7u; goto scalar_done_"));
    let (expected, _) = run_interpreted(&ibc);
    let dir = TempDir::new("scalar_receiver");
    let bin = dir.path().join("numeric");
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
    for stress in [true, false] {
        let mut cmd = Command::new(&bin);
        if stress {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    }
}

#[test]
fn argument_fold_and_captures_preserve_aliases_and_fallback() {
    let source = r#"
        function Link(value,next){this.value=value;this.next=next;}
        function build(){
            var result=null;
            var input=arguments;
            for(var i=input.length-1;i>=0;i--)
                result=new Link(input[i],result);
            return result;
        }
        function capture(x,y,z) {
            var a=x, b=y, c=z;
            return function(delta) { a+=delta; b++; c--; return a+b+c+x+y+z; };
        }
        function makeWide() {
            var next = function(a,b,c,d,e,f,g,h,i) {
                return [a.value, i.value, b+c+d+e+f+g+h];
            };
            return function(a,i,replace) {
                if (replace) next = function() { return arguments[8].value; };
                return next(a,1,2,3,4,5,6,7,i);
            };
        }
        var wide=makeWide();
        print(wide({value:5},{value:13},false),wide(null,{value:21},true));
        var a=capture(1,2,3), b=capture(1.25,4,5);
        var total=0;
        for(var i=0;i<200;i++){
            var h=build(i,-0,i+0.125,null);
            total+=h.value+h.next.next.value+a(1)+b(2);
        }
        print(total,1/h.next.value,h.next.next.next.next,build());
        var original=Link,calls=0;
        Link=function(v,next){calls++; this.next=next; this.value=2*v;};
        print(build(4,5,6).next.value,calls);
        Link=original;
        Object.defineProperty(Link.prototype,'value',{
            set:function(v){calls++;this.other=v;},get:function(){return this.other;}
        });
        print(build(7,8,9).next.value,calls);
    "#;
    let ibc=compile_source(source,&CompileOptions{is_script:true,..Default::default()}).unwrap();
    let code=ibex_aot::emit_c_module(&ibc).unwrap();
    for marker in ["direct argument fold","grouped capture cells","grouped closure captures","_nr[8u] = r"] {
        assert!(code.contains(marker),"{marker}");
    }
    let (expected,_)=run_interpreted(&ibc);
    let dir=TempDir::new("capture_groups");
    let bin=dir.path().join("groups");
    compile_aot_binary(&ibc,&bin,&CompileAotOptions{
        rt_lib_path:Some(ensure_aot_rt_lib()),ubsan:true,..Default::default()
    }).unwrap();
    for args in [&[][..], &["--step-fuel", "7"][..], &["--step-fuel","1"][..]] {
        let mut cmd=Command::new(&bin);
        if args.last()==Some(&"1"){cmd.env("IBEX_GC_STRESS","1");}
        let result=cmd.args(args).output().unwrap();
        assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(),expected);
    }
}

#[test]
fn integer_predicates_recheck_masks_and_preserve_getters() {
    let source = r#"
        var mask=4, stop=2, hits=0;
        function Job(state){ this.state=state; }
        Job.prototype.blocked=function(){
            return (this.state & mask) != 0 || this.state == stop;
        };
        function check(job) {
            var count=0;
            for(var i=0;i<32;i++) if(job.blocked()) count++;
            print(count,hits);
        }
        var job=new Job(2);
        check(job);
        job.state=-8; mask=-8; check(job);
        mask=0; check(job);
        job.state=2.5; stop=2.5; check(job);
        job.state="2"; stop=2; check(job);
        job.state=4; mask={valueOf:function(){hits++;job.state=2;return 0;}};
        check(job);
        mask=4;
        Object.defineProperty(job,"state",{get:function(){return ++hits%2?0:2;}});
        check(job);
    "#;
    let ibc = compile_source(source, &CompileOptions { is_script:true, ..Default::default() }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("native integer predicate"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("integer_predicate");
    let bin = dir.path().join("main");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path:Some(ensure_aot_rt_lib()), ubsan:true, ..Default::default()
    }).unwrap();
    for step in [None, Some("7")] {
        let mut cmd=Command::new(&bin);
        if let Some(step)=step {cmd.args(["--step-fuel",step]).env("IBEX_GC_STRESS","1");}
        let result=cmd.arg("--print-fuel").output().unwrap();
        let err=String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(),"{err}");
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(),expected);
        assert_eq!(parse_fuel(&err).0,fuel);
    }
}

#[test]
fn nested_numeric_forwarding_preserves_defaults_and_lookup_effects() {
    let source = r#"
        function make() { return function(){this.init.apply(this, arguments);}; }
        var C=make(), P=make(), root={ns:{child:C}}, seen=0;
        C.prototype={init:function(x,y,z){this.x=x?x:0;this.y=y?y:0;this.z=z?z:0;}};
        P.prototype={init:function(){this.v=new root.ns.child(0,0,0);}};
        function check() {
            var n=0;
            for (var i=0;i<60;i++) {
                var a=new P(), b=new P();
                a.v.x=i;
                n+=a.v.x+b.v.x+b.v.y+b.v.z;
            }
            print(n,seen);
        }
        check();
        var mixed=new C(-0,NaN,0.125);
        print(1/mixed.x,1/mixed.y,mixed.z);
        root.ns.child=function(x,y,z){this.x=1;this.y=2;this.z=3;};
        check();
        Object.defineProperty(root.ns,"child",{get:function(){seen++;return C;}});
        check();
    "#;
    let ibc = compile_ts(source);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("if (!aot_scalar_object(cage,r["));
    assert!(code.contains("vals[n] = STAG_SMI"));
    let (expected, _) = run_interpreted(&ibc);
    let dir = TempDir::new("numeric_forward");
    let bin = dir.path().join("numeric");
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
    for stress in [false, true] {
        let mut cmd = Command::new(&bin);
        if stress {
            cmd.env("IBEX_GC_STRESS", "1").args(["--step-fuel", "11"]);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    }
}

#[test]
fn recursive_builder_rechecks_global_rebinding_and_fuel() {
    // Cross the large-module threshold so compact calls are the default.
    let mut source = String::from(
        r#"
        function Item(x, next) { this.x=x; this.next=next; }
        function build(n) {
            if (n === 0) return null;
            return new Item(n, build(n-1));
        }
        var original=build;
        print(build(16).next.x);
        function replacement(n) { return {x:n+100}; }
        build=replacement;
        print(original(16).next.x);
    "#,
    );
    for i in 0..100 {
        source.push_str(&format!("function pad{i}() {{return {i};}}\n"));
    }
    let ibc = compile_source(
        &source,
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("_cfm->aot_fn == ibex_aot_fn_"));
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("recursive_builder");
    let bin = dir.path().join("main");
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
    for stress in [false, true] {
        for step in [None, Some("1"), Some("7")] {
            let mut cmd = Command::new(&bin);
            if let Some(step) = step {
                cmd.args(["--step-fuel", step]);
            }
            cmd.env_remove("IBEX_GC_STRESS");
            if stress {
                cmd.env("IBEX_GC_STRESS", "1");
            }
            let result = cmd.arg("--print-fuel").output().unwrap();
            let err = String::from_utf8_lossy(&result.stderr);
            assert!(result.status.success(), "{err}");
            assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
            assert_eq!(
                parse_fuel(&err).0,
                fuel,
                "step={step:?} stress={stress} {err}"
            );
        }
    }
}

#[test]
fn recursive_entries_guard_null_and_recheck_prototypes() {
    let source = r#"
        function Node(v, next) { this.value=v; this.next=next; }
        function clone(x) {
            return x === null ? null : new Node(x.value, clone(x.next));
        }
        function same(x,y) {
            if (!(y instanceof Node)) return false;
            if (!(x instanceof Node)) return false;
            if (x.value !== y.value) return false;
            while (x.next !== null) {
                if (y.next === null || !same(x.next,y.next)) return false;
                x=x.next; y=y.next;
            }
            return y.next === null;
        }
        var a=new Node(1,new Node(2,null)), b=clone(a);
        for (var i=0;i<20;i++) print(same(a,b),same(a,{}),same(0,b));
        Node.prototype={};
        print(same(a,b),same(new Node(1,null),b));
    "#;
    let ibc = compile_source(source, &CompileOptions { is_script: true, ..Default::default() }).unwrap();
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    for marker in ["inline null base case", "shared instanceof guards"] {
        assert!(code.contains(marker), "{marker}");
    }
    let (expected, _) = run_interpreted(&ibc);
    let dir = TempDir::new("recursive_entries");
    let bin = dir.path().join("entry");
    compile_aot_binary(&ibc, &bin, &CompileAotOptions {
        rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default()
    }).unwrap();
    for args in [&[][..], &["--step-fuel", "1"][..]] {
        let result = Command::new(&bin).args(args).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
    }
}
