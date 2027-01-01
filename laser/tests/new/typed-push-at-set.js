// 1. k_push_more on typed compiled arrays (M_R, M_V, M_I32), G_ARRX (array with extra prop), frozen/sealed/non-extensible array, element that forces loosen()!
const out = [];
function pushMany(arr, items) {
  let last = 0;
  for (let i = 0; i < items.length; i++) last = arr.push(items[i]);
  return last + ":" + arr.length + ":" + arr[arr.length - 1];
}
const aInt = [1, 2, 3];
const aObj = [{ x: 1 }, { x: 2 }];
const aExtra = [10, 20];
aExtra.tag = "extra"; // promotes to G_ARRX!
const aMixed = [1, "two", { x: 3 }];
for (let i = 0; i < 40; i++) {
  pushMany(aInt, [i]);
  pushMany(aObj, [{ x: i }]);
  pushMany(aExtra, [i]);
  pushMany(aMixed, [i]);
}
out.push("int:" + aInt.length + ":" + aInt[aInt.length - 1]);
out.push("obj:" + aObj.length + ":" + aObj[aObj.length - 1].x);
out.push("extra:" + aExtra.length + ":" + aExtra.tag + ":" + aExtra[aExtra.length - 1]);
// Now push a string into aInt -> MUST trigger loosen() + deopt cleanly!
out.push("loosen:" + pushMany(aInt, ["boom"]));
// Frozen / non-extensible / length-readonly arrays MUST throw TypeError!
for (const [label, fn] of [
  ["frozen", () => { const a = Object.freeze([1, 2]); return a.push(3); }],
  ["sealed", () => { const a = Object.seal([1, 2]); return a.push(3); }],
  ["nonext", () => { const a = Object.preventExtensions([1, 2]); return a.push(3); }],
  ["lenro", () => { const a = [1, 2]; Object.defineProperty(a, "length", { writable: false }); return a.push(3); }],
]) {
  try { fn(); out.push(label + ":NO_THROW"); }
  catch (e) { out.push(label + ":" + e.name); }
}

// 2. k_at_more on typed arrays + edge indices (NaN, -0.5, 0.9, -1, out-of-bounds, holes)
function atAll(arr) {
  return [arr.at(0), arr.at(-1), arr.at(-2), arr.at(0.9), arr.at(-0.5), arr.at(NaN), arr.at(999), arr.at(-999)].map(v => typeof v === "object" && v ? v.x : String(v)).join(",");
}
const bObj = [{ x: 10 }, { x: 20 }, { x: 30 }];
const bInt = [100, 200, 300];
const bHole = [1, , 3];
for (let i = 0; i < 30; i++) { atAll(bObj); atAll(bInt); atAll(bHole); }
out.push("atObj:" + atAll(bObj));
out.push("atInt:" + atAll(bInt));
out.push("atHole:" + atAll(bHole));

// 3. k_set_more / k_add_more on compiled typed Map & Set, including type-widening loosen()!
const m = new Map();
const s = new Set();
function fillMS(m, s, k, v) { m.set(k, v); s.add(k); }
for (let i = 0; i < 30; i++) fillMS(m, s, "k" + i, i * 2);
out.push("ms1:" + m.size + ":" + m.get("k5") + ":" + s.size + ":" + s.has("k5"));
// Now insert unexpected key/value types -> must loosen cleanly!
fillMS(m, s, 42, "str");
fillMS(m, s, -0, "neg0");
out.push("ms2:" + m.size + ":" + m.get(42) + ":" + m.get(0) + ":" + s.has(0));

// 4. Proxy apply trap (plain handler, getter trap, revoked proxy, Reflect.apply, Function.prototype.apply)
function targetFn(a, b, c) { return a + ":" + b + ":" + c; }
const pPlain = new Proxy(targetFn, { apply(fn, th, args) { return "P:" + Reflect.apply(fn, th, args); } });
let trapGetterCalls = 0;
const pGetter = new Proxy(targetFn, { get apply() { trapGetterCalls++; return (fn, th, args) => "G:" + fn.apply(th, args); } });
const pNoTrap = new Proxy(targetFn, {});
const rev = Proxy.revocable(targetFn, { apply(fn, th, args) { return Reflect.apply(fn, th, args); } });
for (let i = 0; i < 30; i++) {
  pPlain(i, i + 1, i + 2);
  Reflect.apply(targetFn, null, [i, i + 1, i + 2]);
}
out.push("pPlain:" + pPlain(1, 2, 3));
out.push("pGetter:" + pGetter(4, 5, 6) + ":" + trapGetterCalls);
out.push("pNoTrap:" + pNoTrap(7, 8, 9));
rev.revoke();
try { rev.proxy(1, 2, 3); out.push("rev:NO_THROW"); }
catch (e) { out.push("rev:" + e.name); }

// 5. Missing args & extra args in compiled() clone dispatch
function varFn(a, b, c) { return String(a) + "|" + String(b) + "|" + String(c); }
const fns = [varFn, (a, b) => (a ?? 0) + (b ?? 10)];
for (let i = 0; i < 30; i++) {
  fns[0](i); fns[0](i, "x"); fns[0](i, "x", true); fns[0](i, "x", true, "extra");
  fns[1](i); fns[1](i, i + 1);
}
out.push("var1:" + fns[0](1));
out.push("var2:" + fns[0](1, 2));
out.push("var3:" + fns[0](1, 2, 3, 4));
out.push("var4:" + fns[1](5));
out.push("var5:" + fns[1](5, 6));

console.log(out.join("\n"));
