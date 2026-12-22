function make(a, b, c) {
    return {a, b, c, constant: 17};
}

function join(a, b) {
    return a + b + "!";
}

const results = [];
const fresh = make("one", "two", 9);
results.push(Object.getPrototypeOf(fresh) === Object.prototype, fresh.toString(),
    Object.keys(fresh).join(","), fresh.constant);
fresh.extra = 41;
results.push(fresh.a, fresh.b, fresh.c, fresh.extra);
const ref = {};
const mixed = make(ref, undefined, -0);
results.push(mixed.a === ref, mixed.b === undefined, Object.is(mixed.c, -0), mixed.constant);
results.push(make(null, true, 2.25).c, join("a", "b"), join(2, 5), join("é", "ÿ"),
    join("雪", "\ud800").charCodeAt(1), join("", "").length, join("a".repeat(256), "b").length);
let effects = "";
const first = {valueOf() { effects += "a"; return 4; }};
const next = {valueOf() { effects += "b"; return 3; }};
results.push(join(first, next), effects);
try { join({valueOf() { throw 7; }}, next); } catch (error) { results.push(error, effects); }
function copy(p) {
    const out = { a: p.a, b: p.b, c: p.c, d: p.d, e: p.e, f: p.f, g: p.g, h: p.h, i: p.i, j: p.j };
    if (out.j) out.saved = out.j;
    return out;
}
const item = {a: 1, b: "two", c: ref, d: false, e: 5, f: 6, g: 7, h: 8, i: 9, j: 10};
copy(item);
const snapshot = copy(item);
item.a = 3;
results.push(snapshot.a, snapshot.c === ref, copy(item).a);
item.a = 2.25;
const number = copy(item);
item.a = 8.5;
results.push(number.a, copy({d: 2, c: 1, b: 3, a: 4}).b);
const accessor = {get a() { this.b++; return 0; }, b: 7, c: null, d: 2};
results.push(copy(accessor).b, accessor.b);
results.push(snapshot.saved);
item.a = 3;
item.j = 2.25;
results.push(copy(item).saved);
let reads = 0;
Object.defineProperty(item, "j", { get() { return ++reads; } });
const observed = copy(item);
results.push(observed.j, observed.saved, reads);
console.log(results.join("|"));
