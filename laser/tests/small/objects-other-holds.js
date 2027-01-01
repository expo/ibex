"use strict";
// Each part needs one thing to be held while something of the program runs in the middle of a step on an object: what is asked for is only known to the step itself, and `waste` lets
// a collector take everything that nobody holds, and puts something else in its place. What it put there is looked at afterwards, as a step that goes on with a place that was
// given away can write into it.
let kept = [];
const waste = () => { for (let i = 0; i < 12; i++) { kept.push([1, 2, 3, 4, i], { a: i, b: "b" + i }, new Uint8Array([9, 9, 9, 9, 9, 9, 9, 9]), "text " + i); } if (kept.length > 4000) looked(); return 1; };
let bad = 0;
const looked = () => { for (let i = 0; i < kept.length; i += 4) { const l = kept[i], o = kept[i + 1], u = kept[i + 2]; if (l.length !== 5 || l[0] !== 1 || l[3] !== 4 || o.b !== "b" + o.a || Object.keys(o).length !== 2 || u.join("") !== "99999999" || !Object.isExtensible(l)) bad++; } kept = []; };
const part = (name, f) => { let t; try { t = []; for (let i = 0; i < 4; i++) t.push(f(i)); t = t.join(" "); } catch (e) { t = "throws " + e.name + ": " + e.message; } looked(); console.log(name + ":", t, bad ? "and " + bad + " others changed" : ""); bad = 0; };
const says = f => { try { return "" + f(); } catch (e) { return e.name + ": " + e.message; } };
const number = n => ({ valueOf() { waste(); return n; } });           // a new object that only the step has
const list = () => [1, 2, 3, 4, 5, 6], name = i => "na" + "me" + (i + 100);

// ---- lengths. valueOf runs twice, so the number is needed after its first turn, and the list after both
part("length of a list", i => { const l = list(); l.length = number(i + 1); return l.join(""); });
part("length of a list that nobody else has", i => { list().length = number(2); return i; });
part("length, defined", i => { const l = list(); Object.defineProperty(l, "length", { get value() { return number(i + 2); }, get writable() { waste(); return false; } }); return l.join("") + Object.getOwnPropertyDescriptor(l, "length").writable; });
part("length, defined for a new list", i => Object.defineProperty(list(), "length", { get value() { return number(i + 2); } }).join(""));
part("length by way of a proxy", i => { let p = new Proxy(list(), {}); const done = Reflect.defineProperty(p, "length", { get value() { return number(i); } }); return done + p.join(""); });
part("length that can't be", i => says(() => { Object.freeze(list()).length = number(1); }));
part("length with something that stays", i => says(() => { const l = list(); Object.defineProperty(l, i, { configurable: false }); l.length = number(0); }));

// ---- elements of typed arrays: the memory is known by another name, so a number that gets lost shows
part("a number for a view that nobody else has", i => { const b = new ArrayBuffer(4); new Uint8Array(b)[i] = number(7); return new Uint8Array(b).join(""); });
part("a big one", i => { const b = new ArrayBuffer(32); new BigInt64Array(b)[i] = { valueOf() { waste(); return 5n; } }; return new BigInt64Array(b).join(""); });
part("one that is defined", i => { const b = new ArrayBuffer(4); Object.defineProperty(new Uint8Array(b), i, { get value() { return number(8); } }); return new Uint8Array(b).join(""); });
part("one by a computed name", i => { const b = new ArrayBuffer(4), at = i; new Uint8Array(b)[at + ""] = number(6); return new Uint8Array(b).join(""); });

