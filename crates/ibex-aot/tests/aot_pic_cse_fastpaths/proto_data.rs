use super::{compile_js, extract_fn_body, find_fn_id, verify_aot_parity};

#[test]
fn aot_pic_proto_data_inline_and_overflow_soundness() {
    // Exercises inline PIC_PROTO_INLINE and PIC_PROTO_OVERFLOW reads in emit_pic_get_probe:
    // mixed own/inherited 2-way sites, field shadowing, aliased CSE invalidation on add,
    // live prototype value writes (SMI and boxed double), structural mutations (delete,
    // intermediate shadowing, setPrototypeOf on prototype and receiver, data->getter
    // redefinition), inherited getters, Object.create(null) chains, and nursery holder
    // survival/invalidation under GC on the same IC site.
    let src = r#"
"use strict";
const nullRoot = Object.create(null);
nullRoot.p0 = 10;
for (let i = 1; i < 20; i++) nullRoot["p" + i] = i * 10;

const mid = Object.create(nullRoot);
mid.tag = 7;

function Node(id) { this.id = id; }
Node.prototype = Object.create(mid);
Node.prototype.left = null;
Node.prototype.right = 2;

// Keep readHot returning individual field values (never summing undefined into NaN).
function readHot(o) {
  return String(o.left) + "," + String(o.right) + "," + String(o.tag) + "," + String(o.p0) + "," + String(o.p17);
}
function readNull(o) {
  return String(o.missing) + "," + String(o.p0);
}
function readGetter(o) {
  return o.acc;
}
// Aliased PutById add between two inherited GetById reads in one block (CSE invalidation).
function aliasedShadow(a, b) {
  const first = a.right;
  b.right = 77;
  return first + a.right;
}
function readNurseryInline(c) {
  return c.a + c.b;
}
function readNurseryOverflow(c) {
  return c.a + c.k15;
}

let accCalls = 0;
Object.defineProperty(Node.prototype, "acc", {
  get() { accCalls++; return this.id + 100; },
  configurable: true,
});

const out = [];
// Keep n1 on the original warmed shape (entries[0]) throughout prototype mutations;
// n2 covers 2-way own+proto (entries[1]); nShadow tests receiver shadowing separately.
const n1 = new Node(1);
const n2 = new Node(2);
n2.left = 50;
n2.p17 = 500;
const nShadow = new Node(3);
const bare = Object.create(null);

// Warm up inline + overflow prototype reads and 2-way own/proto mix.
let warmGetter = 0;
let lastHot1 = "", lastHot2 = "", lastNull = "";
for (let i = 0; i < 30; i++) {
  lastHot1 = readHot(n1);
  lastHot2 = readHot(n2);
  lastNull = readNull(bare) + "/" + readNull(n1);
  warmGetter += readGetter(n1);
}
out.push(lastHot1, lastHot2, lastNull, warmGetter, accCalls);

// Live value overwrite on prototype (inline + overflow, SMI + boxed double).
Node.prototype.right = 12.5;
nullRoot.p17 = 175.25;
out.push(readHot(n1), readHot(n2));

// Receiver shadowing on a separate instance (leaves n1's warmed shape intact).
nShadow.right = 99;
out.push(readHot(nShadow), readHot(n1));

// Aliased CSE add test: warm with distinct objects, then alias a === b.
for (let i = 0; i < 10; i++) {
  const x = new Node(10 + i);
  const y = new Node(100 + i);
  if (aliasedShadow(x, y) !== 25) throw new Error("unexpected unaliased result");
}
const aliasObj = new Node(999);
out.push(aliasedShadow(aliasObj, aliasObj), aliasObj.right);

// Intermediate prototype shadows grandparent overflow slot (bumps proto_epoch).
mid.p17 = 333;
out.push(readHot(n1), readHot(n2));

// Delete on intermediate prototype falls back to nullRoot.p17 (dict transition + epoch bump).
delete mid.p17;
out.push(readHot(n1));

// Delete on direct prototype (dict transition + SV_EMPTY, bumps proto_epoch).
delete Node.prototype.left;
out.push(readHot(n1), readHot(n2));

// Redefine cached prototype data field into an accessor getter (bumps proto_epoch).
let p0Calls = 0;
Object.defineProperty(nullRoot, "p0", {
  get() { p0Calls++; return 777; },
  configurable: true,
});
out.push(readHot(n1), p0Calls);

// Object.setPrototypeOf on an intermediate prototype (n1 shape unchanged, bumps proto_epoch)
// and then on n1 itself.
const altBase = Object.create(null);
altBase.p0 = 11;
for (let i = 1; i < 20; i++) altBase["p" + i] = i * 2;
Object.setPrototypeOf(mid, altBase);
out.push(readHot(n1), readHot(n2));

const alt = Object.create(null);
alt.p0 = 1; alt.p17 = 2; alt.tag = 3; alt.left = 4; alt.right = 5;
Object.setPrototypeOf(n1, alt);
out.push(readHot(n1));

// Reuse a single IC site on the same child before and after nursery-filling GC pressure.
// Allocate child first and attach a fresh literal prototype via setPrototypeOf so the holder
// remains in the nursery even under gc_stress; keep loop <= 2 iterations so both shapes sit
// in the 2-way inline entries[0..1].
let nurserySum = 0;
for (let i = 0; i < 2; i++) {
  const child = {};
  const np = { a: i + 3, b: i + 7 };
  Object.setPrototypeOf(child, np);
  nurserySum += readNurseryInline(child);
  const trash = [];
  for (let t = 0; t < 4096; t++) trash.push({ x: i + t, y: t * 2 });
  nurserySum += readNurseryInline(child) + (trash.length & 1);
}
for (let i = 0; i < 2; i++) {
  const np = { a: i, b: i + 1 };
  for (let j = 0; j < 18; j++) np["k" + j] = j + i;
  const child = Object.create(np);
  nurserySum += readNurseryOverflow(child);
  const trash = [];
  for (let t = 0; t < 4096; t++) trash.push({ x: i + t, y: t * 2 });
  nurserySum += readNurseryOverflow(child) + (trash.length & 1);
}
out.push(nurserySum);
console.log(out.join("|"));
"#;
    let ibc = compile_js(src);
    let c_src = verify_aot_parity("pic_proto_data", src, 19);
    // Verify generic-probe emission (not OOL/fast-leaf bypass) for the test functions.
    let read_hot_body = extract_fn_body(&c_src, find_fn_id(&ibc, "readHot"));
    assert!(
        read_hot_body.contains("PIC_PROTO_INLINE && (_ke >> 8)"),
        "expected readHot to compile with generic inline PIC_PROTO_INLINE probe"
    );
    assert!(
        read_hot_body.contains("PIC_PROTO_OVERFLOW && (_ke >> 8)"),
        "expected readHot to compile with generic inline PIC_PROTO_OVERFLOW probe"
    );
    let aliased_body = extract_fn_body(&c_src, find_fn_id(&ibc, "aliasedShadow"));
    assert!(
        aliased_body.contains("PIC_PROTO_INLINE && (_ke >> 8)")
            && aliased_body.contains("_cse_hdr_0")
            && aliased_body.contains("PIC_ADD_INLINE"),
        "expected aliasedShadow to emit generic PIC_PROTO_INLINE probe with CSE and PIC_ADD_INLINE"
    );
}

