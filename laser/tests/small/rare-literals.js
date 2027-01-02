// Object literals with every kind of entry in every order, spreads, `super` in methods, templates, regular expressions.
"use strict";
const out = []; const log = (...a) => { out.push(a.map(String).join(" ")); };
const told = (e) => { if (!(e instanceof Error)) return "threw " + String(e); const m = /^(Cannot (read|set) properties of .* \((reading|setting) '[^#]*|Cannot access '.*|Cannot delete property '[^']*'|Assignment to constant.*|\w+ is not defined)/.exec(e.message); return e.constructor.name + (e.constructor === Error ? ": " + e.message : m ? ": " + m[0] : ""); };
const churn = (n = 200) => { let a = []; for (let i = 0; i < n; i++) a.push({ i, s: "x" + i }); return a.length; };
const show = (o) => { const p = Object.getPrototypeOf(o); return Reflect.ownKeys(o).map((k) => { const q = Object.getOwnPropertyDescriptor(o, k); return String(k) + (q.enumerable ? "" : "!") + (q.configurable ? "" : "#") + (q.writable === false ? "=" : "") + ":" + ("value" in q ? (typeof q.value === "function" ? "f<" + q.value.name + ">" : typeof q.value === "symbol" ? String(q.value) : JSON.stringify(q.value)) : (q.get ? "g<" + q.get.name + ">" : "") + (q.set ? "s<" + q.set.name + ">" : "")); }).join(" ") + " ^" + (p === null ? "null" : p === Object.prototype ? "Object" : p.tag || "?"); };
const attempt = (name, f) => { let r; try { r = f(); } catch (e) { r = told(e); } log(name, "=>", typeof r === "object" && r !== null ? show(r) : String(r)); };
const s = Symbol("sy"), base = { tag: "base", m() { return "base m " + this.n; }, get g() { return "base g " + this.n; }, set g(v) { this.set_ = v; } };
const parts = {
  v: (o) => ({ ...o, a: 1 }), vv: () => ({ a: 1, b: 2, a: 3 }), get: () => ({ get a() { return 1; } }), set: () => ({ set a(v) { } }), gs: () => ({ get a() { return 1; }, set a(v) { } }), sg: () => ({ set a(v) { }, get a() { return 1; } }),
  gv: () => ({ get a() { return 1; }, a: 2 }), vg: () => ({ a: 2, get a() { return 1; } }), gsv: () => ({ get a() { return 1; }, set a(v) { }, a: 2, b: 1 }), gvs: () => ({ get a() { return 1; }, a: 5, set a(v) { } }), gmg: () => ({ get a() { return 1; }, a() { }, get a() { return 2; } }),
  m: () => ({ a() { }, async b() { }, *c() { }, async *d() { }, [s]() { }, 1() { }, "x y"() { }, 1.5() { }, 1n() { } }), num: () => ({ 2: "b", 1: "a", z: 1, 0: "0", "-1": 4, "01": 5, 4294967295: 6, 4294967294: 7 }),
  comp: () => ({ ["a" + 1]: 1, [s]: 2, [3]: 3, [null]: 4, [undefined]: 5, [1.5]: 6, [-0]: 7, [{ toString: () => "o" }]: 8, [10n]: 9 }), fn: () => ({ a: () => 1, b: function () { }, c: class { }, ["d" + 1]: () => 1, [s]: function () { }, [Symbol()]: () => 1, e: function named() { }, f: class { static name = "own"; }, get g() { return 1; }, set [s](v) { } }),
  compget: () => ({ get ["a" + 1]() { return 1; }, set ["a" + 1](v) { }, get [s]() { return 2; }, get [5]() { return 1; } }), proto: () => ({ __proto__: base, a: 1 }), protonull: () => ({ a: 1, __proto__: null }), proto5: () => ({ __proto__: 5, a: 1 }), protostr: () => ({ "__proto__": base }),
  protocomp: () => ({ ["__proto__"]: base }), protoshort: () => { const __proto__ = base; return { __proto__ }; }, protom: () => ({ __proto__() { } }), protog: () => ({ get __proto__() { return 5; } }), protofn: () => ({ __proto__: function () { } }), protoboth: () => ({ __proto__: base, ["__proto__"]: 3 }), protospread: () => ({ ...JSON.parse('{"__proto__": 1, "b": 2}'), __proto__: base }),
  spread: () => ({ a: 0, ...{ a: 1, b: 2 }, b: 3 }), spreadget: () => ({ get a() { return "old"; }, ...{ a: 1 } }), spreadset: () => ({ set a(v) { log("never"); }, ...{ a: 1 }, get b() { return 1; }, ...{ b: 2 } }), spreadnone: () => ({ ...null, ...undefined, ...5, ...true, ...Symbol(), ...5n, ...(() => 1) }), spreadtext: () => ({ ..."hé😀" }), spreadarr: () => ({ ...[1, , 3], length: 7 }),
  spreadsym: () => ({ ...{ [s]: 1, z: 2, 5: 3, [Symbol.iterator]: 4 } }), spreadclass: () => ({ ...new (class { x = 1; #p = 2; static q = 3; get y() { return 1; } })() }), spreadfixed: () => ({ ...Object.freeze({ a: 1 }) }), spreadhidden: () => ({ ...Object.defineProperty({ b: 1 }, "a", { value: 1 }) }), spreadinh: () => ({ ...Object.create({ inh: 1 }, { own: { value: 1, enumerable: true } }) }),
  spreadtyped: () => ({ ...new Uint8Array([1, 2]) }), spreadboxed: () => ({ ...new String("ab") }), spreadmap: () => ({ ...new Map([[1, 2]]) }), spreaderr: () => ({ ...new Error("e") }), spreaddate: () => ({ ...new Date(0) }), spreadargs: () => ({ ...(function () { return arguments; })(1, 2) }),
  many: () => ({ a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8, i: 9, j: 10, k: 11, l: 12 }),
};
for (let turn = 0; turn < 3; turn++) for (const k of Object.keys(parts)) attempt(k, () => parts[k]());
// order of evaluation
const l = (n, v = n) => (log("ev", n), v); const key = (n) => ({ toString() { log("key", n); churn(); return n; } });
attempt("order", () => ({ [l("k1")]: l("v1"), [key("k2")]: l("v2"), get [key("k3")]() { return 1; }, ...l("sp", { get x() { log("get x"); return 1; } }), [key("k4")]() { }, last: l("v5") }));
attempt("order throws", () => ({ [l("k1")]: l("v1"), [{ toString() { throw new Error("key"); } }]: l("not"), z: l("never") }));
attempt("spread throws", () => ({ a: l("a"), ...{ get x() { throw new RangeError("spread"); } }, b: l("never") }));
attempt("proxy spread", () => ({ z: 1, ...new Proxy({ a: 1, b: 2, [s]: 3 }, { ownKeys(t) { log("ownKeys"); return ["b", s, "a", "ghost"]; }, getOwnPropertyDescriptor(t, k) { churn(); log("desc", k); return k === "a" ? { value: 1, enumerable: false, configurable: true } : Reflect.getOwnPropertyDescriptor(t, k); }, get(t, k, r) { churn(); log("get", k); return "v" + String(t[k]) + churn(); } }) }));
attempt("getter changes source", () => { const o = { get a() { delete o.b; o.c = "new"; Object.defineProperty(o, "d", { enumerable: true }); return churn(); }, b: 1, c: 2 }; Object.defineProperty(o, "d", { value: "D", configurable: true }); return { ...o }; });
// super in literals
const child = { __proto__: base, n: "child", m() { return "child " + super.m() + super["g"] + super.nothing; }, get g() { return "own " + super.g; }, set g(v) { super.g = v + 1; super.other = v; }, arrow() { return (() => super.m())(); }, *gen() { yield super.m(); yield super[yield "k"]; }, async as() { return super.m(); }, [s]() { return super.m.call({ n: "else" }); } };
log(child.m(), child.g, child.arrow(), child[s]()); child.g = 5; log(show(child)); { const g = child.gen(); log(g.next().value, g.next().value, g.next("g").value); }
attempt("super of null", () => { const o = { __proto__: null, m() { return super.x; } }; return o.m(); });
attempt("super set null", () => { const o = { __proto__: null, m() { super.x = 1; } }; return o.m(); });
attempt("super moved", () => { const p = { m: child.m, n: "p" }; return p.m(); });
attempt("super changes", () => { const o = { m() { return super.v; } }; Object.setPrototypeOf(o, { v: "one" }); const a = o.m(); Object.setPrototypeOf(o, { v: "two" }); return a + o.m(); });
attempt("super key churns", () => { const o = { t: "t" + churn(), m() { return super[{ toString() { churn(3000); return "v"; } }]; } }; Object.setPrototypeOf(o, { get v() { churn(3000); return "kept " + this.t; } }); return o.m(); });
attempt("super frozen", () => { "use strict"; const o = { __proto__: { get r() { return 1; } }, m() { super.r = 2; } }; return o.m(); });
attempt("super on frozen this", () => { const o = Object.freeze({ m() { super.zz = 2; } }); try { return o.m(); } catch (e) { return e.constructor.name; } });
// templates
const tag = (t, ...v) => t; const same = () => tag`a${1}b${2}c`; const other = () => tag`a${1}b${2}c`;
log(same() === same(), same() === other(), Object.isFrozen(same()), Object.isFrozen(same().raw), JSON.stringify(same()), JSON.stringify(same().raw), Array.isArray(same().raw));
{ const t = tag`\unicode ${1} \n \x41 \u{1F600}`; log(t[0] === undefined, t.raw[0], JSON.stringify(t[1]), t.raw[1]); } { const o = { t(x) { return this === o && x.raw[0]; } }; log(o.t`q\n`, tag``.length, tag``[0] === ""); }
const cls = []; for (let i = 0; i < 3; i++) cls.push(tag`x${i}`); log(cls[0] === cls[1], cls[1] === cls[2]);
log(`${1}${"a"}${null}${undefined}${[1, 2]}${{ toString() { churn(); return "obj"; } }}${1n}${-0}`); attempt("symbol in template", () => `a${Symbol("q")}`);
attempt("template order", () => `${{ toString() { log("first"); churn(500); return "1" + churn(); } }}${{ toString() { log("second"); churn(500); return "2" + churn(); } }}${{ valueOf() { return 9; } }}`);
// regular expressions are new each time
const re = () => /a(b)/g; { const a = re(), b = re(); a.lastIndex = 5; log(a === b, b.lastIndex, a.flags, a.source, "xab".replace(re(), "[$1]")); }
// functions and what they are called
{ const f = [() => 1, function () { }, class { }]; log(f.map((x) => JSON.stringify(x.name)).join()); let a = () => 1, b; b = function () { }; const { c = () => 3 } = {}; log(a.name, b.name, c.name); }
// lists
attempt("list", () => ({ l: [1, , 3, ...[4, , 6], ..."ab", ...new Set([7]), ,] })); log(1 in [1, , 3], 1 in [...[1, , 3]], [, ,].length, [...[]].length);
attempt("list spread throws", () => [l("a"), ...{ [Symbol.iterator]() { return { next() { throw new Error("n"); } }; } }, l("never")]); attempt("list not iterable", () => [...{}]); attempt("list of 5", () => [...5]); attempt("undefined spread", () => [...undefined]);
attempt("list held", () => ({ l: [{ a: "a" + churn() }, ...(function* () { churn(3000); yield { b: "b" + churn() }; churn(3000); yield "c" + churn(); })(), churn(3000)] }));
attempt("spread shrinks", () => { const src = [1, , 3, 4, 5]; Object.defineProperty(Array.prototype, 1, { configurable: true, get() { src.length = 3; return "p"; } }); try { return { a: [...src] }; } finally { delete Array.prototype[1]; } });
attempt("spread grows", () => { const src = [1, , 3]; Object.defineProperty(Array.prototype, 1, { configurable: true, get() { if (src.length < 5) src.push("more"); return "p"; } }); try { return { a: [...src], b: ((...x) => x)(...src) }; } finally { delete Array.prototype[1]; } });
console.log(out.join("\n"));
