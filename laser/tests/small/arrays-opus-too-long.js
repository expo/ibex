// Heap 4000
"use strict";
// Texts that are too long. `join` is called from a variable, or compiled code does it by itself and runs out of memory (in C, `str_cat`).
const say = (name, f) => { let s; try { s = f(); } catch (e) { s = e.name; } console.log(name, s); };
const x = "x".repeat(2 ** 26); console.log(x.length);
const by = Array.prototype.join, join = (l, y) => by.call(l, y);
const some = (n, y) => { const l = []; for (let i = 0; i < n; i++) l.push(y); return l; };
say("just short enough", () => join(some(7, x), "").length); say("texts", () => join(some(9, x)).length); say("separators", () => join(some(10, ""), x).length); say("with a number", () => { const l = some(9, x); l.push(1.5); return join(l).length; });
say("one that is asked", () => { const l = some(9, x); l.push({ toString() { return "late"; } }); return join(l).length; }); say("to the locale", () => some(9, x).toLocaleString().length);
say("written out", () => join([x, x, x, x, x, x, x, x, x]).length);
