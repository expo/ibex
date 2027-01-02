// Errors with every kind of name, message and stack. The class comes from a list, as compiled programs lose the stack of an error whose class they know.
let s = 5; const pick = (l) => l[(s = (Math.imul(s, 1103515245) + 12345) >>> 0) % l.length]; const make = (T, ...a) => new (pick([T, T]))(...a);
class Mine extends Error { constructor(m) { super(m); } } class Named extends TypeError { get name() { return "Got"; } } class Error2 extends Error {} class Odd extends Error { toString() { return "odd"; } }
const names = [["a", 1], [null, 5], [], {}, null, undefined, 5, "", "Error", "Other", "TypeError", "x y"], stacks = [undefined, "", "Error: one\n    at f (x.js:1)", "TypeError: other", "Mine: m\n    at f (x.js:1)", "Error\n    at g (y.js:2:3)", "    at only (z.js:1)", "m", "Error: m [now]", null, 0, {}, ["l"]], texts = ["", "m", "one", "two\nlines", undefined];
const T = (n, f) => { try { f(); } catch (e) { console.log(n, "threw", e.name); } };
for (const C of [Error, RangeError, Mine, Named, Error2, Odd]) for (const st of stacks) for (const msg of texts) {
  T("plain", () => { const h = make(C, msg); h.stack = st; console.log(h, { h }); });
  for (const o of [{}, { depth: 0 }, { sorted: true, compact: false }]) { const name = pick(names); T("named", () => { const h = make(C, msg); h.stack = st; try { h.name = name; } catch {} if (o.sorted) h.key = [1]; console.dir(pick([h, { i: h }, [h]]), o); }); }
  T("cause", () => { const h = make(C, msg, { cause: pick(["c", null, undefined, { a: 1 }, 5]) }); h.stack = st; if (pick([0, 1])) h.cause = pick([make(Error, "in"), 1]); if (h.cause && h.cause.stack) h.cause.stack = pick(stacks); console.log(h); });
  T("message", () => { const h = make(C, "was"); h.stack = st; h.message = pick([msg, 5, null, { toString() { return "x"; } }]); console.log(h, `${pick([h.name, 1])}`); });
  T("format", () => { const h = make(C, msg); h.stack = st; console.log("%s|%o".slice(0, 2), h); console.log(String(h)); });
  T("proto", () => { const h = make(C, msg); h.stack = st; Object.setPrototypeOf(h, pick([null, Object.prototype, Mine.prototype, RangeError.prototype, Object.create(Error.prototype)])); console.log(h); });
  T("many", () => { const h = pick([0, 1]) ? new AggregateError([make(Error, "1"), 2], msg) : make(C, msg); h.stack = st; if (h.errors) { h.errors[0].stack = pick(stacks); } console.log(h); });
}
for (const tag of ["Tag", 5, undefined, ""]) for (const bad of [Symbol("s"), [Symbol("t")], Object.create(null), { toString() { throw 1; } }]) { const h = make(RangeError, "m"); h.stack = undefined; h.name = bad; h.other = 1; if (tag !== undefined) h[Symbol.toStringTag] = tag; T("bad name", () => console.log(h, [h])); const g = make(Error, "q"); g.stack = "Error: q"; g.name = bad; T("name", () => console.log(g)); T("deep", () => console.dir({ h }, { depth: 0 })); }
