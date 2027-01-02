// Edge cases for:
// 1. SET FORMED cache fix (writing existing property, changing form, non-writable proto, sealed/frozen, getter/setter on proto, overwriting with different types)
// 2. Bare special-header prototype cache in OP(GET): Map, Set, WeakMap, WeakSet, RegExp, DataView, ArrayBuffer, TypedArray — both bare AND after adding own properties / overriding method / mutating prototype!
// 3. js_pow fast paths: y = 2, 0.5, 1, 0, -1 across NaN, -0, +0, -Inf, +Inf, negative numbers, subnormals, large overflow
// 4. Inline TAGET in OP(GETI): Int8, Uint8, Uint8Clamped, Int16, Uint16, Int32, Uint32, Float32 (canonical NaN), Float64 (-0, NaN), out-of-bounds, negative index, fractional index, detached buffer!
// 5. Fast mega_get + getter ENTER: polymorphic formed objects, getters throwing, getters mutating prototype / epoch, getters on objects with own shadowing properties, getters on Map/Set/TypedArray/DataView, getters returning undefined, recursive getters!
// 6. Fast native dispatch (`NF_*`): push (normal, capacity growth, non-array this, frozen array, sealed array, array with prototype setter -> W.odd, 0 args, 2 args), pop (empty, hole, normal, non-array), isArray (array, subclass, plain obj, primitive, proxy over array, proxy over obj, revoked proxy!), charCodeAt (8-bit, 16-bit, OOB, negative, NaN, -0, fractional 1.9, string obj, non-string this, 0 args), Math.min/max (NaN, -0 vs +0, 0/1/3 args, non-num), Math.abs (-0, -Inf, NaN, non-num), Math.pow (all edges, non-2, 2, -0, NaN), DataView getUint8/setUint8 (bounds, negative, fractional, detached buffer, non-DataView, overflow wrap 257/-1/NaN/Inf)!

const out = [];
const log = (...a) => out.push(a.join(":"));

// 1. SET FORMED
{
  function make(a, b) { return { a, b }; }
  const x = make(1, 2), y = make(3, 4);
  function setA(o, v) { o.a = v; }
  for (let i = 0; i < 20; i++) { setA(x, i); setA(y, "s" + i); }
  log("set1", x.a, y.a);
  Object.freeze(x);
  let threw = false;
  try { setA(x, 99); } catch (e) { threw = true; }
  log("set2", threw, x.a);
  const z = { a: 1 };
  Object.defineProperty(z, "a", { set(v) { this._v = v * 2; }, get() { return this._v; } });
  setA(z, 21);
  log("set3", z.a);
  // Proto setter shadowing
  const p = { set k(v) { this._k = v + 1; } };
  const c = Object.create(p);
  function setK(o, v) { o.k = v; }
  setK({ k: 1 }, 5);
  setK(c, 10);
  log("set4", c._k);
}

// 2. Bare special-header prototype cache
{
  const m1 = new Map([["a", 1]]), m2 = new Map([["a", 2]]);
  const s1 = new Set([10]), s2 = new Set([20]);
  const r1 = /abc/g, r2 = /abc/g;
  const b1 = new ArrayBuffer(8), b2 = new ArrayBuffer(8);
  const v1 = new DataView(b1), v2 = new DataView(b2);
  v1.setUint8(0, 77); v2.setUint8(0, 88);
  const u1 = new Uint8Array(b1), u2 = new Uint8Array(b2);
  const getMap = m => m.get("a");
  const hasSet = s => s.has(10);
  const testRe = r => { r.lastIndex = 0; return r.test("abc"); };
  const getDv = v => v.getUint8(0);
  const subTa = u => u.subarray(0, 1)[0];
  const sliceBuf = b => b.slice(0, 2).byteLength;
  for (let i = 0; i < 10; i++) {
    getMap(m1); hasSet(s1); testRe(r1); getDv(v1); subTa(u1); sliceBuf(b1);
  }
  log("bare1", getMap(m1), getMap(m2), hasSet(s1), hasSet(s2), testRe(r1), getDv(v1), getDv(v2), subTa(u1), sliceBuf(b1));
  // Now add own shadowing methods on m2, s2, r2, v2, u2, b2!
  m2.get = () => 999;
  s2.has = () => "ownS";
  r2.test = () => "ownR";
  v2.getUint8 = () => 123;
  u2.subarray = () => [55];
  b2.slice = () => ({ byteLength: 42 });
  log("bare2", getMap(m1), getMap(m2), hasSet(s1), hasSet(s2), testRe(r1), testRe(r2), getDv(v1), getDv(v2), subTa(u1), subTa(u2), sliceBuf(b1), sliceBuf(b2));
  // Mutate Map.prototype.get -> epoch invalidation!
  const origGet = Map.prototype.get;
  Map.prototype.get = function(k) { return origGet.call(this, k) + 100; };
  log("bare3", getMap(m1), getMap(m2));
  Map.prototype.get = origGet;
  log("bare4", getMap(m1));
}

