// Stores to the elements of arrays that have, or had, something besides them.
const v = { p: 17 }, out = [];
const give = {
  none: a => {}, minus: a => { a[-1] = 1; }, gone: a => { a[-1] = 1; delete a[-1]; }, tag: a => { a.tag = 1; }, text: a => { a["01"] = 1; }, symbol: a => { a[Symbol.for("t")] = 1; },
  big: a => { a["4294967295"] = 1; }, frozen: a => { Object.freeze(a); }, sealed: a => { Object.seal(a); }, closed: a => { Object.preventExtensions(a); },
  length: a => { Object.defineProperty(a, "length", { writable: false }); }, fixed: a => { Object.defineProperty(a, 3, { value: 5, writable: false, configurable: true }); },
  setter: a => { let x = 0; Object.defineProperty(a, 3, { configurable: true, enumerable: true, get() { return x; }, set(y) { out.push("set " + typeof y); x = y; } }); },
  hidden: a => { Object.defineProperty(a, 3, { enumerable: false }); }, hole: a => { a.tag = 1; delete a[3]; }, short: a => { a.tag = 1; a.length = 3; }, far: a => { a.tag = 1; a[5000000] = 1; },
  proto: a => { Object.setPrototypeOf(a, { __proto__: Array.prototype, set 9(x) { out.push("above " + typeof x); } }); }, bare: a => { Object.setPrototypeOf(a, null); },
};
function put(a, i, x) { a[i] = x; return a[i]; }
const say = a => Reflect.ownKeys(a).slice(0, 20).map(k => { const d = Object.getOwnPropertyDescriptor(a, k); return String(k) + ":" + (d.get ? "get" : typeof d.value === "object" ? "o" : d.value) + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : ""); }).join(" ");
for (const k of Object.keys(give)) {
  const a = [0, 1, 2, 3, 4, 5, 6, 7]; let bad = 0, sum = 0;
  for (let i = 0; i < 300; i++) {
    if (i === 100) give[k](a);
    const j = i & 7;
    for (const x of [v, undefined, 1.5, "s", j]) try { const y = put(a, j, x); if (y === x) sum++; } catch (e) { if (!bad++) out.push(k + " " + e.name); }
  }
  for (let i = 8; i < 12; i++) try { put(a, i, i); } catch (e) { bad++; }
  for (const i of [-1, 1.5, -0, 12.0, 4294967294]) if (k !== "none" && k !== "far") try { put(a, i, "z"); delete a[i]; if (a.length > 100) a.length = 12; } catch (e) { bad++; }
  out.push(k + " " + a.length + " " + sum + " " + bad + " " + say(a));
}
class Mine extends Array { } { const a = new Mine(); a.tag = 1; for (let i = 0; i < 100; i++) put(a, i & 15, i); out.push(a.length + " " + a.join()); }
// It has to grow a lot after it got a name.
{ const a = []; a.tag = 1; for (let i = 0; i < 5000; i++) put(a, i, { i }); let s = 0; for (const x of a) s += x.i; out.push(a.length + " " + s + " " + Object.keys(a).length); }
// Elements above it show through where it has none.
{ const a = [1, , 3]; a.tag = 1; Object.defineProperty(Array.prototype, 1, { configurable: true, set(x) { out.push("shown " + x); }, get() { return "up"; } }); Object.defineProperty(Array.prototype, 3, { configurable: true, set(x) { out.push("shown " + x); }, get() { return "up"; } });
  put(a, 0, 8); put(a, 1, 9); put(a, 3, 10); delete Array.prototype[1]; delete Array.prototype[3]; out.push(say(a)); }
console.log(out.join("\n"));