// ---- errors, whose `stack` is made when somebody asks. Here it goes on with one that has just lost its last friend
const lost = (o, what) => { const e = new Error("the message " + what); Object.defineProperty(e, "name", { get() { Object.setPrototypeOf(o, null); waste(); return "Error"; }, configurable: true }); Object.setPrototypeOf(o, e); return o; };
part("stack from above", i => Reflect.get(lost({}, i), "stack").split("\n")[0]);
part("stack by a name that is worked out", i => { const o = lost({}, i); return Reflect.get(o, "sta" + "ck", o).split("\n")[0]; });
part("stack of a frozen one", i => { const e = new Error("cold " + i); Object.defineProperty(e, "name", { get() { waste(); return "Error"; } }); return Object.isFrozen(Object.freeze(e)) + e.stack.split("\n")[0]; });
part("stack that gets other rules", i => { const e = new TypeError("ruled " + i); Object.defineProperty(e, "name", { get() { waste(); return "TypeError"; } }); Object.defineProperty(e, "stack", { enumerable: true }); return Object.keys(e) + e.stack.split("\n")[0]; });

// ---- proxies. What they are asked with is new, and the answer needs it
const slow = o => new Proxy(o, { get(t, k) { waste(); const f = Reflect[k]; return f && ((...l) => { waste(); return f(...l); }); } });      // the functions of a handler come from a proxy, too
const no = what => new Proxy({}, { get(t, k) { waste(); return k === what ? () => { waste(); return false; } : undefined; } });
part("a new `this`", i => Reflect.get(new Proxy({ get me() { return this.n; } }, slow({})), "me", { n: "this" + i }));
part("a new `this` above", i => { const o = Object.create(new Proxy({ get me() { waste(); return this.n; } }, slow({}))); o.n = "n" + i; return o.me; });
part("a value for a proxy", i => { const t = {}; new Proxy(t, slow({}))[name(i)] = { v: "new" + i }; return t[name(i)].v; });
part("a value on something else", i => { const o = Object.create(new Proxy({}, slow({}))); o[name(i)] = { v: "new" + i }; return Object.keys(o) + o[name(i)].v; });
part("a value for one without traps", i => { const t = {}; new Proxy(t, {})[name(i)] = { v: "new" + i }; return t[name(i)].v; });
part("a value with another `this`", i => { const t = {}; Reflect.set({}, name(i), { v: "far" + i }, new Proxy(t, slow({}))); return t[name(i)].v; });
part("a refusal", i => says(() => { new Proxy({}, no("set"))[name(i)] = { v: 1 }; }));
part("a refusal above", i => says(() => { Object.create(new Proxy({}, no("set")))[name(i)] = "x" + i; }));
part("a refusal of what it is put on", i => says(() => { const o = Object.create(new Proxy({}, slow({}))); Object.preventExtensions(o); o[name(i)] = "x" + i; }));
part("rules", i => { const t = {}; Object.defineProperty(new Proxy(t, slow({})), name(i), { get value() { waste(); return { v: "val" + i }; }, get writable() { waste(); return true; } }); return t[name(i)].v; });
part("a getter and a setter", i => { const t = {}; Object.defineProperty(new Proxy(t, slow({})), name(i), { get get() { return () => { waste(); return "got" + i; }; }, get set() { return x => { kept.length = 0; t.x = x + i; }; }, configurable: true }); waste(); t[name(i)] = "to"; return t[name(i)] + t.x; });
part("rules that are refused", i => says(() => { Object.defineProperty(new Proxy({}, no("defineProperty")), name(i), { get value() { return { v: 1 }; } }); }));
part("a prototype", i => { const t = {}; Object.setPrototypeOf(new Proxy(t, slow({})), { up: "up" + i }); waste(); return t.up; });
part("a prototype by its old name", i => { const t = {}; new Proxy(t, slow({})).__proto__ = { up: "up" + i }; waste(); return t.up; });

