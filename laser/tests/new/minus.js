// Arrays with numbers below zero as names.
"use strict"; const out = []; const say = (...x) => out.push(x.map(String).join(" ")); const t = f => { try { return f(); } catch (e) { return e.constructor.name; } };
function fill(a, n, f) { for (let i = -n; i <= n; i++) a[i] = f(i); return a; }
function sum(a, n) { let s = 0; for (let i = -n; i <= n; i++) s += a[i] ?? 1000; return s; }
for (let r = 0; r < 60; r++) { const a = fill([], r, i => i * r); say(sum(a, r + 2), a.length, Object.keys(a).slice(-3), a[-1], a["-1"], a[-0], a[-0.5]); fill(a, r, i => i & 1 ? undefined : { i }); say(a[-r]?.i, a[-r - 1], -1 in a, Object.keys(a).length); }
const big = fill([7], 700, i => i); say(sum(big, 700), big[-256], big[-257], big[-700], big[-701]);
const f = fill([1, 2], 3, i => i); Object.freeze(f); say(t(() => { f[-1] = 5; return "set"; }), t(() => { f[-9] = 5; return "set"; }), f[-1], f[-9]);
const p = fill([1, 2], 3, i => i); Object.preventExtensions(p); say(t(() => { p[-1] = 5; return "set"; }), t(() => { p[-9] = 5; return "set"; }), p[-1], p[-9]);
const g = fill([], 2, i => i); let seen = []; Object.defineProperty(g, "-4", { get() { return "got"; }, set(x) { seen.push(x); }, configurable: true }); Object.defineProperty(g, "-5", { value: 9, writable: false });
for (let i = -6; i < 0; i++) say(i, g[i], t(() => { g[i] = i * 2; return "set"; }), g[i]); say(seen);
class L extends Array { set "-3"(x) { seen.push("L" + x); } get "-3"() { return "L"; } } const l = new L(); l[-1] = 1; l[-3] = 2; l[-2] = 3; say(l[-1], l[-3], l[-2], seen, Object.keys(l));
const d = fill([], 5, i => "v" + i); delete d[-2]; say(d[-2], d[-3], Object.keys(d)); d[-2] = "again"; say(d[-2], Object.keys(d), JSON.stringify(d));
const m = []; for (let i = 0; i < 3000; i++) { m[-(i % 40) - 1] = [i, String(i)]; if (i % 7 === 0) m[-(i % 13) - 1] = undefined; } say(Object.keys(m).length, Object.values(m).map(x => x ? x[1] : "-").join());
const o = {}; for (let i = -3; i < 2; i++) o[i] = i; say(JSON.stringify(o), o[-2]); const u = new Uint8Array(3); u[-1] = 4; say(u[-1], Object.keys(u)); say("abc"[-1], t(() => { null[-1]; }));
Object.defineProperty(Array.prototype, "-7", { get() { return "proto" + this.length; }, set(x) { seen.push("P" + x); }, configurable: true }); const q = fill([], 3, i => i); q[-7] = 1; say(q[-7], Object.keys(q), seen); delete Array.prototype["-7"]; q[-7] = 2; say(q[-7]);
console.log(out.join("\n"));
