// Built-in objects stay as they are, and other objects can still have properties with the same names.
const tries = {
  method: () => { Array.prototype.map = 1; }, added: () => { Array.prototype.last = 1; }, object: () => { Object.prototype.x = 1; },
  static_: () => { Object.keys = 1; }, math: () => { Math.PI2 = 6; }, json: () => { JSON.parse = null; }, console_: () => { console.log = null; },
  del: () => { delete Array.prototype.push; }, define: () => { Object.defineProperty(String.prototype, "trim", { value: 1 }); },
  define2: () => { Object.defineProperty(Map.prototype, "y", { value: 1 }); }, proto: () => { Object.setPrototypeOf(Array.prototype, null); },
  proto2: () => { Math.__proto__ = {}; }, proto3: () => { Object.setPrototypeOf(globalThis, {}); }, index: () => { Array.prototype[3] = 1; }, push: () => { Array.prototype.push(1); }, len: () => { Array.prototype.length = 4; },
  fn: () => { Array.prototype.map.x = 1; }, fnname: () => { Object.defineProperty(parseInt, "name", { value: "q" }); }, fndel: () => { delete parseInt.name; },
  global_: () => { globalThis.Array = 1; }, global2: () => { delete globalThis.Map; }, iter: () => { Object.getPrototypeOf([][Symbol.iterator]()).next = 1; },
  gen: () => { Object.getPrototypeOf(function* () {}).prototype.next = 1; }, asyncfn: () => { Object.getPrototypeOf(async () => {}).x = 1; }, typed: () => { Object.getPrototypeOf(Uint8Array).prototype.set = 1; },
  re: () => { RegExp.prototype.exec = null; }, sym: () => { Symbol.iterator = 1; }, getter: () => { Object.getOwnPropertyDescriptor(Map.prototype, "size").get.x = 1; },
  assign: () => { Object.assign(Date, { now: 1 }); }, reflect: () => { if (!Reflect.set(Math, "abs", 1)) throw new TypeError("Reflect.set gave false"); }, ctor: () => { Function.prototype.constructor("return 1"); },
};
for (const k in tries) { let r = "ALLOWED"; try { tries[k](); } catch (e) { r = e.constructor === TypeError ? "TypeError" : String(e); } console.log(k, r); }
console.log([1, 2].map((x) => x + 1).join(), typeof Array.prototype.last, [].length, Object.isFrozen(Math), Object.isFrozen(Array.prototype), Object.isFrozen(Array.prototype.map), Object.isExtensible(globalThis));
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(Array.prototype, "length")), Object.getOwnPropertyDescriptor(Math, "abs").writable);
// The names of built-in things on objects of the program's own.
const o = {}; o.toString = () => "mine"; o.constructor = 5; o.valueOf = 3; console.log(`${o}`, o.constructor, Object.keys(o).join());
class A { } A.prototype.toString = function () { return "A!"; }; console.log(String(new A()));
function F() { } F.prototype.hasOwnProperty = 7; F.toString = () => "F?"; console.log(new F().hasOwnProperty, String(F));
const a = [1]; a.map = 9; a.toString = () => "arr"; console.log(a.map, String(a)); const m = new Map(); m.get = () => "own"; console.log(m.get(1));
const e = new Error("x"); e.message = "y"; e.name = "Mine"; e.toString = () => "err"; console.log(e.message, e.name, String(e));
const c = Object.create(Math); c.abs = 4; c.zzz = 5; console.log(c.abs, c.zzz, Math.abs(-1)); const dict = Object.create(null); dict.toString = 1; console.log(Object.keys(dict).join());
class P2 extends Promise { } P2.resolve = 1; P2.x = 2; console.log(P2.resolve, P2.x); class B extends Array { } B.prototype.push = function () { return "pushed"; }; console.log(new B().push(1));
globalThis.mine = 5; console.log(globalThis.mine, typeof mine); globalThis.mine = 6; console.log(mine); delete globalThis.mine; console.log(typeof mine);
const f = Array.prototype.slice.bind([1, 2, 3]); f.x = 1; console.log(f.x, f(1).join()); process.exitCode = 0; console.log(process.exitCode);
let big = 0; const list = []; for (let i = 0; i < 300000; i++) { list[i % 1000] = { i, s: "s" + i }; big += list[i % 1000].s.length; } console.log(big, [3, 1, 2].sort().join(), "aXb".toLowerCase());
try { Array.prototype.after = 1; } catch (e) { console.log("still", e.constructor === TypeError); }