// ---- all properties of a proxy, one after the other
const three = i => ({ ["a" + i]: 1, ["b" + i]: { x: 1 }, [Symbol("s" + i)]: 2 });
part("freeze", i => { const t = three(i); Object.freeze(new Proxy(t, slow({}))); return Object.isFrozen(t) + Object.keys(t).join(); });
part("seal", i => { const t = three(i); Object.seal(new Proxy(t, slow({}))); return Object.isSealed(t) + "" + Object.isFrozen(t); });
part("is it frozen", i => Object.isFrozen(new Proxy(Object.freeze(three(i)), slow({}))) + "" + Object.isFrozen(new Proxy(three(i), slow({}))) + Object.isSealed(new Proxy(Object.seal(three(i)), slow({}))));
part("a freeze that is refused", i => says(() => { Object.freeze(new Proxy(three(i), no("defineProperty"))); }));
part("a class with fields on a proxy", i => { const t = {}; class Give { constructor() { return new Proxy(t, slow({})); } } class Has extends Give { [name(i)] = { v: "field" + i }; } new Has(); return t[name(i)].v; });
part("a list made elsewhere", i => { const t = []; class L extends Array { static get [Symbol.species]() { return function () { return new Proxy(t, slow({})); }; } } L.from([1, 2, 3]).map(x => ({ v: x + i })); return t.map(x => x.v).join(); });

// ---- one for each hold: it goes wrong if only that one is missing. `from`: a proxy that finds each trap only after something of the program has run
const flood = make => { for (let i = 0; i < 60; i++) kept.push([1, 2, 3, 4, i], { a: i, b: "b" + i }, new Uint8Array([9, 9, 9, 9, 9, 9, 9, 9]), make(i)); };        // much of what may take the place of something that was given away
const from = (o, handler) => new Proxy(o, new Proxy(handler, { get(t, k) { flood(() => ({ mark: "wrong" })); return t[k]; } }));
const scrub = n => { let a = n, b = n + 1, c = n + 2, d = n + 3, e = n + 4, f = n + 5, g = n + 6, h = n + 7; return n ? scrub(n - 1) + a + b + c + d + e + f + g + h : 0; };      // so that nothing old is left in the registers
let below;
const above = i => { const e = new Error("mine " + i); Object.setPrototypeOf(e, new Proxy({ name: "Error" }, new Proxy({}, { get() { Object.setPrototypeOf(below, null); scrub(20); flood(j => new Error("wrong " + j)); return undefined; } }))); below = Object.create(e); return 1; };
part("stack_text, the error", i => { above(i); scrub(30); return ("" + Reflect.get(below, "stack")).split("\n")[0]; });
part("fix_proxy, the names", i => { const t = three(i); Object.freeze(from(t, {})); return Object.isFrozen(t) + Object.keys(t).join(); });
const firm = i => Object.preventExtensions(Object.defineProperties({}, { ["a" + i]: { value: 1 }, ["b" + i]: { value: 1 }, ["c" + i]: { value: 1, writable: true }, ["d" + i]: { value: 1, writable: true } }));
part("is_proxy_fixed, the names", i => Object.isFrozen(from(firm(i), {})) + "" + Object.isFrozen(from(from(firm(i), {}), {})));
part("get, the object", i => { const p = Promise.resolve(1); Object.defineProperty(p, "constructor", { get: () => Object.create(from({}, { get(t, k, r) { return k === Symbol.species ? r.mark === "mine" + i ? undefined : 5 : undefined; } }), { mark: { value: "mine" + i } }) }); return typeof p.then(() => 1); });
part("put, the object", i => { const o = Array.of.call(function () { return Object.create(from({}, {}), { mark: { value: "mine" + i } }); }); return o.mark + o.length; });
part("put, the value", i => { const t = {}; const o = from(new Proxy(t, { get: (t, k) => k === "length" ? 6 : { v: k + i }, has: () => true, set: (t, k, x) => { t[k] = x; return true; } }), {}); Array.prototype.copyWithin.call(o, 0, 3); return t[0].v + t[1].v + t[2].v; });
part("keys, the names", i => JSON.stringify({ get x() { return from(three(i), {}); } }) + JSON.stringify(from(Object.defineProperties({}, { ["a" + i]: { value: 1, enumerable: true, configurable: true }, ["b" + i]: { value: 1, configurable: true }, ["c" + i]: { value: 1, enumerable: true, configurable: true }, ["d" + i]: { value: 1, enumerable: true, configurable: true } }), {})));
part("must_create, the object", i => { try { return Array.of.call(function () { return new Uint8Array([9, 9, 9, 9, 9, 9, 9, 9]); }, { valueOf() { flood(() => new Uint8Array(8)); return 7; } }, 2) + ""; } catch (e) { return e.name; } });

