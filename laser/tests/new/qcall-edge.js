// Edge-case test suite for k_charat, Q_RAPPLY, proxy_call fast path, and q_call K_FUNC fast path

// 1. String.prototype.charAt edge cases (non-integer, NaN, -0, negative, OOB, surrogate pairs, non-string this, modified prototype)
function dynCharAt(s, idx) {
  return s.charAt(idx);
}
const mixed = ["hello", "😀a", "", { charAt(i) { return "custom:" + i; } }];
for (const m of mixed) {
  for (const idx of [0, 1, -0, -1, 1.9, -0.9, NaN, Infinity, -Infinity, 100, undefined, "2", null, true]) {
    console.log("charAt:", typeof m, String(idx), JSON.stringify(dynCharAt(m, idx)));
  }
}
// Monkey-patched charAt must bypass k_charat!
const origCharAt = String.prototype.charAt;
const boxed = Object("xyz");
console.log("boxed charAt:", dynCharAt(boxed, 1));

// 2. Proxy apply trap edge cases:
//   - plain object handler (K_REC) with function trap
//   - revoked proxy
//   - undefined/null trap (falls through to target)
//   - non-callable trap (throws TypeError)
//   - getter trap on handler!
//   - inherited trap on handler prototype!
//   - trap returning non-fitting type / throwing / mutating args array
function add3(a, b, c) { return (this && this.bias ? this.bias : 0) + a + b + c; }
const p1 = new Proxy(add3, {
  apply(target, thisArg, argList) {
    return Reflect.apply(target, thisArg, argList) * 10 + argList.length;
  }
});
console.log("proxy1:", p1(1, 2, 3), p1.call({ bias: 100 }, 4, 5, 6));

// Revocable proxy
const rev = Proxy.revocable(add3, { apply(t, s, a) { return Reflect.apply(t, s, a); } });
console.log("rev before:", rev.proxy(1, 2, 3));
rev.revoke();
try { rev.proxy(1, 2, 3); console.log("rev after: BUG"); } catch (e) { console.log("rev after:", e.name); }

// Undefined / null trap
const pNull = new Proxy(add3, { apply: null });
const pUndef = new Proxy(add3, { apply: undefined });
const pEmpty = new Proxy(add3, {});
console.log("null/undef/empty trap:", pNull(1, 2, 3), pUndef(4, 5, 6), pEmpty(7, 8, 9));

// Non-callable trap
const pBad = new Proxy(add3, { apply: 42 });
try { pBad(1, 2, 3); console.log("bad trap: BUG"); } catch (e) { console.log("bad trap:", e.name); }

// Getter trap on handler
let getCount = 0;
const pGetter = new Proxy(add3, {
  get apply() {
    getCount++;
    return (t, s, a) => Reflect.apply(t, s, a) + 77;
  }
});
console.log("getter trap:", pGetter(1, 2, 3), "getCount:", getCount);

// Inherited trap on handler prototype
const protoH = { apply(t, s, a) { return Reflect.apply(t, s, a) + 500; } };
const childH = Object.create(protoH);
const pProto = new Proxy(add3, childH);
console.log("proto trap:", pProto(1, 2, 3));

// Deleted trap on K_REC handler (rank=0 hole!)
const delH = { apply(t, s, a) { return -999; }, extra: 1 };
const pDel = new Proxy(add3, delH);
console.log("del before:", pDel(1, 2, 3));
delete delH.apply;
console.log("del after:", pDel(1, 2, 3));

// 3. Reflect.apply edge cases (holey array, array-like object, non-object args, class ctor, bound fn, native fn, GC during call)
function sumRest(...xs) { return xs.reduce((a, b) => a + (b === undefined ? -1 : b), 0); }
const holey = [10, , 30];
console.log("r_apply holey:", Reflect.apply(sumRest, null, holey));
Object.prototype[1] = 200;
console.log("r_apply holey+proto:", Reflect.apply(sumRest, null, holey));
delete Object.prototype[1];

console.log("r_apply arraylike:", Reflect.apply(sumRest, null, { length: 3, 0: 5, 1: 6, 2: 7 }));
try { Reflect.apply(sumRest, null, 123); console.log("r_apply non-obj: BUG"); } catch (e) { console.log("r_apply non-obj:", e.name); }
try { Reflect.apply(123, null, []); console.log("r_apply non-fn: BUG"); } catch (e) { console.log("r_apply non-fn:", e.name); }
class C { constructor(x) { this.x = x; } }
try { Reflect.apply(C, null, [1]); console.log("r_apply class: BUG"); } catch (e) { console.log("r_apply class:", e.name); }
const bound = add3.bind({ bias: 50 }, 10);
console.log("r_apply bound:", Reflect.apply(bound, { bias: 999 }, [20, 30]));
console.log("r_apply native:", Reflect.apply(Math.max, null, [3, 9, 2]));

// 4. q_call K_FUNC edge cases: polymorphic call site with K_FUNC (with env & without env), class ctor, throwing fn, recursive fn, GC pressure, multiple clones
function makeAdder(k) { return (x, y) => x + y + k; }
function plainMul(x, y) { return x * y; }
function withDefault(x, y = 10) { return x + y; }
function throwsFn() { throw new RangeError("boom"); }
function allocHeavy(n) { let a = []; for (let i = 0; i < n; i++) a.push({ i, s: "x" + i }); return a.length; }
const fns = [makeAdder(5), plainMul, withDefault, allocHeavy, p1];
function dispatch(fn, a, b, c) { return fn(a, b, c); }
for (let i = 0; i < fns.length; i++) {
  console.log("dispatch", i, dispatch(fns[i], 3, 4, 5));
}
console.log("dispatch undef arg:", dispatch(withDefault, 7));
try { dispatch(throwsFn, 1, 2, 3); } catch (e) { console.log("dispatch throw:", e.name, e.message); }
try { dispatch(C, 1, 2, 3); } catch (e) { console.log("dispatch class:", e.name); }

// 5. Prototype mutation after warm calls
String.prototype.charAt = function(i) { return "PATCHED:" + i; };
console.log("patched charAt:", dynCharAt("hello", 2));
String.prototype.charAt = origCharAt;
console.log("restored charAt:", dynCharAt("hello", 2));
