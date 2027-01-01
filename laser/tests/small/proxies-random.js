"use strict";
// Thousands of random steps on objects and proxies for them, from a seed. Each line says what came out, and which traps were asked for what in which order.
const SEED = 1, WORLDS = 60; //# seeds
let seed = 1;
const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; }, pick = (l) => l[rnd(l.length)];
const log = [], names = new Map(), syms = [Symbol("s"), Symbol("t"), Symbol.iterator];
const TRAPS = ["get", "set", "has", "deleteProperty", "getOwnPropertyDescriptor", "defineProperty", "ownKeys", "getPrototypeOf", "setPrototypeOf", "isExtensible", "preventExtensions", "apply", "construct"];
const odd = new WeakSet();                               // functions and typed arrays: what Node says of whether they are frozen or sealed isn't what the standard says
// The engine doesn't keep the source of functions, nor does it always know what stands at the place of a call. And other parts have messages of their own.
const said = (s) => s.replaceAll(/class C \{.*?this\.x = x; \} \}/g, "C").replaceAll(/function f\(a, b\) \{.*?return a; \}/g, "f").replaceAll("(x) => x", "function").replace(/^.*(is not a function|is not a constructor)$/, (m, w) => m.includes("returned for") && !m.includes("toPrimitive") ? m : w).replace(/^this is not a .*|^.* incompatible receiver .*/, "incompatible").replaceAll("[object Object]", "#<Object>").replace(/^#<\w+> is not extensible/, "#<Object> is not extensible").replace(/^(Cannot (re)?define property|Invalid typed array index).*/, "cannot define");
// Never asks a proxy anything: what is shown must not change what is tested
const show = (x, deep = 0) => {
  if (typeof x === "string") return JSON.stringify(x);
  if (typeof x === "symbol") return x.toString();
  if (x === null || (typeof x !== "object" && typeof x !== "function")) return Object.is(x, -0) ? "-0" : typeof x === "bigint" ? x + "n" : String(x);
  if (names.has(x)) return names.get(x);
  if (typeof x === "function") return "fn";
  if (deep > 2) return "…";
  const keys = Reflect.ownKeys(x), body = keys.map((k) => { const d = Reflect.getOwnPropertyDescriptor(x, k); return String(k) + ":" + ("value" in d ? show(d.value, deep + 1) : "acc"); }).join();
  return Array.isArray(x) ? "[" + body + "]" : "{" + body + "}";
};
const KEYS = ["a", "b", "c", "x y", 0, 1, 7, "length", "name", "prototype", "constructor", "ä€", "-1", "1.5", "4294967295", ...syms];
const key = () => pick(KEYS);
let pool, proxies, made;
const call = (n, a) => { if (log.length > 200) throw "too much"; log.push(n + "(" + a.map((x) => show(x)).join() + ")"); };
const plain = () => pick([undefined, null, 0, 1, -0, NaN, "a", "text", true, false, 5.5, syms[0]]);
const number = () => { const x = plain(); return typeof x === "symbol" ? "symbol" : x; };       // Node turns what is put into a typed array for another receiver into a number, the standard doesn't
const value = () => rnd(3) ? plain() : pick(pool);
const getter = () => function () { log.push("getter"); return 5; }, setter = () => function (x) { log.push("setter " + show(x)); };
const desc = () => {
  const d = {}; if (rnd(4) === 0) { if (rnd(4)) d.get = rnd(5) ? getter() : undefined; if (rnd(3)) d.set = rnd(5) ? setter() : undefined; } else { if (rnd(5)) d.value = plain(); if (rnd(2)) d.writable = !!rnd(2); }
  if (rnd(2)) d.enumerable = !!rnd(2); if (rnd(2)) d.configurable = !!rnd(3); if (rnd(40) === 0) d.get = 1; return d;
};
const target = () => {
  const o = pick([() => ({}), () => ({ a: 1, b: "two", 1: "one" }), () => [1, 2, 3], () => [, 1], () => function f(a, b) { log.push("call f"); return a; }, () => class C { static a = 1; constructor(x) { log.push("new C"); this.x = x; } }, () => (x) => x,
    () => Object.create(null), () => Object.create(pick(pool.length ? pool : [{}])), () => new Map([[1, 2]]), () => new Uint8Array(2), () => new Date(0), () => new String("ab"), () => { const e = { a: 1 }; Object.defineProperty(e, "c", { get: getter(), set: rnd(2) ? setter() : undefined, configurable: !!rnd(2) }); return e; }])();
  for (let i = rnd(3); i; i--) { try { Object.defineProperty(o, key(), desc()); } catch {} }
  if (typeof o === "function" || ArrayBuffer.isView(o)) odd.add(o);
  const how = ArrayBuffer.isView(o) ? 2 + rnd(2) : rnd(8); try { if (how === 0) Object.freeze(o); if (how === 1) Object.seal(o); if (how === 2) Object.preventExtensions(o); } catch {}
  return o;
};
// What a trap gives: mostly the truth, sometimes anything else
const wrong = { get: value, set: () => pick([true, false, 0, 1, "", {}]), has: () => pick([true, false, 1, 0]), deleteProperty: () => pick([true, false, 1, 0]), getOwnPropertyDescriptor: () => pick([undefined, null, 1, desc(), desc(), desc()]), defineProperty: () => pick([true, false, 1, 0]),
  ownKeys: () => pick([[], ["a"], ["a", "b", "c"], ["a", "a"], [1], ["1", "1"], [syms[0]], [syms[0], "length"], "ab", null, { length: 1, 0: "a" }, ["length", "name", "prototype"], ["b", syms[1], "7", "0"], [{}]]), getPrototypeOf: () => pick([null, Object.prototype, Array.prototype, 1, undefined, pick(pool)]),
  setPrototypeOf: () => pick([true, false, 1, 0]), isExtensible: () => pick([true, false, 1, 0]), preventExtensions: () => pick([true, false, 1, 0]), apply: value, construct: () => pick([{}, 1, null, pick(pool), "x"]) };
const handler = (id) => {
  const h = rnd(6) ? {} : rnd(2) ? Object.create({ has(t, k) { log.push(id + ".up.has " + show(k)); return Reflect.has(t, k); } }) : new (class H { get(t, k, r) { log.push(id + ".class.get " + show(k)); return Reflect.get(t, k, r); } })();
  for (const t of TRAPS) {
    const how = rnd(9); if (how > 5) continue;
    if (how === 5) { h[t] = pick([undefined, null, undefined, null, 1, {}]); continue; }
    const lies = how === 0, f = function (...a) { call(id + "." + t, a); if (this !== h && this !== names.at) log.push("other this"); if (lies || rnd(12) === 0) return wrong[t](); if (rnd(60) === 0) throw id + "." + t; return Reflect[t](...a); };
    if (rnd(7) === 0) Object.defineProperty(h, t, { get() { log.push(id + " gets " + t); return f; }, configurable: true, enumerable: true }); else h[t] = f;
  }
  return h;
};
const stand = (t) => { const id = "p" + made++, h = handler(id); let p; const how = rnd(12);
  if (how === 0) { const r = Proxy.revocable(t, h); p = r.proxy; if (rnd(2)) r.revoke(); else if (rnd(2)) Object.defineProperty(h, "get", { get() { log.push(id + " revokes itself"); r.revoke(); return (t, k, r) => Reflect.get(t, k, r); }, configurable: true }); }
  else if (how === 1) { const outer = new Proxy(h, { get(t, k, r) { log.push(id + ".handler." + String(k)); return Reflect.get(t, k); } }); names.at = outer; p = new Proxy(t, outer); }
  else p = new Proxy(t, h);
  names.set(p, id); if (odd.has(t)) odd.add(p); return p; };
const world = () => {
  pool = []; proxies = []; made = 0; names.clear(); for (const f of [Object, Array, Function, Map, Uint8Array, Date, String, Object.getPrototypeOf(Uint8Array)]) names.set(f, f.name).set(f.prototype, f.name + ".prototype");
  for (let i = 0; i < 3; i++) { const t = target(); names.set(t, "t" + i); pool.push(t); const p = stand(t); pool.push(p); proxies.push(p); }
  for (let i = 0; i < 2; i++) { const p = stand(pick(proxies)); pool.push(p); proxies.push(p); }
  const o = Object.create(pick(proxies)); names.set(o, "i"); pool.push(o); proxies.push(o);
};
const obj = () => rnd(6) ? pick(proxies) : pick(pool);
const OPS = {
  get: () => { const o = obj(), k = key(); return ["get", o, k, () => o[k]]; }, set: () => { const o = obj(), k = key(), x = number(); return ["set", o, k, () => { o[k] = x; }]; },
  has: () => { const o = obj(), k = key(); return ["in", o, k, () => k in o]; }, del: () => { const o = obj(), k = key(); return ["delete", o, k, () => delete o[k]]; },
  keys: () => { const o = obj(); return ["keys", o, "", () => Object.keys(o)]; }, names: () => { const o = obj(); return ["names", o, "", () => Object.getOwnPropertyNames(o)]; }, symbols: () => { const o = obj(); return ["symbols", o, "", () => Object.getOwnPropertySymbols(o)]; },
  entries: () => { const o = obj(); return ["entries", o, "", () => Object.entries(o)]; }, values: () => { const o = obj(); return ["values", o, "", () => Object.values(o)]; }, forin: () => { const o = pick(proxies.slice(0, 5)); return ["for in", o, "", () => { const l = []; for (const k in o) { l.push(k); if (l.length > 40) break; } return l; }]; },
  spread: () => { const o = obj(); return ["spread", o, "", () => ({ ...o })]; }, assign: () => { const o = obj(), s = obj(); return ["assign", o, show(s), () => Object.assign(o, s) === o]; }, rest: () => { const o = obj(); return ["rest", o, "", () => { const { a, ...r } = o; return [a, r]; }]; },
  define: () => { const o = obj(), k = key(), d = desc(); return ["define " + show(d), o, k, () => Object.defineProperty(o, k, d) === o]; }, desc: () => { const o = obj(), k = key(); return ["desc", o, k, () => Object.getOwnPropertyDescriptor(o, k)]; }, descs: () => { const o = obj(); return ["descs", o, "", () => Object.getOwnPropertyDescriptors(o)]; },
  own: () => { const o = obj(), k = key(); return ["hasOwn", o, k, () => Object.hasOwn(o, k)]; }, own2: () => { const o = obj(), k = key(); return ["hasOwnProperty", o, k, () => Object.prototype.hasOwnProperty.call(o, k)]; }, shown: () => { const o = obj(), k = key(); return ["enumerable", o, k, () => Object.prototype.propertyIsEnumerable.call(o, k)]; },
  proto: () => { const o = obj(); return ["proto", o, "", () => Object.getPrototypeOf(o)]; }, setproto: () => { const o = obj(), p = pick([null, Object.prototype, pick(pool)]); return ["set proto " + show(p), o, "", () => Object.setPrototypeOf(o, p) === o]; }, under: () => { const o = obj(), p = pick(pool); return ["isPrototypeOf " + show(p), o, "", () => Object.prototype.isPrototypeOf.call(p, o)]; },
  ext: () => { const o = obj(); return ["extensible", o, "", () => Object.isExtensible(o)]; }, prevent: () => { const o = obj(); return ["prevent", o, "", () => rnd(3) ? 0 : Object.preventExtensions(o) === o]; }, freeze: () => { const o = obj(); return ["freeze", o, "", () => rnd(3) || odd.has(o) ? 0 : Object.freeze(o) === o]; }, seal: () => { const o = obj(); return ["seal", o, "", () => rnd(3) || odd.has(o) ? 0 : Object.seal(o) === o]; },
  frozen: () => { const o = obj(); return ["isFrozen", o, "", () => odd.has(o) ? 0 : Object.isFrozen(o)]; }, sealed: () => { const o = obj(); return ["isSealed", o, "", () => odd.has(o) ? 0 : Object.isSealed(o)]; }, call: () => { const o = obj(), x = value(); return ["call", o, "", () => typeof o === "function" ? Reflect.apply(o, x, [x, 1]) : "none"]; },
  construct: () => { const o = obj(), x = value(); return ["new", o, "", () => { if (typeof o !== "function") return "none"; try { Reflect.construct(Object, [], o); } catch { return "no constructor"; } const r = new o(x); return names.has(r) ? r : typeof r; }]; },
  instance: () => { const o = obj(), f = pick(pool); return ["instanceof " + show(f), o, "", () => typeof f === "function" ? o instanceof f : "none"]; }, list: () => { const o = obj(); return ["isArray", o, "", () => Array.isArray(o)]; }, type: () => { const o = obj(); return ["typeof", o, "", () => typeof o]; }, text: () => { const o = obj(); return ["toString", o, "", () => Object.prototype.toString.call(o)]; },
  concat: () => { const o = obj(); return ["concat", o, "", () => { const l = [].concat(o); return l.length > 40 ? l.length : l; }]; }, json: () => { const o = obj(); return ["json", o, "", () => JSON.stringify(o)]; }, get2: () => { const o = obj(), k = key(); return ["get?.", o, k, () => o?.[k]?.a]; },
  rget: () => { const o = obj(), k = key(), r = value(); return ["Reflect.get for " + show(r), o, k, () => Reflect.get(o, k, r)]; }, rset: () => { const o = obj(), k = key(), x = number(), r = pick(pool); return ["Reflect.set for " + show(r), o, k, () => Reflect.set(o, k, x, r)]; }, rset2: () => { const o = obj(), k = key(), x = number(); return ["Reflect.set", o, k, () => Reflect.set(o, k, x)]; }, rhas: () => { const o = obj(), k = key(); return ["Reflect.has", o, k, () => Reflect.has(o, k)]; },
  rdel: () => { const o = obj(), k = key(); return ["Reflect.deleteProperty", o, k, () => Reflect.deleteProperty(o, k)]; }, rdefine: () => { const o = obj(), k = key(), d = desc(); return ["Reflect.defineProperty " + show(d), o, k, () => Reflect.defineProperty(o, k, d)]; }, rdesc: () => { const o = obj(), k = key(); return ["Reflect.getOwnPropertyDescriptor", o, k, () => Reflect.getOwnPropertyDescriptor(o, k)]; },
  rkeys: () => { const o = obj(); return ["Reflect.ownKeys", o, "", () => Reflect.ownKeys(o)]; }, rproto: () => { const o = obj(); return ["Reflect.getPrototypeOf", o, "", () => Reflect.getPrototypeOf(o)]; }, rsetproto: () => { const o = obj(), p = pick([null, Object.prototype, pick(pool)]); return ["Reflect.setPrototypeOf " + show(p), o, "", () => Reflect.setPrototypeOf(o, p)]; }, rext: () => { const o = obj(); return ["Reflect.isExtensible", o, "", () => Reflect.isExtensible(o)]; }, rprevent: () => { const o = obj(); return ["Reflect.preventExtensions", o, "", () => rnd(4) ? 0 : Reflect.preventExtensions(o)]; },
};
const ops = Object.values(OPS); let depth = 0;
const step = (n) => {
  const [what, o, k, f] = pick(ops)(); let r; log.length = 0;
  try { r = show(f()); } catch (e) { r = e instanceof RangeError ? "RangeError" : e instanceof Error ? e.name + ": " + said(e.message) : "threw " + show(e); }
  const l = log.length > 60 ? [...log.slice(0, 60), log.length] : log;
  console.log(n + " " + what + " " + show(o) + (k === "" ? "" : " " + show(k)) + " -> " + r + " @" + seed % 1000 + (l.length ? "\n    " + l.join("\n    ") : ""));
};
for (let w = 0; w < WORLDS; w++) { seed = SEED * 1000 + w; for (let i = 0; i < 4; i++) rnd(9); world(); for (let i = 0; i < 25; i++) step(w + "." + i); }