#[test]
fn private_literal_fields_end_at_escape_and_redefinition() {
    let source = r#"
"use strict";
function value(n) { return n + 0.125; }
function local(n, flag) {
  const box = {x: n, y: null};
  if (flag) box.x = value(n);
  else box.x = n + 1;
  box.y = {v: n};
  return box.x + box.y.v;
}
function replace(box) {
  Object.defineProperty(box, "x", {get() { return 73; }});
}
function escaped(flag) {
  const box = {x: 2};
  if (flag) replace(box);
  return box.x;
}
function handler() {
  const box = {x: 2};
  const trap = new Proxy({}, {set(_, k, v) { replace(v); throw 1; }});
  try { trap.x = box; } catch (_) { return box.x; }
}
function viaAlias(flag) {
  const box = {x: 1};
  const other = {ref: box};
  if (flag) Object.freeze(other.ref);
  box.x = 9;
  return box.x;
}
function loop() {
  const box = {x: 5};
  let sum = 0;
  for (let i = 0; i < 3; i++) {
    sum += box.x;
    if (i === 0) replace(box);
  }
  return sum;
}
for (let i = 0; i < 8; ++i) print(local(i, i & 1), escaped(i & 1), loop());
print(viaAlias(false), handler());
try { viaAlias(true); } catch (e) { print(e instanceof TypeError); }
"#;
    let c = verify_aot_parity("private_fields", source, 3);
    let ibc = compile_js(source);
    let body = |name| extract_fn_body(&c, find_fn_id(&ibc, name));
    assert!(body("local").contains("private literal load"));
    assert!(body("local").contains("private literal store"));
    assert!(body("local").contains("private slot initialization"));
    for name in ["escaped", "viaAlias", "loop", "handler"] {
        assert!(!body(name).contains("private literal "), "{name}");
    }
}