// 3. js_pow edge cases (via Math.pow and **)
{
  const xs = [0, -0, 1, -1, 2, -2, 0.5, -0.5, 9, Infinity, -Infinity, NaN, 1e200, 1e-200];
  const ys = [0, -0, 1, -1, 2, 0.5, -0.5, 3, Infinity, -Infinity, NaN];
  const fmt = v => Object.is(v, -0) ? "-0" : String(v);
  const fpow = Math.pow;
  let acc = [];
  for (const x of xs) {
    for (const y of ys) {
      const a = Math.pow(x, y);
      const b = fpow(x, y);
      const c = x ** y;
      if (!Object.is(a, b) || !Object.is(a, c)) log("pow_diff", fmt(x), fmt(y), fmt(a), fmt(b), fmt(c));
      acc.push(fmt(a));
    }
  }
  log("pow_ok", acc.length, acc[0], acc[15], acc[30], acc[acc.length - 1]);
  // Check exact -0 / -Inf / NaN with y = 2, 0.5, 1, 0, -1
  log("pow_sp", fmt(fpow(-0, 2)), fmt(fpow(-0, 0.5)), fmt(fpow(-Infinity, 0.5)), fmt(fpow(-Infinity, 2)), fmt(fpow(NaN, 0)), fmt(fpow(-0, 1)), fmt(fpow(-0, -1)), fmt(fpow(-Infinity, -1)));
}

// 4. TypedArray GETI edge cases
{
  const tas = [
    new Int8Array([-128, -1, 0, 127]),
    new Uint8Array([0, 1, 255]),
    new Uint8ClampedArray([0, 128, 255]),
    new Int16Array([-32768, 0, 32767]),
    new Uint16Array([0, 65535]),
    new Int32Array([-2147483648, 0, 2147483647]),
    new Uint32Array([0, 4294967295]),
    new Float32Array([-0, 0, 1.5, NaN, Infinity, -Infinity]),
    new Float64Array([-0, 0, 1.5, NaN, Infinity, -Infinity]),
  ];
  const at = (a, i) => a[i];
  const r = [];
  for (const a of tas) {
    for (const i of [0, 1, a.length - 1, a.length, -1, 1.5, -0]) {
      const v = at(a, i);
      r.push(Object.is(v, -0) ? "-0" : String(v));
    }
  }
  log("ta1", r.join(","));
  // Detached buffer
  const ab = new ArrayBuffer(16);
  const f64 = new Float64Array(ab);
  f64[0] = 42.5;
  const before = at(f64, 0);
  ab.transfer();
  log("ta_det", before, at(f64, 0));
}

// 5. Fast mega_get + getter ENTER
{
  class Base { get val() { return this.x * 10; } }
  class A extends Base { constructor(x) { super(); this.x = x; this.a = 1; } }
  class B extends Base { constructor(x) { super(); this.x = x; this.b = 2; } }
  class C extends Base { constructor(x) { super(); this.x = x; this.c = 3; } }
  class D extends Base { constructor(x) { super(); this.x = x; Object.defineProperty(this, 'val', { value: 777, configurable: true, writable: true }); } }
  const arr = [new A(1), new B(2), new C(3), new D(4)];
  const readVal = o => o.val;
  const readX = o => o.x;
  let sum = 0;
  for (let k = 0; k < 20; k++) for (const o of arr) sum += readVal(o) + readX(o);
  log("mega1", sum);
  // Getter that throws
  Object.defineProperty(Base.prototype, "boom", { get() { if (this.x === 2) throw new Error("gboom"); return this.x; }, configurable: true });
  const readBoom = o => o.boom;
  const br = [];
  for (const o of arr) { try { br.push(readBoom(o)); } catch (e) { br.push(e.message); } }
  log("mega2", br.join(","));
  // Mutate getter on prototype
  Object.defineProperty(Base.prototype, "val", { get() { return this.x * 100; }, configurable: true });
  log("mega3", readVal(arr[0]), readVal(arr[1]), readVal(arr[3]));
}

