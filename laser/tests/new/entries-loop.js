// for (const [i, x] of list.entries()) goes over an ordinary array itself. Everything else must be as before.
const out = []; const say = (...a) => out.push(a.join(" "));
function walk(l) { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + x + ";"; return s; }
function first(l) { let s = 0; for (const [i] of l.entries()) s += i; return s; }
function kept(l) { const f = []; for (let [i, x] of l.entries()) { f.push(() => i + "" + x); i++; } return f.map(g => g()).join(); }
function early(l) { for (const [i, x] of l.entries()) { if (x === 3) return i; if (i > 50) break; } return -1; }
function dflt(l) { let s = ""; for (const [i, x = "none"] of l.entries()) s += i + x; return s; }
function outer(l) { let s = ""; a: for (const [i, x] of l.entries()) { for (const [j, y] of l.entries()) { if (j > i) continue a; if (x === 9) break a; s += x + y; } } return s; }
function* gen(l) { for (const [i, x] of l.entries()) yield [i, x]; }
async function waits(l) { let s = ""; for (const [i, x] of l.entries()) s += i + await x; return s; }
for (let r = 0; r < 60; r++) {
  const l = [1, 2, 3, r], t = [1.5, 2.5], w = ["a", "b"], m = new Map([["k", 1], ["l", 2]]), h = [1, , 3, , ,];
  const res = [walk(l), walk(t), walk(w), walk(m), walk(new Set([5, 6])), walk(new Uint8Array(3)), walk([]), walk(h), dflt(h), first(l), kept(w), early(l), early(m), outer([1, 2, 3, 9, 4]), JSON.stringify([...gen(l)]), await waits(w)];
  if (r % 20 === 0) say(...res);
}
{ const l = [1, 2, 3]; let s = ""; for (const [i, x] of l.entries()) { if (i === 0) l.push(4); if (i === 2) l.pop(); s += i + "" + x + ";"; } say(s); }
{ const l = [1, 2, 3, 4]; let s = ""; for (const [i, x] of l.entries()) { l.length = 2; s += x; } say(s); }
class L extends Array { entries() { return [["own", 1]][Symbol.iterator](); } } class M extends Array {}
say(walk(L.of(1, 2)), walk(M.of(1, 2)));
{ const l = [1, 2]; l.entries = () => [["mine", 7]]; say(walk(l)); }
{ const l = Object.assign([1, 2], { note: 1 }); say(walk(l)); }
say(walk({ entries: () => [[1, 2], "xy", [3]] }));
for (const bad of [undefined, null, 5, {}, { entries: 1 }, { entries: () => 5 }, { entries: () => [1] }]) try { walk(bad); say("fine"); } catch (e) { say(e.name); }
try { for (const [i, x] of i.entries()) say("no"); } catch (e) { say(e.name); }
{ let closed = 0; const it = { entries: () => ({ [Symbol.iterator]() { return this; }, n: 0, next() { return { done: false, value: [this.n++, 3] }; }, return() { closed++; return {}; } }) }; say(early(it), closed); }
{ const old = Array.prototype.entries; Array.prototype.entries = function () { return [["changed", 1]]; }; say(walk([1, 2])); Array.prototype.entries = old; say(walk([1, 2])); }
{ const p = Object.getPrototypeOf([][Symbol.iterator]()), old = p.next; let n = 0; p.next = function () { n++; return old.call(this); }; say(walk([1, 2]), n > 0); p.next = old; say(walk([1, 2])); }
{ const old = Array.prototype[Symbol.iterator]; let n = 0; Array.prototype[Symbol.iterator] = function () { n++; return old.call(this); }; const s = walk([1, 2]); Array.prototype[Symbol.iterator] = old; say(s, n); }
console.log(out.join("\n"));
