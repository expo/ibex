// Short texts that are put together piece by piece, while others keep what they were
const log = (...a) => console.log(a.map((x) => typeof x === "string" ? JSON.stringify(x) : String(x)).join(" "));
const L = 'id,"a,b",,x,longer field,"q",é,日本,end'; const parse = (l) => { const out = []; let cur = "", q = false; for (let i = 0; i < l.length; i++) { const c = l[i]; if (c === '"') q = !q; else if (c === "," && !q) { out.push(cur); cur = ""; } else cur += c; } out.push(cur); return out; };
for (let i = 0; i < 50; i++) { const r = parse(L); if (i % 25 === 0) log(r.join("|"), r.length); }
const kept = [], o = {}, m = new Map(), s = new Set(); let t = ""; for (let i = 0; i < 40; i++) { t += "abc"[i % 3]; kept.push(t); o[t] = i; m.set(t, i); s.add(t); } log(kept[0], kept[5], kept[39], Object.keys(o).length, o.abc, m.get("abca"), s.has("ab"), s.size);
// as a key, and longer after that
const seen = {}; for (let k = 0; k < 30; k++) { let w = ""; for (let i = 0; i < 12; i++) { w += "xy"[(k >> i) & 1]; if (i === 3) seen[w] = (seen[w] ?? 0) + 1; if (i === 6 && w in seen) log("odd"); } seen[w] = k; } log(Object.keys(seen).length, seen.xxxx, seen.yxxx);
let g = ""; const f = () => g; const before = []; for (let i = 0; i < 20; i++) { g += i; before.push(f()); } log(before[3], before[9], g);
function pair(n) { let a = "", b = ""; for (let i = 0; i < n; i++) { a += i % 10; b = a; if (i % 3) b += "-"; a += b.length % 7; } return [a, b]; } log(...pair(9), ...pair(3));
const num = (n) => { let r = ""; do { r += n % 7; n = n / 7 | 0; } while (n); return r; }; log(num(0), num(123456), num(6));
let wide = "a"; for (let i = 0; i < 9; i++) { wide += i === 4 ? "λ" : "b"; if (i % 4 === 0) kept.push(wide); } log(wide, wide.length, ...kept.slice(-3));
const same = (a) => { let x = a; x += "1"; let y = a; y += "2"; return x + y + a; }; log(same("p"), same(""), same("0123456789"), same("λ"));
let u = ""; for (let i = 0; i < 300; i++) { u += "z"; if (u.length === 7 || u.length === 8 || u.length === 9 || u.length === 100) log(u === "z".repeat(u.length), u.slice(-2), u.charCodeAt(u.length - 1), u.charCodeAt(u.length)); } log(u.length, u === "z".repeat(300));
class T { constructor() { this.s = ""; } add(c) { this.s += c; return this; } } const a1 = new T(), a2 = new T(); for (let i = 0; i < 25; i++) { a1.add("m"); a2.add("n"); if (i === 10) a2.s = a1.s; } log(a1.s, a2.s);
