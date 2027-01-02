"use strict";
// Lists with nearly nothing in them: far places lie in a dictionary, and the room behind the end can have anything in it. Only what goes over few places.
const F = 1000100, few = (l) => l.length + ":" + (0 in l) + l[0] + (1 in l) + l[1] + (2 in l) + l[2] + (3 in l) + l[3] + (l.length - 2 in l) + l.at(-2) + l.at(-1);
const say = (name, f) => { let s; try { s = f(); } catch (e) { s = e.name; } console.log(name, s); };
const made = () => { const s = [1, 2, 9]; s.pop(); s[F] = 0; return s; };
say("after pop", () => { const l = [1, 2, 3, 4]; l.pop(); l.pop(); l[F] = 1; const a = few(l); l.length = 5; return a + " " + few(l); });
say("after shift", () => { const l = [1, 2, 3, 4, 5, 6]; l.shift(); l.splice(1, 2); l.length = 2000000; const a = few(l); l.length = 6; return a + " " + few(l); });
say("push", () => { const s = made(); s.push(5, "x"); return few(s); }); say("pop", () => { const s = made(); return s.pop() + few(s); }); say("at", () => { const s = made(); return s.at(-1) + " " + s.at(5) + " " + s.at(-F - 1); });
say("the end of it", () => { const s = made(); return few(s.slice(-3)) + few(s.splice(-2, 2, "a", "b")) + few(s) + s.lastIndexOf("b") + s.indexOf("a", -3) + few(s.fill(8, -1)) + few(s.copyWithin(-3, 0, 2)); });
say("found soon", () => { const s = made(); return s.includes(undefined) + " " + s.indexOf(2) + s.some((x) => x === 2) + s.findIndex((x) => x === undefined) + s.findLastIndex((x) => x === 0); });
say("species", () => { const l = [1, 2]; l.constructor = { [Symbol.species]: function () { const s = [7, 8, 9]; s.length = 0; s.length = 1500000; return s; } }; const r = l.slice(); return few(r); });
say("60 million", () => { const l = new Array(6e7); l[5] = 1; return l.length + " " + l.indexOf(1) + (5 in l) + (6 in l); });
