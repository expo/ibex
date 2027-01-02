// One case for each thing that arrays.lsr, sorting.lsr and joining.lsr hold: something new that nothing else leads to, and then a call that collects and
// fills what is free with other things. Without the hold the result is another one.
const trash = () => { let l = []; for (let i = 0; i < 60; i++) l.push({ a: i, b: "trash " + i, c: [i, i + 0.5] }, "piece " + i + " of trash"); return l.length; };
const fresh = (i) => ({ name: "fresh " + i, list: [i, "x" + i] }), text = (i) => "a new text number " + i;
const show = (x) => JSON.stringify(x, (k, v) => v === undefined ? "undefined" : typeof v === "bigint" ? v + "n" : v);
const test = (name, f) => { let r; for (let i = 0; i < 3; i++) { try { r = show(f()); } catch (e) { r = e.name + ": " + e.message; } } console.log(name, r); };
// Something like a list whose elements are new each time that anybody asks, and which collects when it is told anything.
const lively = (n) => new Proxy({ length: n }, {
  get(o, k) { if (k === "length") return n; if (typeof k === "symbol") return undefined; const x = +k % 2 ? fresh(k) : text(k); return x; }, has(o, k) { trash(); return true; },
  set(o, k, x) { trash(); return true; }, deleteProperty() { trash(); return true; }, defineProperty(o, k, d) { trash(); return Reflect.defineProperty(o, k, { ...d, configurable: true }); }, getOwnPropertyDescriptor(o, k) { return Reflect.getOwnPropertyDescriptor(o, k); },
});
const seen = []; const listener = (n) => new Proxy({ length: n }, { get(o, k) { return k === "length" ? n : typeof k === "symbol" ? undefined : +k % 2 ? fresh(k) : text(k); }, has() { return true; }, set(o, k, x) { trash(); seen.push(k + "=" + show(x)); return true; }, deleteProperty(o, k) { trash(); seen.push("-" + k); return true; } });
const heard = (f) => { seen.length = 0; const x = f(); return [x, seen.slice()]; };
function Made() { const o = {}; return new Proxy(o, { defineProperty(t, k, d) { trash(); return Reflect.defineProperty(t, k, { ...d, configurable: true, writable: true }); }, set(t, k, x) { trash(); t[k] = x; return true; } }); }
const A = Array.prototype;

test("of", () => { const o = Array.of.call(Made, text(1), 2, fresh(3)); return [o.length, o[0], o[2]]; });
test("from the class", () => { const o = Array.from.call(Made, [1, 2, 3], (x) => { trash(); return fresh(x); }); return [o.length, o[0], o[2]]; });
test("from the class, like a list", () => { const o = Array.from.call(Made, { length: 3 }, (x, i) => { trash(); return fresh(i); }); return [o.length, o[0], o[2]]; });
test("from with a function", () => Array.from([1, 2, 3], (x, i) => { trash(); return fresh(x + i); }));
test("from something like a list", () => Array.from({ length: 4, 1: text(1), get 2() { return fresh(2); } }, (x, i) => { trash(); return [x, text(i)]; }));
test("from an iterator that is new", () => { const o = { get [Symbol.iterator]() { return function* () { yield text(1); trash(); yield fresh(2); trash(); yield text(3); }; } }; const r = Array.from.call(function () { trash(); this.l = 1; }, o, (x) => { trash(); return [x]; }); return [r[0], r[1], r[2], r.length]; });
test("from an iterator whose function is new", () => { const o = { get [Symbol.iterator]() { const own = [text(7), fresh(8)]; return function () { let i = 0; return { next: () => ({ done: i > 1, value: own[i++] }) }; }; } }; const r = Array.from.call(function () { trash(); }, o); return [r.length, r[0], r[1]]; });
test("from an iterator", () => Array.from({ [Symbol.iterator]() { let i = 0; return { next() { trash(); return { done: i > 3, value: text(i++) }; } }; } }, (x, i) => { trash(); return x + i; }));
Object.defineProperty(Number.prototype, "length", { get() { trash(); return this > 3 ? 3 : 2; }, configurable: true });
for (const i of [0, 1, 2]) Object.defineProperty(Number.prototype, i, { get() { trash(); return text(i + this); }, set(x) { trash(); }, configurable: true });
test("from a number", () => Array.from(5, (x, i) => { trash(); return [x, i]; }));
for (const name of ["at", "concat", "entries", "every", "filter", "find", "findIndex", "findLast", "flat", "flatMap", "forEach", "includes", "indexOf", "join", "keys", "lastIndexOf", "map", "reduce", "reduceRight", "slice", "some", "toLocaleString", "toReversed", "toSorted", "toSpliced", "toString", "values", "with"])
  test(name + " of a number", () => { let r = A[name].call(5, name === "at" || name === "with" ? 1 : name === "toSorted" ? undefined : name === "slice" || name === "toSpliced" ? 1 : name === "join" ? "/" : name === "flat" ? 2 : name === "includes" || name === "indexOf" || name === "lastIndexOf" ? text(6) : name === "concat" ? 1 : (x, y, z) => { trash(); return typeof z === "object" ? z + text(1) : [x, y]; }); if (r && r.next) r = [...r]; return r; });