// ---- and where nobody in here holds anything, since whoever comes here does, or what runs. Each step goes on by itself with what it was given, as the trap comes from a getter that gives none
const gone = o => { const h = {}; for (const k of Object.getOwnPropertyNames(Reflect)) Object.defineProperty(h, k, { get() { waste(); return undefined; } }); return new Proxy(o, h); };
const word = i => ({ toString() { waste(); return "wo" + "rd" + (i + 200); } });          // a name that only the step has
const lent = make => Proxy.revocable(make(), {});                       // what `make` gives is only held by this proxy
const buffers = [new ArrayBuffer(8), new ArrayBuffer(8)], any = (k, i) => k === 0 ? list() : k === 1 ? new Uint8Array(buffers[i % 2]) : k === 2 ? { a: 1 } : new Float64Array(8);
part("a value for one whose traps are gone", i => { const t = {}; gone(t).foo = { v: "new" + i }; return t.foo.v; });
part("the same by a name", i => { const t = {}; gone(t)[name(i)] = { v: "new" + i }; return t[name(i)].v; });
part("the same by a word", i => { const t = {}; gone(t)[word(i)] = { v: "new" + i }; return Object.keys(t) + t["word" + (i + 200)].v; });
part("the same by a number", i => { const t = []; gone(t)[i] = { v: "new" + i }; return t[i].v; });
part("two deep", i => { const t = {}; gone(gone(t))[word(i)] = { v: "new" + i }; return Object.keys(t) + t["word" + (i + 200)].v; });
part("above", i => { const o = Object.create(gone(gone({}))); o[word(i)] = { v: "new" + i }; return Object.keys(o) + o["word" + (i + 200)].v; });
part("a setter above", i => { let g; const o = Object.create(gone(gone({ set foo(x) { waste(); g = this.n + x.v; } }))); o.n = "n" + i; o.foo = { v: "x" + i }; return g; });
part("a new this", i => { let g; Reflect.set(gone(gone({ set foo(x) { waste(); g = this.n + x.v; } })), "foo", { v: "x" + i }, { n: "n" + i }); return g; });
part("a new this for a getter", i => Reflect.get(gone(gone({ get foo() { waste(); return this.n; } })), "foo", { n: "n" + i }));
part("on another", i => { const t = {}; Reflect.set({}, word(i), { v: "x" + i }, gone(t)); return Object.keys(t) + t["word" + (i + 200)].v; });
part("on another, a new one", i => { const t = {}; Reflect.set(gone({}), word(i), { v: "x" + i }, gone(gone(t))); return Object.keys(t) + t["word" + (i + 200)].v; });
part("defined", i => { const t = {}; Object.defineProperty(gone(gone(t)), word(i), { value: { v: "x" + i } }); return Object.getOwnPropertyNames(t) + t["word" + (i + 200)].v; });
part("defined, get and set", i => { const t = {}; Reflect.defineProperty(gone(gone(t)), word(i), { get get() { return () => "g" + i; }, get set() { return x => { t.x = x + i; }; }, configurable: true }); waste(); t["word" + (i + 200)] = "x"; return t["word" + (i + 200)] + t.x; });
part("can't be defined", i => says(() => Object.defineProperty(gone(gone(Object.freeze({}))), word(i), { value: { v: "x" + i } })).split(':')[0]);
part("can't be set", i => says(() => { gone(gone(Object.freeze({})))[word(i)] = { v: "x" + i }; }).split(':')[0]);
part("can't be set, a trap", i => says(() => { gone(new Proxy({}, no("set")))[word(i)] = { v: "x" + i }; }));
part("can't be set above", i => says(() => { Object.create(gone(Object.freeze({ ["word" + (i + 200)]: 1 })))[word(i)] = { v: "x" + i }; }).split(':')[0]);
part("a length", i => { any(0, i).length = number(i + 1); return i; });
part("a length of any", i => { any(i & 2, i).length = number(i + 1); return i; });
part("an element of any", i => { any(1, i)[i] = number(i + 7); return new Uint8Array(buffers[i % 2]).join(""); });
part("an element of any by a word", i => { any(1, i)[{ toString: () => "" + i }] = number(i + 17); return new Uint8Array(buffers[i % 2]).join(""); });
part("an element, and a proxy that is let go", i => { const b = new ArrayBuffer(4), { proxy, revoke } = lent(() => new Uint8Array(b)); Reflect.defineProperty(proxy, "1", { value: { valueOf() { revoke(); waste(); return 2; } } }); return new Uint8Array(b).join(""); });
part("the same, set", i => { const b = new ArrayBuffer(4), { proxy, revoke } = lent(() => new Uint8Array(b)); Reflect.set(proxy, "1", { valueOf() { revoke(); waste(); return 2; } }); return new Uint8Array(b).join(""); });
part("is it frozen", i => Object.isFrozen(gone(gone(Object.freeze(three(i))))) + "" + Object.isFrozen(gone(gone(three(i)))) + Object.isSealed(gone(gone(Object.seal(three(i))))));
part("is it frozen, slow", i => Object.isFrozen(slow(slow(Object.freeze(three(i))))) + "" + Object.isFrozen(slow(slow(three(i)))) + Object.isSealed(slow(slow(Object.seal(three(i))))));
part("keys", i => Object.keys(slow(slow(three(i)))).join() + Object.entries(gone(gone(three(i)))).join());
part("a prototype", i => { const t = {}; Object.setPrototypeOf(gone(gone(t)), { up: "up" + i }); waste(); return t.up; });
part("a prototype by __proto__", i => { const t = {}; gone(gone(t)).__proto__ = { up: "up" + i }; waste(); return t.up; });
part("fields", i => { const t = {}; class Give { constructor() { return gone(gone(t)); } } class Has extends Give { [word(i)] = { v: "field" + i }; foo = { v: "foo" + i }; } new Has(); return Object.keys(t) + t["word" + (i + 200)].v + t.foo.v; });
part("fields that can't be", i => says(() => { class Give { constructor() { return gone(gone(Object.freeze({}))); } } class Has extends Give { [word(i)] = { v: "field" + i }; } new Has(); }).split(':')[0]);
part("super", i => { const t = {}; const o = { set(x) { super[word(i)] = x; }, get() { return super.foo; }, n: i }; Object.setPrototypeOf(o, gone(gone({ get foo() { return "f" + this.n; } }))); o.set({ v: "x" + i }); return Object.keys(o) + o["word" + (i + 200)].v + o.get(); });
part("assigned", i => { const t = {}; Object.assign(gone(gone(t)), { get foo() { return { v: "a" + i }; }, get ["b" + i]() { return { v: "b" + i }; } }); return Object.keys(t) + t.foo.v + t["b" + i].v; });
part("pushed", i => { const t = [1]; Array.prototype.push.call(gone(gone(t)), { v: "p" + i }, { v: "q" + i }); return t[1].v + t[2].v + t.length; });
part("spliced", i => { const t = [{ v: 1 }, { v: 2 }, { v: 3 }]; const r = Array.prototype.splice.call(gone(gone(t)), 1, 1, { v: "p" + i }); return t[1].v + t.length + r.length; });
part("made by from", i => { const t = {}; Array.from.call(function () { return gone(gone(t)); }, [1, 2], x => ({ v: x + i })); return Object.keys(t) + t[0].v + t[1].v; });
part("revived", i => { const t = { a: 1, ["b" + i]: 2 }; JSON.parse('{"p":1,"q":2}', function (k, v) { if (k === "p") this.q = gone(gone(t)); return typeof v === "number" ? { v: v + i } : v; }); return Object.keys(t) + t.a.v + t["b" + i].v; });
part("grouped and filled", i => { const t = [1, 2, 3]; Array.prototype.fill.call(gone(gone(t)), { v: "f" + i }); Array.prototype.reverse.call(gone(gone(t))); return t[2].v + t[0].v; });
part("copied out", i => { const { foo, ...r } = gone(gone({ foo: 1, get bar() { return { v: "r" + i }; }, get ["b" + i]() { return { v: "s" + i }; } })); return Object.keys(r) + r.bar.v + r["b" + i].v; });
part("a clone", i => { const o = structuredClone({ get a() { waste(); return { v: "a" + i, get w() { waste(); return ["w" + i]; } }; }, get b() { waste(); return new Map([[{ k: i }, { get z() { waste(); return "z" + i; } }]]); } }); return o.a.v + o.a.w[0] + [...o.b.values()][0].z; });
part("a list that is let go in the middle", i => { const { proxy, revoke } = lent(() => [1, 2, 3, 4, 5]); proxy.length = { valueOf() { revoke(); flood(() => [1, 2, 3, 4, 5]); return 2; } }; return i; });
part("the same, defined", i => { const { proxy, revoke } = lent(() => [1, 2, 3, 4, 5]); return Reflect.defineProperty(proxy, "length", { value: { valueOf() { revoke(); flood(() => [1, 2, 3, 4, 5]); return 2; } } }); });
part("a typed array that is let go", i => { const { proxy, revoke } = lent(() => new Uint8Array([9, 9, 9, 9, 9, 9, 9, 9])); Reflect.defineProperty(proxy, "1", { value: { valueOf() { revoke(); flood(() => new Uint8Array(8)); return 2; } } }); return i; });
part("an error that is let go, defined", i => { const { proxy, revoke } = lent(() => { const e = new Error("mine " + i); Object.defineProperty(e, "name", { get() { revoke(); flood(j => new Error("wrong " + j)); return "Error"; } }); return e; }); return Reflect.defineProperty(proxy, "stack", { enumerable: true }); });
part("a list by a function, a proxy", i => { const t = {}; const o = Array.of.call(function () { return from(t, { mark: 1 }); }, { v: "a" + i }, { v: "b" + i }, { v: "c" + i }); return t[0].v + t[1].v + t[2].v + t.length + (o[1] === t[1]); });
part("made by from", i => { const t = {}; Array.from.call(function () { return from(t, {}); }, { length: 3 }, (x, j) => ({ v: j + "x" + i })); return t[0].v + t[1].v + t[2].v + t.length; });
part("made by from, over", i => { const t = {}; Array.from.call(function () { return from(t, {}); }, (function* () { for (let j = 0; j < 3; j++) yield { v: j + "y" + i }; })()); return t[0].v + t[1].v + t[2].v + t.length; });
part("revived", i => { const t = { a: 1, ["b" + i]: 2 }; JSON.parse('{"p":1,"q":2}', function (k, v) { if (k === "p") this.q = from(t, {}); return typeof v === "number" ? { v: v + "r" + i } : v; }); return Object.keys(t) + t.a.v + t["b" + i].v; });
part("a table", i => { console.table([{ get a() { return from({ x: 1, y: i }, {}); } }, { a: from({ x: 1, y: 2, z: 3 }, {}) }]); return i; });
part("a table by names", i => { console.table([{ get ["na" + "me" + i]() { waste(); return { v: i }; }, b: 1 }, { ["na" + "me" + i]: 2 }], [{ toString: () => "na" + "me" + i }, "b"]); return i; });
part("a text by its class", i => { const deep = n => n === 0 ? { toString() { return "own"; } } : new Proxy({}, new Proxy({ getPrototypeOf() { flood(() => ({ mark: "wrong" })); return deep(n - 1); } }, { get(t, k) { flood(() => ({})); return t[k]; } })); console.log("%s", Object.create(deep(2))); return i; });
