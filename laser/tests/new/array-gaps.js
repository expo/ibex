// Arrays with gaps.
function rev(a, b) { for (let i = a.length - 1; i >= 0; --i) b[i] = a[i]; return b; }
function sum(a) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] | 0; return s; }
function sumd(a) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return s; }
function make(n) { const a = []; for (let i = 0; i < n; i++) a.push(i * 3 - 5); return a; }
function sized(n) { let size; if (n) size = n; const a = new Array(size); for (let i = 0; i < size; i++) a[i] = i * 0.5; return a; }
let out = [];
for (let k = 1; k < 40; k++) { out.push(sum(rev(make(k), []))); out.push(sumd(sized(k))); }
console.log(out.join());
const g = rev(make(5), []); g[9] = 7; console.log(g.length, g[7], sum(g), 7 in g, 9 in g, g.indexOf(undefined), g.includes(undefined), JSON.stringify(g), g.join("-"));
g[1] = -2147483648; console.log(g[1], sum(g)); g[2] = 2.5; console.log(g[2], g.length, g.slice(1, 4), sumd(g));
const h = rev(make(4), []); h.push(-2147483648); h.length = 8; console.log(h.length, h[4], h[6], Object.keys(h).join(), h.map((x) => x + 1).length);
let c = 0; h.forEach(() => c++); console.log(c, h.pop(), h.length, h.sort((a, b) => b - a).slice(0, 5), h.reverse().length, h.concat([1, 2]).length, [...h].length, h.fill(3)[7 - 1]);
const e = new Array(3); console.log(e.length, e[0], 0 in e, new Array("x").length, new Array(undefined).length, sized(0).length);
try { new Array(-1); } catch (x) { console.log(x instanceof RangeError); }
const far = rev(make(3), []); far[100000000] = 1; console.log(far.length, far[50], sumd(far.slice(0, 3)));
