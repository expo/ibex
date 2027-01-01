// Several spreads in one call, also of what the call changes.
function a(u, p) { const i = ["class"]; i.push(...u, ...p); return i; }
function b(u, p) { const i = ["class"]; return i.push(...u, ...p), i.push("z"), i; }
function c(u, p) { const i = ["class", ["x"]]; let r; return u.length > 5 ? (r = 1, i.push([...u, p])) : i.push(...u, ...p), !r && p.length > 9 ? i.push(7) : i.push(" "), i; }
function d(u, p) { const i = []; const n = i.push(1, ...u, 2, ...p, 3); i.push(n); return i; }
function e(u, p) { const i = ["q"]; i.unshift(...u, ...p); return i; }
function f(u, p) { const i = [...u]; i.push(...i, "m", ...i); i.push(1, ...i); i.push(...i); return i; }
const rest = (x, ...l) => [x, l.length, l], three = (x, y, z) => [x, y, z]; class K { constructor(x, y, ...z) { this.x = x; this.y = y; this.z = z } }
function g(u, p) { return [rest(...u, 0, ...p), three(...p, ...u), three(9, ...u, 8), new K(...u, ...p), new K(...u, 5)] }
const h = (u, p) => [Math.max(...p.map(x => String(x).length), 1, ...u.map(x => String(x).length)), String.fromCharCode(...u.map((_, i) => 65 + i), 97, ...p.map((_, i) => 98 + i))];
let last; for (let k = 0; k < 300; k++) { last = []; for (const t of [a, b, c, d, e, f, g, h]) { last.push(t.name + " " + JSON.stringify(t([" ", "", ["A"]], [" ", ["ext", ["B"]], "", ""]))); t([1], ["a", null]); t([], []) } }
console.log(last.join("\n")); function* gen() { yield 1; yield 2 } console.log(rest(...gen(), ..."ab", ...new Set([7]), ...new Map([[1, 2]])));
try { rest(...[1], ...5) } catch (e) { console.log(e.name) } function sum() { return [...arguments].join() } console.log(sum(...[1, 2], ...[3]), sum.call(null, ...[1], 2));