// 6. Fast native dispatch edge cases
{
  // push & pop
  const a = [1, 2];
  for (let i = 0; i < 40; i++) a.push(i);
  log("nat_push1", a.length, a[41], a.pop(), a.pop(), a.length);
  const empty = [];
  log("nat_pop_empty", empty.pop(), empty.length);
  const holey = [1, , 3]; holey.pop();
  log("nat_pop_hole", holey.pop(), holey.length);
  const frozen = Object.freeze([1]);
  let fthrew = false; try { frozen.push(2); } catch (e) { fthrew = true; }
  log("nat_push_frozen", fthrew);
  const al = { length: 1, 0: "a" };
  log("nat_push_like", Array.prototype.push.call(al, "b"), al[1], al.length);
  log("nat_push_multi", a.push(100, 200), a.push());

  // isArray
  const { proxy: rev, revoke } = Proxy.revocable([], {});
  const pArr = new Proxy([], {}), pObj = new Proxy({}, {});
  class SubArr extends Array {}
  const sub = new SubArr(1, 2);
  const isA = x => Array.isArray(x);
  const isAu = Array.isArray;
  log("nat_isa", isA([]), isA(sub), isA({}), isA(null), isA(undefined), isA(1), isA("x"), isA(pArr), isA(pObj), isAu([]), isAu(pArr));
  revoke();
  let rthrew = false; try { isA(rev); } catch (e) { rthrew = true; }
  log("nat_isa_rev", rthrew);

  // charCodeAt
  const s8 = "hello", s16 = "a\u2603b";
  const cca = (s, i) => s.charCodeAt(i);
  log("nat_cca", cca(s8, 0), cca(s8, 4), cca(s8, 5), cca(s8, -1), cca(s8, 1.9), cca(s8, NaN), cca(s8, -0), cca(s16, 1), s8.charCodeAt(), String.prototype.charCodeAt.call(123, 1));

  // Math.min / max / abs
  const fmt = v => Object.is(v, -0) ? "-0" : String(v);
  const mmin = Math.min, mmax = Math.max, mabs = Math.abs;
  log("nat_mm",
    fmt(Math.min(-0, 0)), fmt(Math.min(0, -0)), fmt(Math.min(NaN, 1)), fmt(Math.min(1, NaN)),
    fmt(Math.max(-0, 0)), fmt(Math.max(0, -0)), fmt(Math.max(NaN, 1)), fmt(Math.max(1, NaN)),
    fmt(mmin(-0, 0)), fmt(mmax(-0, 0)), fmt(Math.min()), fmt(Math.min(5)), fmt(Math.min(3, 1, 2)),
    fmt(Math.min("2", 5)), fmt(Math.abs(-0)), fmt(mabs(-0)), fmt(Math.abs(-Infinity)), fmt(Math.abs(NaN)), fmt(Math.abs("-7"))
  );

  // DataView getUint8 / setUint8
  const ab = new ArrayBuffer(4);
  const dv = new DataView(ab, 1, 2);
  dv.setUint8(0, 257);
  dv.setUint8(1, -1);
  log("nat_dv1", dv.getUint8(0), dv.getUint8(1));
  dv.setUint8(0, NaN); dv.setUint8(1, Infinity);
  log("nat_dv2", dv.getUint8(0), dv.getUint8(1));
  dv.setUint8(0.9, 42);
  log("nat_dv3", dv.getUint8(0.9));
  let oob1 = false, oob2 = false, det1 = false, det2 = false;
  try { dv.getUint8(2); } catch (e) { oob1 = true; }
  try { dv.setUint8(-1, 5); } catch (e) { oob2 = true; }
  ab.transfer();
  try { dv.getUint8(0); } catch (e) { det1 = true; }
  try { dv.setUint8(0, 5); } catch (e) { det2 = true; }
  log("nat_dv4", oob1, oob2, det1, det2);

  // Prototype setter on Array.prototype (W.odd!)
  const arrOdd = [1, 2];
  Object.defineProperty(Array.prototype, "2", { set(v) { this._odd = v; }, configurable: true });
  arrOdd.push(99);
  delete Array.prototype["2"];
  log("nat_push_odd", arrOdd._odd, arrOdd.length);
}


// 5b. Captured variable in caller preserved across polymorphic mega getter ENTER + getter with closure!
{
  let callerCap = 1234;
  let getterCap = 56;
  class GBase { get gcap() { return this.x + getterCap; } }
  class G1 extends GBase { constructor(x) { super(); this.x = x; this.p = 1; } }
  class G2 extends GBase { constructor(x) { super(); this.x = x; this.q = 2; } }
  const readCap = o => { const v = o.gcap; return v + callerCap; };
  const gs = [new G1(1), new G2(2)];
  let res = [];
  for (let i = 0; i < 6; i++) res.push(readCap(gs[i & 1]));
  log("mega_cap", res.join(","));
}

console.log(out.join("\n"));