for (const name of ["copyWithin", "fill", "pop", "push", "reverse", "shift", "sort", "splice", "unshift"])
  test(name + " of a number", () => { "use strict"; const r = A[name].call(5, 1, 0, 1); return typeof r === "object" && !Array.isArray(r) ? [typeof r, +r] : r; });
for (const i of [0, 1, 2, "length"]) delete Number.prototype[i];

test("pop", () => A.pop.call(lively(4))); test("shift", () => A.shift.call(lively(4)));
test("splice", () => heard(() => A.splice.call(listener(6), 1, 3, text(9)))); test("splice of a lively one", () => A.splice.call(lively(7), 2, 4));
test("slice", () => A.slice.call(lively(5), 1)); test("concat", () => [1].concat(lively(1), Object.defineProperty(lively(4), "x", { value: 1, configurable: true }), text(3)).length);
test("concat of what spreads", () => { const o = { length: 3, get 0() { trash(); return text(0); }, get 1() { trash(); return fresh(1); }, get 2() { trash(); return text(2); }, get [Symbol.isConcatSpreadable]() { trash(); return true; } }; return [text(7)].concat(o, o, text(8)); });
test("reverse", () => heard(() => { A.reverse.call(listener(5)); }));
test("unshift", () => heard(() => A.unshift.call(listener(3), text(1), fresh(2)))); test("copyWithin", () => heard(() => { A.copyWithin.call(listener(5), 0, 2); }));
test("map", () => [1, 2, 3].map((x) => { trash(); return fresh(x); })); test("map to another class", () => { class L extends Array {} return L.from([1, 2, 3]).map((x) => { trash(); return text(x); }); });
test("filter", () => A.filter.call(lively(6), (x, i) => { trash(); return i % 3 !== 1; })); test("filter whose argument goes", () => A.filter.call(lively(4), function (x) { arguments[0] = 1; x = 2; trash(); return true; }));
test("find", () => A.find.call(lively(6), (x, i) => { x = 0; trash(); return i === 3; })); test("findLast", () => A.findLast.call(lively(6), (x, i) => { x = 0; trash(); return i === 2; }));
test("find in a list that lets go", () => { const l = [fresh(1), fresh(2)]; return l.find((x, i) => { l.length = 0; x = null; trash(); return true; }); });
test("reduce", () => A.reduce.call(lively(5), (a, x) => { const y = [a, x].flat(); trash(); return y; })); test("reduceRight", () => A.reduceRight.call(lively(5), (a, x, i) => { const y = text(i); trash(); return a.length > 100 ? y : a + y; }, text(0)));
test("flat", () => [lively(3), [new Proxy([1, 2], { get(o, k) { trash(); return k === "length" ? 2 : fresh(k); } })], text(2)].flat(2));
const pieces = () => new Proxy([1, 2], { get(o, k) { if (typeof k !== "symbol") trash(); return k === "length" ? 2 : typeof k === "symbol" ? undefined : text(k); }, has() { return true; } });
test("flat of lists that are new", () => A.flat.call(new Proxy([1, 2], { get(o, k) { return k === "length" ? 2 : isNaN(String(k).replace(/\D+/, "x")) ? undefined : [[text(k)], pieces(), [fresh(k)], text(8)]; }, has() { return true; } }), 2));
test("flatMap", () => [1, 2].flatMap((x) => new Proxy([1, 2, 3], { get(o, k) { trash(); return k === "length" ? 3 : text(k + x); } }))); test("flatMap to lists", () => [1, 2, 3].flatMap((x) => { trash(); return [text(x), fresh(x)]; }));
test("toReversed", () => A.toReversed.call(lively(4))); test("toSpliced", () => A.toSpliced.call(lively(5), 1, 2, text(8), fresh(9))); test("with", () => A.with.call(lively(4), 2, fresh(5)));
const slow = (n) => { const o = { length: n }; for (let i = 0; i < n; i++) Object.defineProperty(o, i, { get() { trash(); return text(i * 7 % n); }, enumerable: true, configurable: true }); return o; };
test("toReversed with getters", () => A.toReversed.call(slow(4))); test("toSorted with getters", () => A.toSorted.call(slow(12))); test("with with getters", () => A.with.call(slow(4), 1, 1)); test("slice with getters", () => A.slice.call(slow(4), 1));
test("sort by a function", () => Array.from({ length: 200 }, (_, i) => ({ k: i * 37 % 100, i })).sort((a, b) => { if ((a.i & 15) === 0) trash(); return a.k - b.k; }).map((x) => x.k + ":" + x.i).join());
test("sort while the list lets go", () => { const l = Array.from({ length: 150 }, (_, i) => text(i * 53 % 150)); let n = 0; l.sort((a, b) => { if (n++ === 0) l.length = 0; if ((n & 7) === 0) trash(); return a < b ? -1 : a > b ? 1 : 0; }); return [l.length, l[0], l[149], l.join().length]; });
test("sort by what is made of them", () => { const l = Array.from({ length: 30 }, (_, i) => ({ toString() { trash(); return "text " + String(i * 7 % 30).padStart(3, "0"); }, i })); l.sort(); return l.map((x) => x.i); });
test("toSorted by valueOf", () => Array.from({ length: 80 }, (_, i) => i * 31 % 80).toSorted((a, b) => ({ valueOf() { trash(); return a - b; } })));
test("join", () => [1, { toString() { trash(); return text(1); } }, { toString() { trash(); return text(2); } }, null].join({ toString() { return text(0); } }));
test("join in itself", () => { const l = [1, [2, 3]]; l[1].push(l, l[1]); l.push(l); return [l.join("-"), String(l), l.toLocaleString()]; });
test("join after a throw", () => { const l = [1]; const bad = { toString() { trash(); throw new Error("no"); } }; l.push(bad); try { l.join(); } catch (e) { l[1] = 5; } return l.join() + [[l], l]; });
test("toLocaleString", () => [{ toLocaleString() { trash(); return text(1); } }, { toLocaleString() { trash(); return { toString() { trash(); return text(2); } }; } }, 3].toLocaleString());
function turned(l) { let n = 0; l.sort((a, b) => { if (++n === 3) { l.length = 1; for (const i of [1, 2, 4]) Object.defineProperty(l, i, { set(x) { trash(); seen.push(i + "=" + x); }, get() { return -1; }, configurable: true }); } return a - b; }); return l.length; }
test("sort of whole numbers whose list changes", () => { seen.length = 0; const n = turned([5, 3, 9, 1, 7, 2]); return [n, seen]; });
function cut() { const l = Array.prototype.slice.call(arguments, 1); trash(); return l; }
function cut2(a) { const s = [].slice; const l = s.call(arguments); trash(); return l; }
test("a piece of arguments", () => [cut(1, text(2), fresh(3)), cut2(text(1), 2), cut()]);
