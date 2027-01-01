var odd = 1 < 2, other = "other";
class Node2 { constructor(a, kind) { this.a = a; this.kind = kind; this.next = null; } }
const list = [];
for (let i = 0; i < 300; i++) list.push(new Node2(i, i % 50 === 7 && odd ? other : "plain"));
function count(l) { let n = 0, t = ""; for (let i = 0; i < l.length; i++) { const k = l[i].kind; if (k === "plain") n++; else t += k; } return n + t; }
function first(o) { return o.kind; }
function flag(o) { return o.next === null ? "none" : "some"; }
let s = 0; for (let i = 0; i < 400; i++) { s += count(list).length; first(list[i % 300]); flag(list[i % 300]); }
if (odd) list[3].next = list[4];
console.log(s, count(list), first(list[7]), flag(list[3]), flag(list[5]), list.map(first).join("").length);
