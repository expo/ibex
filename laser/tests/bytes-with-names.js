// Arrays of bytes that get a property or another prototype while loops go over them that do many turns at once.
function put(str, out, at, each) { const n = str.length; let o = at, pos = 0; while (pos < n) { const v = str.charCodeAt(pos++); if ((v & 0xffffff80) === 0) { out[o++] = v; continue; } each(out, pos); out[o++] = v >> 6 & 31 | 192; out[o++] = v & 63 | 128; } return o; }
function less(str, out) { let o = 0; for (let i = 0; i < str.length; i++) { const v = str.charCodeAt(i); if (v < 128) out[o++] = v; else out[o++] = 1; } return o; }
function units(from, end) { const l = []; let i = 0; while (i < end) { const b = from[i++]; if ((b & 128) === 0) { l.push(b); continue; } l.push(0); } return l; }
function same(a, b, off, n) { for (let i = 0; i < n; i++) { if (a[i] !== b[off + i]) return i; } return n; }
const text = "a text with \u00e9 and \u00fc in it, and more of it \u00ff than fits";
const nothing = () => {}, name = (o) => { o.extra = (o.extra || 0) + 1; }, proto = (o) => { Object.setPrototypeOf(o, Object.create(Object.getPrototypeOf(o))); }, fixed = (o) => { Object.preventExtensions(o); };
let turn = 0;
for (const f of [nothing, nothing, name, proto, fixed, (o) => { if (turn++ % 2) o["n" + turn] = turn; }]) {
  const a = new Uint8Array(64), b = new Uint8Array(80), before = new Uint8Array(8).fill(7);
  const k = put(text, a, 0, f); b.set(a, 5); const after = new Uint8Array(8).fill(9);
  const l = less(text, a); f(a); f(b);
  console.log(k, l, same(a, b, 5, 60), units(a, 20).join(), units(b, 30).length, a.join(), b.join(), Object.keys(a).slice(64).join(), before.join(), after.join());
}
