// structuredClone in odd cases, and random values cloned.
const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, "threw", e.name, e.message); } };
class E2 extends TypeError { constructor(m) { super(m); this.name = "Foo"; this.x = 1; } }
t("err", () => { const c = structuredClone(new E2("m")); return [Object.getPrototypeOf(c) === Error.prototype, c.name, Object.keys(c), Object.getOwnPropertyNames(c), c.message]; });
t("nomsg", () => { const c = structuredClone(new Error()); return Object.getOwnPropertyNames(c); });
t("agg", () => { const c = structuredClone(new AggregateError([1], "m")); return [c.constructor.name, Object.getOwnPropertyNames(c)]; });
t("ownname", () => { const e = new Error("a"); e.name = "RangeError"; const c = structuredClone(e); return [c.constructor.name, Object.getOwnPropertyNames(c), Object.getOwnPropertyDescriptor(c, "message")]; });
t("getmsg", () => { const e = new Error("a"); Object.defineProperty(e, "message", { get() { return "g"; } }); return structuredClone(e).message; });
t("arr", () => { const a = [1, , 3]; a.k = 1; a[Symbol.iterator] = null; return structuredClone(a); });
t("arr2", () => { const a = []; a.length = 5; a[7] = 1; return structuredClone(a); });
t("args", () => structuredClone((function () { return arguments; })(1, 2)));
t("symbox", () => structuredClone(Object(Symbol("q"))));
t("sym", () => structuredClone(Symbol("q")));
for (const f of [{ f() {} }, () => 1, class A {}, Math.max]) try { structuredClone(f); } catch (e) { console.log(e.name); } // Node puts the source text of the function into the message, which this engine does not keep
t("undef", () => structuredClone(undefined));
t("opt1", () => structuredClone(1, 5)); t("optnull", () => structuredClone(1, null)); t("tr", () => structuredClone(1, { transfer: 5 })); t("tr2", () => structuredClone(1, { transfer: [5] })); t("tr3", () => structuredClone(1, { transfer: null })); t("tr4", () => structuredClone(1, { transfer: [{}] }));t("tr5", () => { const b = new ArrayBuffer(4); return structuredClone(b, { transfer: [b, b] }); });
t("tr6", () => { const b = new ArrayBuffer(4); const u = new Uint8Array(b, 1, 2); const c = structuredClone({ u, b }, { transfer: [b] }); return [c, b.byteLength, b.detached, c.u.buffer === c.b]; });
t("tr7", () => { const b = new ArrayBuffer(4); structuredClone(b, { transfer: [b] }); return structuredClone(b); });
t("tr8", () => { const b = new ArrayBuffer(4); structuredClone(b, { transfer: [b] }); return structuredClone(1, { transfer: [b] }); });
t("tr9", () => { const u = new Uint8Array(4); structuredClone(u, { transfer: [u.buffer] }); return structuredClone(u); });
t("wm", () => structuredClone(new WeakMap())); t("ws", () => structuredClone(new WeakSet())); t("wr", () => structuredClone(new WeakRef({}))); t("pr", () => structuredClone(Promise.resolve(1))); t("proxy", () => structuredClone(new Proxy({ a: 1 }, {}))); t("proxyarr", () => structuredClone([new Proxy([], {})])); t("gen", () => structuredClone((function* () {})())); t("it", () => structuredClone([1].values())); t("mapit", () => structuredClone(new Map().keys()));
t("null", () => structuredClone(Object.create(null, { a: { value: 1, enumerable: true }, b: { value: 2 } })));
t("class", () => { class A { constructor() { this.a = 1; } get b() { return 2; } } const c = structuredClone(new A()); return [c, c.constructor === Object]; });
t("getter", () => structuredClone({ get a() { return 5; } })); t("throwing", () => structuredClone({ get a() { throw new RangeError("r"); } }));
t("symkey", () => structuredClone({ [Symbol("a")]: 1, b: 2 }));
t("date", () => structuredClone(Object.assign(new Date(0), { x: 1 }))); t("bad date", () => structuredClone(new Date(NaN)));
t("re", () => { const r = /a/gi; r.lastIndex = 3; r.x = 1; const c = structuredClone(r); return [c, c.lastIndex, c.x]; });
t("box", () => [Object(1), Object("s"), Object(true), Object(5n), Object(-0)].map((x) => structuredClone(x)));
t("mapsub", () => { class M extends Map {} const m = new M([[1, { a: 1 }]]); m.x = 1; return structuredClone(m); });
t("mapgrow", () => { const m = new Map(); m.set({ get a() { m.set("new", 1); return 1; } }, 1); return structuredClone(m); });
t("setdel", () => { const m = new Set([{ get a() { m.delete("x"); return 1; } }, "x"]); return structuredClone(m); });
t("arrshrink", () => { const a = [{ get a() { a.length = 1; return 1; } }, 2, 3]; return structuredClone(a); });
t("arrgrow", () => { const a = [{ get a() { a.push(9); a.zz = 1; return 1; } }, 2, 3]; return structuredClone(a); });
t("delprop", () => { const o = { get a() { delete o.b; o.c = 1; return 1; }, b: 2 }; return structuredClone(o); });
t("view", () => { const b = new ArrayBuffer(8); const d = new DataView(b, 2, 4); const c = structuredClone([d, new Uint8Array(b, 1, 3), b]); return [c, c[0].buffer === c[2]]; });
t("u8sub", () => { class U extends Uint8Array {} const u = new U(2); u.x = 1; return structuredClone(u); });
t("order", () => structuredClone({ b: 1, 2: 1, a: 1, 1: 1 })); t("proto", () => { const o = JSON.parse('{"__proto__": 1}'); return Object.getOwnPropertyNames(structuredClone(o)); });
t("errgetter", () => { const l = []; const e = new Error("m"); Object.defineProperty(e, "name", { get() { l.push("name"); return "TypeError"; } }); Object.defineProperty(e, "cause", { get() { l.push("cause"); return 1; } }); const c = structuredClone(e); return [l, c.constructor.name, Object.getOwnPropertyNames(c)]; });
t("terr", () => { const e = new TypeError("m", { cause: { a: 1 } }); const c = structuredClone(e); return [c.constructor.name, Object.getOwnPropertyNames(c), c.cause, c.stack === e.stack]; });
let s = 7; const r = (n) => (s = (Math.imul(s, 1103515245) + 12345) >>> 0) / 65536 % n | 0; const pool = [];
const make = (d) => { if (pool.length && r(9) === 0) return pool[r(pool.length)]; let o; switch (d <= 0 ? r(4) : r(16)) { case 0: return r(1000) / 4; case 1: return "t" + r(99); case 2: return [undefined, null, true, -0, 10n ** 20n][r(5)]; case 3: return "日" + r(9);
  case 4: case 5: o = []; pool.push(o); for (let i = r(9); i > 0; i--) if (r(8)) o.push(make(d - 1)); else o.length++; if (!r(4)) o.name = make(d - 1); return o;
  case 6: o = new Map(); pool.push(o); for (let i = r(6); i > 0; i--) o.set(make(d - 1), make(d - 1)); return o; case 7: o = new Set(); pool.push(o); for (let i = r(6); i > 0; i--) o.add(make(d - 1)); return o;
  case 8: return new Date(r(1e5) * 1e7); case 9: return new RegExp("a" + r(9), ["", "g", "iu"][r(3)]); case 10: o = new Float64Array(r(5)); o.fill(r(9)); return r(2) ? o : [o, o.buffer, new DataView(o.buffer)]; case 11: return Object(["s", 1, true, 5n][r(4)]);
  case 12: o = new RangeError("e" + r(9)); o.stack = "S" + r(9); if (r(2)) o.cause = make(d - 1); return o;
  default: o = {}; pool.push(o); for (let i = r(20) ? r(8) : 40; i > 0; i--) o["k" + r(50)] = make(d - 1); if (!r(5)) o[r(9)] = 1; return o; } };
for (let i = 0; i < 1500; i++) { pool.length = 0; const v = make(1 + r(5)); let c; try { c = structuredClone(v); } catch (e) { console.log(i, e.name, e.message); continue; } console.log(c); if (typeof v === "object" && v && c === v) console.log("the same!"); }
