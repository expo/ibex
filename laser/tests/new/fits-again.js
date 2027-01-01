// 1. Primitive/object fits() discrimination across overloaded clones
function over(a, b) {
  if (typeof a === "number") return "N:" + (a + (typeof b === "number" ? b : 0));
  if (typeof a === "string") return "S:" + a + ":" + String(b);
  if (typeof a === "boolean") return "B:" + (a ? 1 : 0) + ":" + typeof b;
  if (a === null) return "NULL:" + String(b);
  if (a === undefined) return "UNDEF:" + String(b);
  if (Array.isArray(a)) return "A:" + a.length + ":" + String(b);
  return "O:" + (a.x ?? "none") + ":" + (a.y ?? "none") + ":" + String(b);
}

// Train multiple shapes & primitives so clones & negmap are heavily exercised
const shapes = [
  { x: 1, y: 2 },
  { y: 3, x: 4 },
  { a: 1, b: 2 },
  { c: 3 },
  Object.create({ x: 99 }),
  new Map(),
  new Set(),
  new Uint8Array(4),
  new Date(1000),
  /abc/,
  function f() {},
];
for (let i = 0; i < 40; i++) {
  over(i, i + 1);
  over("s" + i, i);
  over(i % 2 === 0, i);
  over(null, i);
  over(undefined, i);
  over([i, i + 1], i);
  over(shapes[i % shapes.length], i);
}

const out = [];
out.push(over(0, 0));
out.push(over(-0, 1));
out.push(over(NaN, 1));
out.push(over(Infinity, -Infinity));
out.push(over(1.5, 2.5));
out.push(over(true, false));
out.push(over(false, true));
out.push(over(null, undefined));
out.push(over(undefined, null));
out.push(over("", "x"));
out.push(over("abc", null));
out.push(over([1, 2, 3], "a"));
for (const s of shapes) out.push(over(s, 7));

// 2. Integer vs float exact range edge cases (safe int boundary, -0, NaN)
function numEdge(x) {
  return (x === 0 ? (1 / x < 0 ? "-0" : "+0") : String(x)) + "|" + (typeof x);
}
for (let i = 0; i < 30; i++) numEdge(i);
out.push(numEdge(0));
out.push(numEdge(-0));
out.push(numEdge(NaN));
out.push(numEdge(9007199254740991));
out.push(numEdge(9007199254740992));
out.push(numEdge(-9007199254740992));
out.push(numEdge(1e20));
out.push(numEdge(true));
out.push(numEdge(false));
out.push(numEdge(null));
out.push(numEdge(undefined));

// 3. g_get on compiled records (KT[h].mine): present own, absent own, inherited proto, proto getter, symbol-promoted K_FWD!
class Rec {
  constructor(a, b) { this.a = a; this.b = b; }
  method() { return this.a + this.b; }
  get dyn() { return this.a * 10 + this.b; }
}
const sym = Symbol("s");
const r1 = new Rec(3, 4);
const r2 = new Rec(5, 6);
r2[sym] = 42; // promotes r2 to K_FWD -> G_OBJ!
const r3 = { a: 7, b: 8 };
r3[sym] = 99;
const r4 = { a: 9, c: 10 };
const r5 = Object.create(r1);
r5.b = 40;

function readAll(o) {
  return [
    o.a,
    o.b,
    o.missing,
    typeof o.method === "function" ? o.method() : "no",
    o.dyn,
    o.toString ? typeof o.toString : "none",
    o[sym],
  ].join(",");
}
for (let i = 0; i < 50; i++) {
  readAll(r1); readAll(r2); readAll(r3); readAll(r4); readAll(r5);
}
for (const o of [r1, r2, r3, r4, r5]) out.push(readAll(o));

// 4. Mutate prototype AFTER mega cache warms up (epoch invalidation!)
Rec.prototype.missing = "added_on_proto";
Object.defineProperty(Rec.prototype, "dyn", { get() { return this.a * 100 + this.b; }, configurable: true });
for (const o of [r1, r2, r5]) out.push("AFTER:" + readAll(o));

// 5. Delete property on K_FWD object and re-read
delete r2.a;
delete r3.b;
out.push("DEL:" + readAll(r2));
out.push("DEL:" + readAll(r3));

// 6. Many distinct object shapes (overflow negmap/kind table churn + GC stress)
let sum = 0;
for (let i = 0; i < 500; i++) {
  const o = { x: i };
  o["k" + (i % 60)] = i;
  if (i % 7 === 0) o[sym] = i;
  sum += over(o, i).length;
}
out.push("CHURN:" + sum);

console.log(out.join("\n"));
