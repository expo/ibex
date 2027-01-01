// Ordinary objects in compiled code: spreads that become records, reads past the end, stores and deletes.
const at = (l, i) => l[i]; let log = "";
const ta = new Uint8Array([7, 8]); const kinds = [[1, 2, 3], ["a", "b"], "text", ta, [{ x: 1 }], { 0: "zero", 5: "five", "-1": "minus" }];
function reads(shift) { let s = ""; for (const k of kinds) for (let i = -1; i < 6; i++) { const v = at(k, i + shift); s += v === undefined ? "." : typeof v === "object" ? "o" : v; } return s; }
for (let i = 0; i < 60; i++) { const s = reads(0); if (i % 30 === 0) log += s + "|" + reads(0.5) + "|"; }
Array.prototype[4] = "P4"; String.prototype[5] = "S5"; Object.prototype["-1"] = "M1";
log += reads(0) + "|"; for (let i = 0; i < 40; i++) reads(0); log += reads(0);
delete Array.prototype[4]; delete String.prototype[5]; delete Object.prototype["-1"]; log += "|" + reads(0); console.log(log);
// `{...props, name}`, where the result has some of a set of names.
function view(props) {
  const { label, state, disabled, ...rest } = props; const all = { ...rest, ref: props.id ?? null };
  if (label !== undefined) all.accessibilityLabel = label;
  if (state != null || disabled != null) all.accessibilityState = { busy: state?.busy, disabled: disabled ?? state?.disabled };
  if (all.style && all.style.length > 1) all.style = { flat: all.style.length };
  return all;
}
const inputs = [{ id: 1, label: "a", style: [1, 2] }, { id: 2, state: { busy: true } }, { testID: "t", disabled: true, style: [1] }, { id: 3, onPress() { return this.ref; }, label: "b", extra: { deep: [1] } }, Object.freeze({ id: 4, label: "c", "data-x": 1 })];
let n = 0, last = ""; for (let i = 0; i < 500; i++) { const v = view(inputs[i % 5]); n += Object.keys(v).length + (v.accessibilityState?.disabled ? 100 : 0) + (v.onPress ? v.onPress() : 0); if (i < 5) last += JSON.stringify(v); }
console.log(n, last);
// Stores by name to objects of many shapes.
const parsed = () => JSON.parse('[{"a":1,"b":2},{"b":1,"a":2,"c":3},{"c":1},{"z":1,"y":2,"x":3,"b":5}]');
function put(o, x) { o.b = x; o.size = x + 1; return o; }
for (let i = 0, s = ""; i < 40; i++) { const l = parsed(); for (const o of l) put(o, i); if (i > 37) console.log(JSON.stringify(l)); }
let seen = 0; class Base { set size(v) { seen += v; } get b() { return 1; } set b(v) { seen += 1000; } }
const child = Object.create(new Base()), fixed = Object.freeze({ b: 1 }), half = Object.defineProperty({ size: 1 }, "b", { value: 5, enumerable: true }), hidden = Object.defineProperty({}, "b", { value: 5, writable: true });
function tryPut(o) { "use strict"; try { put(o, 3); return "ok " + Object.keys(o) + o.b; } catch (e) { return e.name + o.b; } }
for (let i = 0; i < 3; i++) console.log([child, fixed, half, hidden].map(tryPut).join("; "), seen);
Object.defineProperty(Object.prototype, "size", { set(v) { seen -= v; }, configurable: true }); console.log(JSON.stringify(put({ q: 1 }, 5)), JSON.stringify(put(JSON.parse("{}"), 6)), seen); delete Object.prototype.size;
// Deletes of what is there, and of what is not.
const f = function () {}; f.k = 1; class K { static s = 1; m() {} } const inst = new K(); inst.p = 1;
function drop(o, k) { try { return delete o[k]; } catch (e) { return e.name; } }
for (let i = 0; i < 20; i++) { const t = [{ a: 1 }, JSON.parse('{"a":1,"b":2}'), f, K, inst, [1, 2], fixed]; const s = t.map((o) => [drop(o, "a"), drop(o, "k"), drop(o, "nothing"), Object.keys(o).join("")].join()).join(";"); if (i % 19 === 0) console.log(s); }
console.log(drop(fixed, "b"), drop([1], "length"), drop(f, "name"), f.name === "", drop(K, "prototype"));
// for-in over many kinds.
function names(o) { let s = ""; for (const k in o) s += k + ","; return s; }
class P { constructor() { this.own = 1; } } P.prototype.shared = 2; const arr = ["x", "y"]; arr.extra = 1;
for (let i = 0; i < 30; i++) { const s = [{ a: 1, b: 2 }, fixed, new P(), arr, "hi", Object.create({ up: 1 }, { me: { value: 1, enumerable: true } }), null, ta, inputs[i % 5], f].map(names).join("|"); if (i > 24) console.log(s); }
// for-in over nothing, and stores to what can also be a getter.
for (let i = 0; i < 10; i++) console.log([undefined, null, 5, true, { z: 1 }].map(names)[i % 5], i);
class Comp { constructor(p) { this.props = p; this.state = null; } }
const lazy = new Comp({ a: 1 }); Object.defineProperty(lazy, "props", { get() { return seen; }, set(v) { seen = v; }, configurable: true, enumerable: true });
const comps = [new Comp({ a: 2 }), lazy, new Comp(null)]; function mount(c, p, s) { c.props = p; c.state = s; return c; }
for (let i = 0; i < 30; i++) { const c = mount(comps[i % 3], i % 2 ? { a: i } : i, i % 4 ? { s: i } : undefined); if (i > 26) console.log(JSON.stringify(c), JSON.stringify(seen)); }
