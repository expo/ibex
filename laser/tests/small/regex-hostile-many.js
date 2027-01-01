// Expressions that are meant to break something. Each has to end, with an answer or with an error that can be caught.
const kind = f => { try { return String(f()); } catch (e) { return e instanceof SyntaxError ? "SyntaxError" : e instanceof RangeError ? "RangeError" : e.name + ": " + e.message; } };
const either = (what, f, ...ok) => { const x = kind(f); console.log(what, ok.includes(x) ? "ends well" : "ends with " + x.slice(0, 200)); }; // Node has other limits, so more than one way to end is right
const rep = (s, n) => s.repeat(n);
// Expressions that make others while they work, and very many of them
{ let n = 0; const go = (d) => "aXbX".replace(/X/g, () => { n++; return d ? go(d - 1).length : new RegExp("a{" + n + "}").source.length; }); console.log(go(6), n); }
{ const l = []; for (let i = 0; i < 30000; i++) { const r = new RegExp("a" + i + "|(b" + i + ")", i & 1 ? "g" : ""); if (!r.test("b" + i)) console.log("wrong", i); if (i % 1000 === 0) l.push(r); } console.log(l.every((r, i) => r.source === "a" + i * 1000 + "|(b" + i * 1000 + ")" && (r.lastIndex = 0, r.exec("..b" + i * 1000)[1] === "b" + i * 1000))); }
{ let s = "x"; for (let i = 0; i < 26; i++) s = s.replace(/^/, "$'$'").slice(0, 1 << 20); console.log(s.length); either("too long", () => rep("ab", 1 << 20).replace(/a/g, "$`").length, "RangeError", "Error"); }
{ const r = /a/g; Object.defineProperty(r, "lastIndex", { writable: false }); console.log(kind(() => "aa".replace(r, "b")), kind(() => "aa".match(r)), kind(() => r.exec("b"))); }
