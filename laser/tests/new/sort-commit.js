// What a sort does to its array becomes visible only when it is done, and not at all if the comparison throws.
const out = [], say = a => Array.from(a, x => typeof x === "object" && x ? x.v : x).slice(0, 12).join() + "|" + a.length;
let sum = 0; for (const s of [1, 2, 3]) sum += s;
const ints = n => { const a = []; for (let i = n; i; i--) a.push(i); return a; }, halves = n => { const a = []; for (let i = n; i; i--) a.push(i + 0.5); return a; };
const words = n => { const a = []; for (let i = n; i; i--) a.push("w" + (100 + i)); return a; }, objs = n => { const a = []; for (let i = n; i; i--) a.push({ v: i }); return a; };
const maybe = n => { const a = []; for (let i = n; i; i--) a.push(i % 3 ? i : undefined); return a; };
const i32 = n => { const a = new Int32Array(n); for (let i = 0; i < n; i++) a[i] = n - i; return a; }, u32 = n => { const a = new Uint32Array(n); for (let i = 0; i < n; i++) a[i] = n - i; return a; }, f64 = n => { const a = new Float64Array(n); for (let i = 0; i < n; i++) a[i] = n - i + 0.5; return a; };
// Whether the array is seen as it was, during the sort and after a throw.
function sortInts(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x - y; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
function sortHalves(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x - y; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
function sortWords(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x < y ? -1 : 1; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
function sortObjs(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x.v - y.v; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
function sortMaybe(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x - y; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
function sortI32(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x - y; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
function sortU32(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x - y; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
function sortF64(a, at, was) { let n = 0, seen = 0; try { a.sort((x, y) => { if (say(a) !== was) seen++; if (++n === at) throw 73; return x - y; }); } catch (e) { return seen + " threw " + (say(a) === was); } return seen + " " + say(a); }
for (const n of [1, 2, 4, 9, 16, 17, 40, 200]) for (const at of [0, 1, 2]) {
  let a = ints(n); out.push("ints " + n + " " + at + " " + sortInts(a, at, say(a)));
  a = halves(n); out.push("halves " + n + " " + at + " " + sortHalves(a, at, say(a)));
  a = words(n); out.push("words " + n + " " + at + " " + sortWords(a, at, say(a)));
  a = objs(n); out.push("objs " + n + " " + at + " " + sortObjs(a, at, say(a)));
  a = maybe(n); out.push("maybe " + n + " " + at + " " + sortMaybe(a, at, say(a)));
  a = i32(n); out.push("i32 " + n + " " + at + " " + sortI32(a, at, say(a)));
  a = u32(n); out.push("u32 " + n + " " + at + " " + sortU32(a, at, say(a)));
  a = f64(n); out.push("f64 " + n + " " + at + " " + sortF64(a, at, say(a)));
}
// The comparison changes the array itself. What it writes stays if it throws, and is written over if it does not. How often and in
// which order it is called is up to the engine, so it does so only the first time.
const change = [a => { a[0] = 50; }, a => { a.push(60); }, a => { a.length = 1; }, a => { a.length = 0; }, a => { a[1] = "text"; }, a => { a.push({ v: 1 }); }, a => { a.tag = 5; }, a => { delete a[1]; }, a => { for (let i = 0; i < 500; i++) a.push(i); }, a => { a.sort((x, y) => y - x); }, a => { a.fill(7); }, a => { a[2] = undefined; }];
const kinds = [ints, halves, words, objs, maybe];
for (const make of kinds) for (let c = 0; c < change.length; c++) for (const n of [5, 30]) for (const fail of [false, true]) {
  const a = make(n); let first = true, what = "";
  try { a.sort((x, y) => { if (first) { first = false; change[c](a); if (fail) throw 73; } const p = typeof x === "object" ? x.v : x, q = typeof y === "object" ? y.v : y; return p < q ? -1 : p > q ? 1 : 0; }); } catch (e) { what = " threw " + e; }
  out.push(c + " " + n + what + " " + say(a) + " " + Object.keys(a).length + " " + a.tag);
}
for (const f of [a => Object.freeze(a), a => Object.defineProperty(a, 1, { get() { return 9; }, set(x) { out.push("set " + x); }, configurable: true }), a => Object.preventExtensions(a)]) {
  const a = [5, 4, 3, 2, 1]; let first = true; try { a.sort((x, y) => { if (first) { first = false; f(a); } return x - y; }); } catch (e) { out.push(e.name); } out.push(say(a));
}
{ const b = new ArrayBuffer(80), a = new Float64Array(b); for (let i = 0; i < 10; i++) a[i] = 10 - i; let first = true, c; a.sort((x, y) => { if (first) { first = false; c = structuredClone(b, { transfer: [b] }); } return x - y; }); out.push(a.length + " " + say(new Float64Array(c))); }
{ const a = i32(20); let first = true; a.sort((x, y) => { if (first) { first = false; a[3] = 1000; } return x - y; }); out.push(say(a)); }
// Objects made while it sorts, and a sort inside of a sort.
{ const a = objs(300); let n = 0; a.sort((x, y) => { n += [x.v, y.v, ...ints(5).sort((p, q) => p - q)].length; return String(x.v).padStart(4) < String(y.v).padStart(4) ? -1 : 1; }); out.push(say(a) + (n > 0)); }
console.log(out.join("\n"));
