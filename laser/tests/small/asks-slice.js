// The receivers of tests-new-odd-receivers, with each answer to be seen.
const m = new Map([[1, 2], ["a", { b: 1 }]]), s = new Set([1, "a"]), dv = new DataView(new ArrayBuffer(16));
const who = [5, -0, NaN, 1.5, true, undefined, null, "", "abc", {}, [], [1, 2, 3], Symbol.iterator, 10n, m, s, dv, new Date(0), new Uint8Array(4), new Proxy([1], {}), Object.create(m), Object.create([1, 2]), new WeakMap(), Promise.resolve()];
const fs = { push: [].push, pop: [].pop, isArray: Array.isArray, cca: "".charCodeAt, cat: "".charAt, min: Math.min, max: Math.max, pow: Math.pow, abs: Math.abs, floor: Math.floor, ceil: Math.ceil, trunc: Math.trunc, sqrt: Math.sqrt, imul: Math.imul, clz: Math.clz32, round: Math.round,
  g8: dv.getUint8, s8: dv.setUint8, mget: m.get, mhas: m.has, mset: m.set, mdel: m.delete, shas: s.has, sadd: s.add, sdel: s.delete, own: {}.hasOwnProperty, call: Function.prototype.call, slice: "".slice, sub: "".substring, idx: "".indexOf, at: [].at, str: String.fromCharCode };
const say = (x) => typeof x === "symbol" ? "sym" : typeof x === "bigint" ? x + "n" : typeof x === "function" ? "fn" : Object.is(x, -0) ? "-0" : x === null || typeof x !== "object" ? typeof x + ":" + String(x) : Array.isArray(x) ? "[" + x.length + "]" : Object.prototype.toString.call(x);
const args = [[], [1], ["a"], [1, 2], [-1], [1.5], [undefined], [who[9]], ["a", 1], [NaN, 0], [2 ** 32, 1], [1, 2, 3]];
let out = 0;
for (const name in fs) { const f = fs[name]; let line = ""; 
  for (let r = 0; r < 3; r++) for (let i = 0; i < who.length; i++) for (let j = 0; j < args.length; j++) { const a = args[j], me = who[i]; let v;
    if (Array.isArray(me) && (name === "push" || name === "pop") && !(me instanceof Map)) { const t = me.slice(); try { v = say(a.length === 0 ? f.call(t) : a.length === 1 ? f.call(t, a[0]) : a.length === 2 ? f.call(t, a[0], a[1]) : f.call(t, ...a)) + t.length; } catch (e) { v = e.constructor.name; } }
    else if (name === "push" || name === "pop") { try { const t = me === null || typeof me !== "object" ? me : {}; v = say(a.length === 0 ? f.call(t) : a.length === 1 ? f.call(t, a[0]) : f.call(t, a[0], a[1])); } catch (e) { v = e.constructor.name; } }
    else try { v = say(a.length === 0 ? f.call(me) : a.length === 1 ? f.call(me, a[0]) : a.length === 2 ? f.call(me, a[0], a[1]) : f.call(me, a[0], a[1], a[2])); } catch (e) { v = e.constructor.name; }
    line += v + ","; out++; }
  let h = 0; for (let i = 0; i < line.length; i++) h = (Math.imul(h, 31) + line.charCodeAt(i)) | 0; if (name === "slice" || name === "sub") for (let i = 0; i < line.length; i += 180) console.log(name, i, line.slice(i, i + 180)); }
console.log(out);
