// Text that grows with += can be changed in place, which nothing may ever notice.
const show = (name, ...x) => console.log(name, x.map((s) => (typeof s === "string" && s.length > 60 ? s.slice(0, 20) + "…" + s.slice(-20) + " " + s.length : s)));
const bit = "0123456789abcdef";
const sum = (s) => { let h = 7; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return h };
// A variable of the function.
function local(n) { let s = ""; for (let i = 0; i < n; i++) s += bit + i; return s }
show("local", local(3), local(500), sum(local(500)));
// Every stage is kept, so none may change later.
function stages(n) { const all = []; let s = "start"; for (let i = 0; i < n; i++) { s += bit; all.push(s) } return all }
show("stages", stages(40).map((s) => s.length).join(), stages(40).every((s, i) => s === "start" + bit.repeat(i + 1)));
function copies(n) { let s = bit.repeat(9), old = s; for (let i = 0; i < n; i++) { const before = s; s += i; if (i % 7 === 3) old = before } return [s, old] }
show("copies", ...copies(50));
function lines(n) { const out = []; let line = ""; for (let i = 0; i < n; i++) { line += bit; if (line.length > 150) { out.push(line); line = "" } } out.push(line); return out }
show("lines", lines(100).map((l) => l.length).join(), new Set(lines(100)).size);
function outer(n) { const out = []; let s = ""; for (let i = 0; i < n; i++) { for (let j = 0; j < 30; j++) s += bit; out.push(s); s += "|" } return out }
show("outer", outer(6).map((s) => s.length + ":" + sum(s)).join());
function two(n) { let a = "", b = ""; for (let i = 0; i < n; i++) { a += bit; b += a.length > b.length ? "xy" : "z"; if (i === 60) b = a } return [a, b] }
show("two", ...two(100));
function swap(n) { let a = "<", b = ">"; for (let i = 0; i < n; i++) { a += bit; const t = a; a = b; b = t } return [a, b] }
show("swap", ...swap(60));
function chain(n) { let s = ""; for (let i = 0; i < n; i++) s = s + "<" + i + ">" + (i % 3 ? null : undefined) + 1.5 + true; return s }
show("chain", chain(40), sum(chain(40)));
function doubled() { let s = bit; for (let i = 0; i < 6; i++) s += s; return s }
show("doubled", doubled(), sum(doubled()));
function wide(n) { let s = ""; for (let i = 0; i < n; i++) s += i === 20 ? "→" : i % 5 ? "ascii" : "é"; return s }
show("wide", wide(60), sum(wide(60)), wide(21).charCodeAt(wide(21).length - 1));
function last(n) { let s = "", k = 0; for (let i = 0; i < n; i++) { s += i % 4 ? "ab" : "a,"; if (s[s.length - 1] === ",") k++; if (s.length % 5 === 0) k += 100 } return [s, k] }
show("last", ...last(90));
function caught(n) { let s = ""; try { for (let i = 0; i < n; i++) { s += bit; if (i === 20) throw s } } catch (e) { s += "!"; return [s, e, s === e + "!"] } }
show("caught", ...caught(30));
function* gen(n) { let s = ""; for (let i = 0; i < n; i++) { s += bit; yield s } return s }
show("gen", [...gen(20)].every((s, i) => s === bit.repeat(i + 1)));
function fork(n) { let s = ""; for (let i = 0; i < n; i++) s += bit; let u = s; for (let i = 0; i < n; i++) u += "x"; return [s, u] }
show("fork", ...fork(20));
function twins(n) { let s = ""; for (let i = 0; i < n; i++) s += bit; let a = s, b = s; for (let i = 0; i < n; i++) { a += "x"; b += "yz" } return [a, b] }
show("twins", ...twins(20));
function later(n) { let s = "", k = 0; for (let i = 0; i < n; i++) { s += bit; const t = s + "!"; k += t.length } return [s, k] }
show("later", ...later(30));
function cell(n) { const keep = []; let s = ""; const add = (x) => { s += x }; for (let i = 0; i < n; i++) { add(bit); if (i % 9 === 8) { const t = s; keep.push(t) } } return keep }
show("cell", cell(60).map((s) => s.length + ":" + sum(s)).join());
const deep = (d) => { let s = "<" + d; for (let i = 0; i < 3; i++) s += d ? deep(d - 1) : bit; s += ">"; return s };
show("deep", deep(4), sum(deep(4)));
// Variables in closures.
function closure(n) { let s = ""; const add = (x) => { s += x }, get = () => s; const seen = []; for (let i = 0; i < n; i++) { add(bit); if (i % 9 === 0) seen.push(get()) } return [s, seen.map((x) => x.length).join(), seen.every((x, i) => x === bit.repeat(i * 9 + 1))] }
show("closure", ...closure(60));
function inside(n) { let s = ""; const add = (x) => { s += x; return "." }; for (let i = 0; i < n; i++) s += add(bit); const t = s; s += add("#"); return [s, t] }
show("inside", ...inside(40));
function reset(n) { let s = ""; const clear = (x) => { const t = s; s = x; return t.length }; for (let i = 0; i < n; i++) { s += bit; if (i % 11 === 10) s += clear("~" + i) } return s }
show("reset", reset(60), sum(reset(60)));
function objects(n) { let s = bit.repeat(8); const o = { toString() { s += "?"; return "o" + s.length } }; for (let i = 0; i < n; i++) s += o; return s }
show("objects", objects(12));
function numbers(n) { let a = 0, b = ""; const f = (x) => { a += x; b += x }; for (let i = 0; i < n; i++) f(i); return [a, b] }
show("numbers", ...numbers(80));
function early() { const f = () => { v += "x" }; try { f() } catch (e) { console.log(e.name, e.message) } let v = "v"; for (let i = 0; i < 3; i++) f(); return v }
show("early", early());
// Globals.
let text = "", other = "", kept = [];
const put = (x) => { text += x; return text.length % 2 ? "" : "e" };
for (let i = 0; i < 60; i++) { put(bit + i); other += text.length > 200 ? "b" : "a"; if (i % 13 === 5) kept.push(text) }
show("globals", text, other, kept.map((s) => s.length + ":" + sum(s)).join());
for (let i = 0; i < 20; i++) text += put("[" + i + "]");
show("globals", text, sum(text), kept.map((s) => s.length + ":" + sum(s)).join());
text = "new"; for (let i = 0; i < 20; i++) { const t = text; text += bit; if (!text.startsWith(t) || t.length !== 3 + 16 * i) console.log("bad", i) }
show("globals", text, typeof text, [text].length);
{ let s = ""; for (const x of bit) { s += x; s += "é→"[x % 2 || 0] } show("mixed", s) }
const big = []; for (let r = 0; r < 3; r++) { let s = ""; for (let i = 0; i < 20000; i++) s += "0123456789"[i % 10]; big.push(s) } show("big", big[0] === big[1], big[2].length, sum(big[1]));
