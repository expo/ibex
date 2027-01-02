// Arguments that always were numbers or text in training, behind a table of functions.
const kinds = new Map();
function kind(name, o) { kinds.set(name, o); }
kind("int", { test: function (source) { let v = source, sign = 1; if (v[0] === "-" || v[0] === "+") { if (v[0] === "-") sign = -1; v = v.slice(1); } if (v === "0") return 0; let n = 0; for (let i = 0; i < v.length; i++) n = n * 10 + v.charCodeAt(i) - 48; return sign * n; } });
kind("html", { test: function (e) { if (e.length === 0 || /["&<]/.test(e) === false) return e; let t = 0, r = 0, n = "", o = ""; for (; r < e.length; r++) { switch (e.charCodeAt(r)) { case 34: o = "&quot;"; break; case 38: o = "&amp;"; break; case 60: o = "&lt;"; break; default: continue; } r !== t && (n += e.slice(t, r)); n += o; t = r + 1; } return r !== t && (n += e.slice(t, r)), n; } });
kind("num", { test: function (x) { return x * 2 + 1; } });
const text = JSON.parse('{"int":["12","-7","+35","0"],"html":["a<b","plain","\\"x\\" & y",""],"num":[1,2,3,4]}');
let s = 0, out = "";
for (let i = 0; i < 2000; i++) for (const k in text) { const r = kinds.get(k).test(text[k][i & 3]); if (typeof r === "number") s += r; else out = r + (i & 1); }
console.log(s, out);