#[test]
fn wide_push_checks_the_resolved_method_and_receiver() {
    let source = r#"
function append(a, x) { return a.push("a", x, 3, 4, "end"); }
function text(a, x) { return a.push("a", "ą", "😀", "d", x); }
const pieces = [];
let sum = 0;
for (let i = 0; i < 80; ++i) sum += text(pieces, i === 51 ? 99 : "end");
console.log(sum, pieces.length, pieces.slice(250, 262).join("|"));
console.log(text({ push(...xs) { return xs.join(""); } }, "custom"));
try { text(Object.freeze(pieces), "test"); } catch (e) { console.log(e.name); }
function many(a) { return a.push(1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16); }
const a = [], b = [];
console.log(many(a), a.join(","));
console.log(append(a, 2), append(a, { k: 7 }), JSON.stringify(a));
console.log(append({ push: Array.prototype.push.bind(b, 0) }, 1), b.join(":"));
console.log(append({ push(...xs) { return xs[1]; } }, "custom"));
let reads = 0;
const o = { get push() { reads++; return Array.prototype.push; }, length: 1 };
console.log(append(o, "generic"), o[2], reads);
try { append(Object.freeze([]), 2); } catch (e) { console.log(e.name); }
"#;
    let c = verify_aot_parity("wide_push", source, 3);
    let ibc = compile_js(source);
    for name in ["append", "many", "text"] {
        let body = extract_fn_body(&c, find_fn_id(&ibc, name));
        assert!(body.contains("aot_push_strings(vm, cage,"));
        assert!(body.contains("ibex_try_call_native_fast(vm, cage, BID_ARRAY_PUSH,"));
    }
}

#[test]
fn compact_collection_calls_check_the_live_functions() {
    let source = r#"
const a = [], m = new Map([["x", 4]]);
m.x = 1;
const has = Object.prototype.hasOwnProperty;
console.log(a.push(1, "x", null, 2), a.push(3), a.join(":"));
console.log(m.get("x"), m.get("missing"), has.call(m, "x"), has.call(m, "missing"));
console.log(has.bind({}).call(m,"x"), ({call(){return true;}}).call(m, "x"));
console.log(has.call(m, { toString() { return "x"; } }));
try { Object.freeze([]).push(1,2,3,4); } catch (e) { console.log(e.name); }
"#;
    let c = verify_aot_parity("compact_collections", source, 5);
    assert!(c.contains("ibex_try_call_native_or_cap_fast(vm, cage, _cv, _tv, _na, 4u"));
}

