use super::*;

#[test]
fn aot_strided_array_bounds_and_alias_parity() {
    // Capture dimensions in cells. Aliasing requires the second read to observe
    // the first write. The short and fractional cases must use ordinary JS.
    let src = r#"
function grid(w, s) {
    var width = 0, stride = 0;
    function copy(x, y) {
        for (var i = 1; i <= width; i++) {
            x[i * stride] = -y[1 + i * stride];
            y[1 + i * stride] = x[i * stride];
        }
        console.log(i, x.join(","), y.join(","));
    }
    function indirect(x) {
        for (var i = 1; i <= width; i++)
            x[x[i] + stride] = i;
        console.log(x.join(","));
    }
    var a = [];
    for (var j = 0; j < 20; j++) a.push(j + 0.25);
    width = w; stride = s;
    copy(a, a);
    copy(a, [1.5, 2.5]);
    indirect([0, 3, 0, 1, 2, 0]);
}
grid(8, 2);
grid(4, 1.5);
grid(4, 0);
grid(0, 2);
"#;
    let c = verify_aot_parity("strided_array", src, 3);
    let ibc = compile_js(src);
    let copy = extract_fn_body(&c, find_fn_id(&ibc, "copy"));
    assert!(copy.contains("strided dense array loop"));
    let indirect = extract_fn_body(&c, find_fn_id(&ibc, "indirect"));
    assert!(!indirect.contains("strided dense array loop"));
}

#[test]
fn aot_native_array_tail_and_constructor_guards() {
    let src = r#"
function Stack(Factory) { this.items = new Factory(); }
function pushItem(x) { return this.items.push(x); }
function popItem() { return this.items.pop(); }
function postCall(x) { return this.items.push(x) + 1; }
Stack.prototype.add = pushItem;
Stack.prototype.take = popItem;
Stack.prototype.adjust = postCall;
function run() {
    for (var k = 0; k < 5; ++k) {
        var s = new Stack(Array);
        for (var i = 0; i < 10; ++i) s.add({n:i});
        console.log(s.take().n, s.add(0.25), s.take(), s.adjust(3), s.take(), s.items.length);
        s.items = [1.25, 2.5];
        console.log(s.add(-0), 1 / s.take(), s.take(), s.take(), s.take());
    }
    var a = new Stack(Array);
    Object.defineProperty(a.items, "push", { value: function(x) { return x * 2; } });
    Object.defineProperty(a.items, "pop", { value: function() { return 73; } });
    console.log(a.add(6), a.take(), a.items.length);
    a.items = Object.freeze([1]);
    try { a.add(42); } catch (e) { console.log(e.name); }
    try { a.take(); } catch (e) { console.log(e.name); }
    var b = new Stack(function() { this.replaced = true; });
    console.log(b.items.replaced);
}
run();
"#;
    let c = verify_aot_parity("native_array_tail", src, 3);
    let ibc = compile_js(src);
    let leaf = |name| format!("ibex_aot_fast_leaf_{}(", find_fn_id(&ibc, name));
    assert!(c.contains(&leaf("pushItem")));
    assert!(c.contains(&leaf("popItem")));
    assert!(!c.contains(&leaf("postCall")));
    assert!(c.contains(&format!("ibex_aot_fast_ctor_{}(", find_fn_id(&ibc, "Stack"))));
}

#[test]
fn aot_pic_proto_default_and_add_inline() {
    // Sites see a node before and after each field is added, read a prototype default, add
    // fields inline, and must notice the prototype changing.
    let src = r#"
"use strict";
function Node(k) { this.k = k; }
Node.prototype.left = null;
Node.prototype.right = null;
function link(a, b, c) { a.right = b; b.left = c; return (a.left === null ? 1 : 2) + (c.right === null ? 10 : 20); }
let s = 0;
for (let i = 0; i < 200; i++) {
  const a = new Node(i), b = new Node(i + 1), c = new Node(i + 2);
  if (i % 4 === 1) a.left = c;
  if (i % 4 === 2) c.right = a;
  if (i % 4 === 3) { b.right = a; b.left = c; }
  s += link(a, b, c) + link(b, c, a);
  if (i === 150) Node.prototype.left = 5;
}
console.log(s);
"#;
    let c_src = verify_aot_parity("pic_proto_default_add", src, 17);
    assert!(c_src.contains("PIC_PROTO_INLINE && (_ke >> 8)"));
    assert!(c_src.contains("_sl < _ic && aot_store_slot("));
}

#[test]
fn aot_pic_proto_overflow_method_and_header_reload_after_add() {
    // `this.root` is read again after `n.left = ...` grew another object (the shared header was
    // dropped), and `m11` sits in the prototype's overflow storage until it is replaced.
    let src = r#"
"use strict";
function Node(k) { this.k = k; }
Node.prototype.left = null;
function Tree() { this.size = 0; }
Tree.prototype.root = null;
Tree.prototype.m0 = function () { return 0; };
Tree.prototype.m1 = function () { return 1; };
Tree.prototype.m2 = function () { return 2; };
Tree.prototype.m3 = function () { return 3; };
Tree.prototype.m4 = function () { return 4; };
Tree.prototype.m5 = function () { return 5; };
Tree.prototype.m6 = function () { return 6; };
Tree.prototype.m7 = function () { return 7; };
Tree.prototype.m8 = function () { return 8; };
Tree.prototype.m9 = function () { return 9; };
Tree.prototype.m10 = function () { return 10; };
Tree.prototype.m11 = function () { return 11; };
Tree.prototype.insert = function (k) {
  const n = new Node(k);
  if (this.root !== null) { n.left = this.root; n.right = this.root.right; this.root.right = null; }
  this.root = n;
  this.size = this.size + 1;
  const f = this.m11;
  return f() + this.size + (this.root.left === null ? 0 : this.root.left.k);
};
const t = new Tree();
let s = 0;
for (let i = 0; i < 300; i++) {
  s += t.insert(i);
  if (i === 200) Tree.prototype.m11 = function () { return 1000; };
}
console.log(s);
"#;
    let c_src = verify_aot_parity("pic_proto_overflow_reload", src, 13);
    assert!(c_src.contains("PIC_PROTO_OVERFLOW && (_ke >> 8)"));
    assert!(c_src.contains("_cse_hdr_0 == 0u && (r"));
}
