// @ref LLP 0004#property-loops-2026-12-12 — a stored link can change the
// next step if the previous receiver and the cursor alias.
#[test]
fn traversal_forwards_links_across_aliases_and_setter_bailout() {
    super::check_program(
        r#"
        function walk(cur,tail,end) {
            while(true) {
                if(!cur.next) break;
                tail.next=end;
                tail=cur;
                cur=cur.next;
            }
            return cur.key;
        }
        var end={next:null,key:7}, other={next:null,key:4};
        var a={next:other,key:2}, b={next:null,key:3};
        for(var i=0;i<80;i++) walk(a,b,end);
        print(walk(a,b,end),walk(a,a,end),a.next.key);
        var calls=0;
        Object.defineProperty(b,'next',{set:function(n){calls++;a.next=other;}});
        print(walk(a,b,end),calls);
        Object.defineProperty(a,'next',{get:function(){calls++;return other;}});
        print(walk(a,end,other),calls);
        "#,
        &["/* forwarded link */"],
    );
}

#[test]
fn lazy_private_cells_and_varargs_unwind_under_nursery_pressure() {
    super::check_program(
        r#"
        function Box(a, b) { this.a = a; this.b = b; }
        function run(n) {
            var acc = 0, fns = new Array(32), fn_i = 0;
            function step(k) {
                var cell = k;
                function inner() {
                    var rest = arguments;
                    var local = cell;
                    if (local === false || local === null || local === undefined) return 0;
                    // Allocate in nursery across a live virtual-arguments frame and a lazy cell.
                    var pad = new Box(rest[0], rest[1]);
                    return pad.a + pad.b + local;
                }
                for (var i = 0; i < 6; i++) {
                    cell = cell + 1;
                    acc += inner(i, 1);
                }
                if ((k & 31) === 0) {
                    fns[fn_i] = function () { return cell; };
                    fn_i = fn_i + 1;
                }
            }
            for (var j = 0; j < n; j++) step(j);
            var sum = 0;
            for (var m = 0; m < fn_i; m++) sum += fns[m]();
            return acc + sum;
        }
        print(run(500));
        "#,
        &["ty_push_lazy", "ty_flush_lazy", "ibex_aot_ty_fix_varargs"],
    );
}

#[test]
fn certified_smi_overflow_and_polymorphic_shape_dispatch() {
    super::check_program(
        r#"
        function A(v) { this.v = v; }
        A.prototype.step = function () { this.v++; return this.v; };
        function B(v) { this.v = v; }
        B.prototype.step = function () { this.v += 2; return this.v; };
        function Node(next, w) { this.next = next; this.w = w; }
        Node.prototype.run = function () { this.w.step(); return this.next; };
        function Driver() { this.cur = null; this.sum = 0; }
        Driver.prototype.go = function () {
            while (this.cur != null) {
                var c = this.cur;
                this.sum++;
                this.cur = c.run();
            }
            return this.sum;
        };
        var a = new A(268435454), b = new B(268435454);
        var n1 = new Node(null, b), n0 = new Node(n1, a);
        var d = new Driver();
        d.cur = n0;
        print(d.go(), a.v, b.v);
        d.cur = n0;
        print(d.go(), a.v, b.v);
        "#,
        &["__builtin_add_overflow", "sid_=="],
    );
}

#[test]
fn typed_fast_traversal_delegates_and_materializes_mid_loop_bail() {
    let source = r#"
        function Tree() {}
        Tree.prototype.root = null;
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
        Tree.prototype.find = function (k) {
            if (this.isEmpty()) return null;
            this.splay(k);
            return this.root.key == k ? this.root : null;
        };
        var t = new Tree();
        var keys = [0.5, 0.25, 0.75, 0.125, 0.375, 0.625, 0.875, 0.0625, 0.9375];
        for (var i = 0; i < keys.length; i++) t.insert(keys[i], i);
        // 0-hop find + deep find in typed tier.
        print(t.find(0.9375).value, t.find(0.0625).value, t.find(0.5).value);
        for (var j = 0; j < 5000; j++) t.find(keys[j % keys.length]);
        print(t.find(0.5).value);
        // Force mid-loop post-mutation bail inside typed find via 3rd shape on deep leaf.
        var deep = t.root.left;
        while (deep.left) deep = deep.left;
        deep["ex" + "tra"] = 99;
        print(t.find(0.0625).extra);
        // Prototype default mutation -> fe_ty bails cleanly.
        Tree.Node.prototype["le" + "ft"] = 7;
        print(t.find(0.9375).value);
        Tree.Node.prototype["le" + "ft"] = null;
        // Constructor replacement -> ty_fast rejects cleanly.
        var calls = 0, old = Tree.Node;
        Tree["No" + "de"] = function (k, v) { calls++; this.key = k; this.value = v; };
        Tree.Node.prototype = old.prototype;
        print(t.find(0.25).value, calls);
        "#;
    super::check_program(
        source,
        &["_fe_ty_", "_fe_materialize_", "ty_fe_finish", "ibex_aot_refill_fuel(vm, budget, 4u)"],
    );
    // The whole-program emitter must preserve the specialized traversal
    // and its typed callers. A plain setter cannot populate a fresh sentinel.
    let (stable, _) = source.split_once("// Force mid-loop").unwrap();
    let bytes = super::compile_source(stable, &super::CompileOptions {
        is_script: true,
        ..Default::default()
    }).unwrap();
    let code = ibex_aot::emit_c_module_with_options(&bytes, &ibex_aot::EmitOptions {
        whole: true,
        ..Default::default()
    }).unwrap();
    let (_, traversal) = code.split_once("int ibex_aot_fe_ty_").unwrap();
    let (id, _) = traversal.split_once('(').unwrap();
    let preserved = |id: &str| !code.contains(&format!("#define ty_root_{id} wh_root_"));
    assert!(preserved(id));
    // Both insert and find call the traversal. isEmpty remains eligible.
    let callers: Vec<_> = code.lines()
        .filter_map(|line| line.strip_prefix("static int32_t ty_root_"))
        .map(|s| s.split_once('(').unwrap().0)
        .collect();
    assert_eq!(callers.len(), 2);
    assert!(callers.into_iter().all(preserved));
    assert!(code.contains("#define ty_root_"));
}
