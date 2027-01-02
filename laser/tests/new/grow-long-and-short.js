// A long text that is put together while many short ones are: each keeps what it had. (Speed: tools/keep.py, preact-ssr.)
function esc(e) { let t = 0, n = ""; for (let r = 0; r < e.length; r++) { const c = e.charCodeAt(r); if (c !== 60 && c !== 38) continue; n += e.slice(t, r); n += c === 60 ? "&lt;" : "&amp;"; t = r + 1; } return n + e.slice(t); }
let html = "", all = 0; const kept = [];
for (let i = 0; i < 4000; i++) { html += "<p>"; html += esc("a<b & c" + i % 7); if (i % 500 === 0) kept.push(html); let short = ""; for (let k = 0; k < 6; k++) short += String.fromCharCode(97 + (i + k) % 26); html += short; html += "</p>"; all += short.length; }
let h = 0; for (let i = 0; i < html.length; i++) h = (h * 31 + html.charCodeAt(i)) | 0; console.log(html.length, h, all, kept.map((k) => k.length + k.slice(-9)).join());
// Several long ones by turns, short ones in between, wide ones too, and copies that must not change.
const l = ["", "", "", "", ""], was = []; for (let i = 0; i < 3000; i++) { const k = i % 5; const before = l[k]; l[k] += "x" + i; let s = "é"; s += i; s += "-"; if (i % 97 === 0) { l[k] += "ж" + s; was.push([before.length, before.slice(-6), l[k].slice(-8)]); } else l[k] += s; if (i % 701 === 0) l[k] = ""; }
console.log(l.map((s) => s.length + ":" + s.slice(0, 12) + ".." + s.slice(-12)).join(" "), JSON.stringify(was.slice(-4)), was.length);
const o = { t: "" }; let u = o.t; for (let i = 0; i < 1200; i++) { u += "ab"; if (i % 100 === 99) { o.t = u; u += "!"; if (o.t.length === u.length) throw new Error("shared"); u = o.t; } let q = ""; for (let k = 0; k < 9; k++) q += k; } console.log(o.t.length, u === o.t, u.slice(-5));
