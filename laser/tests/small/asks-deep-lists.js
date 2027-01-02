// Lists, texts and rest parameters at the very end of the stack: an error that can be caught, and all goes on afterwards.
"use strict";
let deepest = 0, seen = 0;
const rest = (...l) => l.length, list = (a, b) => [a, b, a, b, a, b], text = (a, b) => `${a}-${b}-${a}-${b}`, any = (f, ...l) => f(...l);
function down(n, x) { deepest = n; const l = list(n, x), t = text(n, x); seen += rest(n, x, l, t) + any(rest, n, l) + l.length; return down(n + 1, t.length > 50 ? "s" : x) + l.length + t.length; }
for (let i = 0; i < 3; i++) { try { down(0, "x"); } catch (e) { console.log(e instanceof RangeError, deepest > 500, seen > deepest * 11); } seen = 0; }
const sorted = [3, 1, 2].sort((a, b) => a - b); console.log(rest(1, 2, 3), list(1, 2).join(), text("a", 1), sorted.join());
