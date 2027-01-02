// For each reference that console output and structuredClone hold since they were mended, a case that goes wrong without that: as in shows-holds.js
const custom = Symbol.for("nodejs.util.inspect.custom"), G = { getters: true }; let junk = 0;
const work = () => { let l = []; for (let i = 0; i < 80; i++) l.push({ i, s: "x" + i, t: [i, i, i, i] }); junk += l.length; l = null; for (let i = 0; i < 80; i++) junk += ("y".repeat(100 + i)).length > 5000; };
const alone = (f) => { work(); const x = f(); work(); return x; }; // its lines have nothing else in them that stays
const fresh = (s) => alone(() => (s + "-").repeat(30).slice(0, 200)); const big = (n = 30) => { const o = {}; for (let i = 0; i < n; i++) o["k" + i] = "v" + i; return o; }; const worker = (x) => ({ [custom]() { work(); return x; } });
const t = (n, f) => { work(); try { const x = f(); if (x !== undefined) console.log(n, x); } catch (e) { console.log(n, "threw", e?.name, e?.message); } work(); };
const named = (get) => { const F = alone(() => function () {}); Object.defineProperty(F, "name", { get, configurable: true }); return F; };
// clone.lsr. An error that only a getter had, its message, its cause, and the text of its message.
const get = (o, k, f) => Object.defineProperty(o, k, { get: f, configurable: true, enumerable: true }); const lost = (setup) => { const e = alone(() => Object.assign(new Error("m"), big(20))); e.stack = "S"; setup(e); return e; };
const said = (c) => [c.constructor.name, c.message, c.cause && Object.keys(c.cause).length, c.cause && c.cause.k7, c.stack].join();
t("error", () => { const o = { get e() { return lost((e) => get(e, "name", () => { work(); work(); return "TypeError"; })); } }; return said(structuredClone(o).e); });
t("message", () => { const e = lost(() => {}); e.message = fresh("message"); get(e, "name", () => { e.message = ""; work(); return "TypeError"; }); return said(structuredClone(e)); });
t("cause", () => { const e = lost(() => {}); e.cause = alone(() => big()); get(e, "name", () => { e.cause = 0; work(); return "TypeError"; }); return said(structuredClone(e)); });
t("message's text", () => { const e = lost(() => {}); e.message = { toString: () => fresh("text") }; get(e, "stack", () => { work(); work(); return "S2"; }); return said(structuredClone(e)); });
// The names of a list with gaps.
t("names", () => { const a = [1, , { get x() { work(); return 1; } }]; for (let i = 0; i < 30; i++) get(a, "name" + i, () => { work(); delete a["name" + (i + 1)]; return i; }); return Object.keys(structuredClone(a)).join(); });
// `transfer`: what goes through it, its `next`, what it has given and its last step.
const moved = (l) => { let k = 0; try { structuredClone(1, { transfer: l }); } catch (e) { return e.message; } return "moved"; };
t("iterator", () => { let n = 0; const r = moved({ [Symbol.iterator]: () => alone(() => Object.assign({ next() { const ok = this.k7 === "v7"; return { get done() { work(); work(); return !ok || n++ > 4; }, get value() { return new ArrayBuffer(n); } }; } }, big())) }); return r + n; });
t("next", () => { let n = 0; const r = moved({ [Symbol.iterator]: () => ({ get next() { return alone(() => { const s = fresh("next"), f = function () { return { get done() { work(); work(); return s.slice(0, 4) !== "next" || n++ > 5; }, get value() { return new ArrayBuffer(1); } }; }; return Object.assign(f, big()); }); } }) }); return r + n; });
t("given", () => { const l = []; const r = moved({ [Symbol.iterator]: () => ({ n: 0, next() { work(); const value = alone(() => new ArrayBuffer(8)); return { done: this.n++ > 20, value }; } }) }); return r; });
t("step", () => { let n = 0; const r = moved({ [Symbol.iterator]: () => ({ next: () => alone(() => ({ get done() { work(); work(); return n++ > 3; }, get value() { return new ArrayBuffer(2); }, ...big() })) }) }); return r + n; });
// console.lsr. What `%j` has caught; the names of the options, their values, and what console.dir makes of them.
t("%j", () => { console.log("%j", { toJSON() { throw alone(() => Object.assign(new TypeError("x"), { message: { toString() { work(); work(); return "no circle"; } } }, big())); } }); });
const slow = (k) => { const o = {}; for (const [n, v] of Object.entries({ depth: 1, sorted: false, compact: 3, breakLength: 90, maxArrayLength: 100 })) get(o, n, () => { work(); return v; }); for (let i = 0; i < 20; i++) get(o, "own" + i, () => { work(); delete o["own" + (i + 1)]; return fresh("own" + i); }); return o; }; let inspect; ({ [custom](d, o, i) { inspect = i; } }); console.log({ [custom](d, o, i) { inspect = i; return "-"; } });
const tells = { [custom](d, o) { work(); return Object.entries(o).map(([k, v]) => k + String(v).slice(0, 9)).join(); } };
t("names of options", () => inspect([tells, { a: { b: {} } }], slow())); t("made by dir", () => console.dir([tells, tells], { ...slow(), customInspect: true })); t("read by dir", () => console.dir([tells, { a: { b: {} } }], get(slow(), "customInspect", () => true)));
t("values of options", () => { const o = { get maxStringLength() { return alone(() => { const s = fresh("9"); return { valueOf: () => 30, toString: () => s }; }); }, get depth() { work(); work(); return 3; } }; return inspect([tells, tells], o); });
t("depth of old", () => inspect([{ [custom](d, o) { work(); return String(o.depth.a); } }], { get sorted() { work(); return true; } }, alone(() => ({ a: fresh("deep"), valueOf: () => 4 }))));
// What a Map gives that goes through itself, in a table.
t("walked list", () => { const m = new Map([[1, 2]]); m[Symbol.iterator] = function* () { for (let i = 0; i < 5; i++) yield alone(() => ({ get 0() { work(); return fresh("key" + i).slice(0, 9); }, get 1() { work(); return alone(() => ({ v: "val" + i, w: fresh("w").slice(0, 5) })); }, ...big() })); }; console.table(m); });
// show.lsr. What an inspector gets, while `spread_into` reads the program's own options.
t("options for it", () => inspect([tells], slow()));
t("spread", () => { const o = {}; for (let i = 0; i < 25; i++) get(o, "name" + i, () => { work(); delete o["name" + (i + 1)]; return i; }); return inspect(tells, o); });
// TextDecoder: the object with what its getters have said.
t("decoder", () => { class D extends TextDecoder { get encoding() { return fresh("enc").slice(0, 12); } get fatal() { work(); return fresh("fatal").slice(0, 12); } get ignoreBOM() { work(); work(); return 1; } } return new D(); });
// Behind two proxies: the names, while it is asked how long it is; those behind a gap; and an element that only the trap had.
const twice = (x, h) => new Proxy(new Proxy(x, h), {});
t("names of it", () => twice(Object.assign([1, 2], big()), { get(x, k) { work(); return x[k]; } }));
t("behind a gap", () => { const a = [1, , 3, 4, 5, 6]; return twice(a, { getOwnPropertyDescriptor(x, k) { work(); return Reflect.getOwnPropertyDescriptor(x, k); }, ownKeys(x) { return alone(() => Reflect.ownKeys(x)); } }); });
t("an element", () => console.dir(twice([0, 0], { getOwnPropertyDescriptor(x, k) { return k === "length" ? Reflect.getOwnPropertyDescriptor(x, k) : { configurable: true, enumerable: true, writable: true, value: alone(() => ({ get a() { work(); return 1; }, get b() { work(); return 2; }, c: "x", ...big(5) })) }; } }), G));
// `sorted` by the program: the texts that it compares.
t("sorted", () => { const o = {}; for (let i = 0; i < 12; i++) o["p" + (i * 7) % 12] = "v".repeat(150) + i; const s = inspect(o, { sorted(a, b) { work(); return a < b ? 1 : -1; } }); return s.replaceAll("v".repeat(150), "v"); });
// A Map that goes through itself: the iterator and its `next`, a step, and what that has, also as a pair of a key and its value.
const walk = (f, C = Set) => { const m = new C(); m.add?.(1); m.add?.(2); m.add?.(3); m.add?.(4); m.set?.(1, 1); m.set?.(2, 2); m.set?.(3, 3); m.set?.(4, 4); m[Symbol.iterator] = f; return Object.defineProperty(m, Symbol.iterator, { enumerable: false }); };
const thing = (n) => alone(() => ({ n, get a() { work(); return 1; }, get b() { work(); return 2; }, ...big(5) }));
t("its iterator", () => walk(() => alone(() => { let n = 0; return Object.assign({ next() { const ok = this.k7 === "v7"; return { get done() { work(); work(); return !ok || n > 3; }, get value() { return n++; } }; } }, big()); })));
t("its next", () => { let n = 0; return walk(() => ({ get next() { return alone(() => { const s = fresh("next"), f = function () { return { get done() { work(); work(); return s.slice(0, 4) !== "next" || n > 3; }, get value() { return n++; } }; }; return Object.assign(f, big()); }); } })); });
t("its step", () => { let n = 0; return walk(() => ({ next: () => alone(() => ({ get done() { work(); work(); return n > 3; }, get value() { return n++; }, ...big() })) })); });
t("its value", () => { let n = 0; console.dir(walk(() => ({ next: () => ({ get done() { return n > 2; }, get value() { return thing(n++); } }) })), G); });
t("its pair", () => { let n = 0; console.dir(walk(() => ({ next: () => ({ get done() { return n > 2; }, get value() { n++; return alone(() => ({ get 0() { work(); return thing(n); }, get 1() { work(); return thing(-n); }, ...big() })); } }) }), Map), G); });