#[test]
fn aot_named_field_decode_tracks_slot_values() {
    let c = verify_aot_parity("named_field_decode", r#"
function read(o) { return o.value; }
const proto = { value: null }, inherited = Object.create(proto), own = { value: null };
const values = [{}, -123456, "abc", undefined, null, false, true, Symbol("s"), 4n, -0, 0.125, NaN];
let n = 0;
for (let i = 0; i < 48; ++i) {
    const v = values[i % values.length];
    own.value = proto.value = v;
    if (Object.is(read(own), v) && Object.is(read(inherited), v)) ++n;
}
print(n);
"#, 7);
    assert!(c.contains("_gv = aot_unpack_field(cage, _sv);"));
}

#[test]
fn string_code_unit_leaf_checks_live_method_before_reading() {
    let source = r#"
function unit(s, i) { return s.charCodeAt(i); }
function test() {
  let count = 0;
  for (let j = 0; j < 5; j++) print(unit("ab", j % 2), unit("☃😀", 1));
  print(unit("abc", 1.8), unit("abc", -0.5), unit("", 0), unit("xyz", NaN));
  print(unit("ä".repeat(1024), 511), unit("雪".repeat(600), 321));
  const saved = String.prototype.charCodeAt;
  const holder = { charCodeAt: saved.bind("Z") };
  const bound = unit(holder, 0);
  holder.charCodeAt = function(i) { count++; return 700 + i; };
  const replaced = unit(holder, 2);
  const custom = unit({get charCodeAt() { count++; return () => 55; }}, 1);
  print(bound, replaced, custom, count, unit("abc", 2));
}
test();
"#;
    let c = verify_aot_parity("unit_leaf", source, 5);
    let id = find_fn_id(&compile_js(source), "unit");
    assert!(c.contains(&format!("ibex_aot_fast_leaf_{id}(")));
    assert!(c.contains("if (!ibex_aot_char_code_at("));
}

#[test]
fn literal_dispatch_preserves_source_order_and_fallbacks() {
    let source = r#"
function select(key) {
    if (key === "a" || key === "b") return 1;
    if (key === "blue") return 2;
    if (key === "blur") return 3;
    if (key === "b\x00ue") return 4;
    if (key === "blue") return 5;
    if (key === "other") return 6;
    return 7;
}
const inputs = ["none","blur","blue","b\x00ue","b","a","other","",null,37,
                "☃","☃blue".slice(1),"xxx".repeat(512),{toString(){throw 1;}}];
for (let i=0; i<3; i++)
    for (let k=0; k<inputs.length; k++) print(select(inputs[k]));
"#;
    let c = verify_aot_parity("literal_dispatch", source, 7);
    let id = find_fn_id(&compile_js(source), "select");
    let body = extract_fn_body(&c, id);
    assert!(body.contains("/* literal dispatch */"));
    assert!(body.contains("inline_str_strict_eq"));
}

#[test]
fn enumerated_keys_recheck_receivers_and_mutations() {
    let source = r#"
function copy(input, remove) {
  let out = "";
  for (const k in input) {
    if (remove && k === "x") delete input.y;
    out += k + input[k];
  }
  return out;
}
function membership(keys, index, input) { return keys[index] in input; }
let reads = 0;
for (let i=0; i<10; i++) {
  const x = {x: 1, y: 2, get z(){ reads++; return 3; }};
  const keys = Object.keys(x);
  print(copy(x, false), membership(keys, 1, x), copy(x, true), membership(keys, 1, x));
  print(membership(["missing", "x"], 1, x), membership(["missing"], 0, x));
}
let child = Object.create({ inherited: 4 });
child.own = 3;
print(copy(child, false), reads);
print(membership({get 0(){reads++; return "own";}}, 0, child), reads);
"#;
    let c = verify_aot_parity("enumerated_keys", source, 5);
    let id = find_fn_id(&compile_js(source), "copy");
    assert!(extract_fn_body(&c, id).contains("ibex_aot_enum_key("));
}

#[test]
fn private_field_comparison_reuses_only_an_unmodified_read() {
    let source = r#"
function select(s, alter) {
  const box = {tag:s};
  if (alter) box.tag = "green";
  if (box.tag === "red" || box.tag === "blue") return 1;
  return 0;
}
function changed(s) {
  const box = {tag:s};
  if (box.tag === "red") return 1;
  box.tag = "blue";
  return box.tag === "blue";
}
function external(box) { return box.tag === "red" || box.tag === "blue"; }
for (const s of ["red", "blue", "green", "雪", 1, null]) print(select(s, false), select(s, true), changed(s));
let reads = 0;
print(external({get tag() { return ++reads === 2 ? "blue" : "green"; }}), reads);
"#;
    let c = verify_aot_parity("private_compare", source, 1);
    let ibc = compile_js(source);
    let body = |name| extract_fn_body(&c, find_fn_id(&ibc, name));
    let marker = "reuse private literal load";
    assert!(body("select").contains(marker));
    for name in ["changed", "external"] {
        assert!(!body(name).contains(marker));
    }
}

#[test]
fn literal_dispatch_follows_private_field_reads_only() {
    let source = r#"
function classify(value, other) {
    const record = {kind: value, other: other};
    if (Math.abs(1) !== 1) return 0;
    if (record.kind === "red" || record.kind === "rose") return 1;
    if (record.kind === "gold") return 2;
    if (record.kind === "green") return 3;
    if (record.other === "black") return 4;
    return 5;
}
function observe(record) {
    if (record.kind === "red") return 1;
    if (record.kind === "rose") return 2;
    if (record.kind === "gold") return 3;
    if (record.kind === "green") return 4;
    return 5;
}
let reads = 0;
const dynamic = {get kind() { return ++reads % 4 === 0 ? "green" : "grey"; }};
for (let i=0; i<4; i++) {
    for (const k of ["red","rose","gold","green","black",null,37,"☃"]) {
        print(classify(k, "black"), classify(k, "white"));
    }
    print(observe(dynamic), reads);
}
"#;
    let c = verify_aot_parity("literal_fields", source, 7);
    let module = compile_js(source);
    let body = extract_fn_body(&c, find_fn_id(&module, "classify"));
    assert!(body.contains("/* literal dispatch */"));
    let body = extract_fn_body(&c, find_fn_id(&module, "observe"));
    assert!(!body.contains("/* literal dispatch */"));
}

#[test]
fn string_push_checks_storage_receiver_and_resolved_method() {
    let source = r#"
function append(a, value) { return a.push(value); }
const a = ["seed"];
for (let i=0; i<20; ++i) print(append(a, "tag" + i));
print(a.join(","), append(a, 2), append(a, null));
const b = ["first"];
print(append({push: Array.prototype.push.bind(b)}, "bound"), b.join(","));
print(append({push(x) { return "custom" + x; }}, "tag"));
let reads = 0;
const obj = {length: 0, get push() { reads++; return Array.prototype.push; }};
print(append(obj, "text"), obj[0], reads);
try { append(Object.freeze(["fixed"]), "no"); } catch (e) { print(e.name); }
const c = ["item"];
Object.defineProperty(c, "length", {writable: false});
try { append(c, "no"); } catch (e) { print(e.name, c.length); }
"#;
    let c = verify_aot_parity("string_push", source, 3);
    let body = extract_fn_body(&c, find_fn_id(&compile_js(source), "append"));
    assert!(body.contains("aot_push_string("));
}
