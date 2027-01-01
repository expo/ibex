// An object that often has another form than most, looked at again and again in one function, with calls in between.
const ignore = { a: 1 };
function options(k) {
  const o = { printer: { print: (n, e) => n.v + e.width, has: k % 3 === 0 ? (n) => n.v > 5 : undefined }, width: k, cursor: null, before: undefined, after: k & 1 ? ignore : null };
  if (k % 4 === 0) { o["extra" + k] = k; delete o.before; }
  if (k % 5 === 0) Object.defineProperty(o, "cursor", { get() { return ignore; }, enumerable: true });
  return k % 7 === 0 ? { ...o, more: k } : o;
}
function print(n, e, seen) {
  const { printer: p } = e; let a;
  switch (p.has?.(n) ? (a = "ignored") : seen.has(n) ? (a = seen.get(n)) : (a = p.print(n, e)), n) {
    case e.cursor: a = "[" + a + "]"; break;
    case e.before: a = "<" + a; break;
    case e.after: a = a + ">"; break;
  }
  for (let i = 0; i < 3; i++) a += e.width + (e.extra8 ?? "") + (e.cursor === n ? "c" : "");
  if (p.touch && p.touch(n)) a += e.width;
  return a;
}
let h = 0; const seen = new Map([[ignore, "seen"]]);
const all = Array.from({ length: 24 }, (_, k) => options(k)), nodes = [ignore, { v: 1 }, { v: 9 }, { v: 3, w: 2 }];
for (let r = 0; r < 60; r++) for (const e of all) for (const n of nodes) { const s = print(n, e, seen); for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0; if (r === 0) console.log(s); }
console.log(h);
