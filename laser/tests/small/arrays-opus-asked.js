"use strict";
// Sorting with functions that contradict themselves, throw, or change the list. The order may be any then, so this looks only at what has to be so anyway:
// nothing is lost or doubled, nobody is asked about what isn't in the list, a throw leaves the list as it was, and what is equal stays in its order.
let seed = 4711; const r = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 9) % n; };
class One { constructor(k, n) { this.k = k; this.n = n; } }
const same = (a, b) => a.length === b.length && a.every((x, i) => Object.is(x, b[i]));
const bag = (l) => { const m = new Map(); for (const x of l) m.set(x, (m.get(x) || 0) + 1); return m; };
const alike = (a, b) => { const x = bag(a), y = bag(b); return a.length === b.length && x.size === y.size && [...x].every(([k, n]) => y.get(k) === n); };
let bad = 0, rounds = 0; const wrong = (...a) => { if (bad++ < 10) console.log("wrong:", ...a); };
const kinds = {
  things: () => new One(r(7), rounds), numbers: () => r(50) - 20, halves: () => r(90) / 4, texts: () => "t" + r(30), flags: () => r(2) === 1, mixed: () => [r(9), "x" + r(9), null, r(9) / 2, new One(1, 2)][r(5)], bigs: () => BigInt(r(40)),
};
const num = (x) => typeof x === "object" && x ? x.k : typeof x === "string" ? x.length + x.charCodeAt(1) : Number(x);
const wild = [() => r(3) - 1, () => 1, () => -1, () => r(2) === 1, () => (r(9) ? 0 : NaN), (a, b) => num(a) - num(b) + r(5) - 2, (a, b) => num(a) > num(b), (a, b) => -Math.abs(num(a) - num(b))];
for (const [name, one] of Object.entries(kinds)) {
  for (let round = 0; round < 60; round++) {
    rounds++;
    const n = [2, 3, 7, 31, 33, 64, 65, 100, 170, 300][round % 10], l = Array.from({ length: n }, one), was = l.slice(), all = new Set(l), f = wild[r(wild.length)];
    // contradicts itself
    let out = 0; const s = l.toSorted((a, b) => { if (!all.has(a) || !all.has(b)) out++; return f(a, b); });
    if (out || !alike(s, was) || !same(l, was)) wrong(name, n, "toSorted", out);
    if (l.sort((a, b) => { if (!all.has(a) || !all.has(b)) out++; return f(a, b); }) !== l || out || !alike(l, was)) wrong(name, n, "sort", out);
    // throws at some question
    const now = l.slice(), at = 1 + r(n * 3); let c = 0, thrown = false;
    try { l.sort((a, b) => { if (++c === at) throw new RangeError("stop"); return f(a, b); }); } catch (e) { thrown = e instanceof RangeError; }
    if (thrown !== (c >= at) || (thrown ? !same(l, now) : !alike(l, now))) wrong(name, n, "throw", thrown, c >= at);
    // changes the list: what was in it at the start is written back
    const other = l.slice(), how = r(5); c = 0;
    l.sort((a, b) => { if (++c === 3 || c === n) { if (how === 0) l.length = 1; if (how === 1) l.push(one(), one()); if (how === 2) l[0] = "new"; if (how === 3) l.fill(0); if (how === 4) l.reverse(); } if (!all.has(a) || !all.has(b)) out++; return f(a, b); });
    if (out || !alike(l.slice(0, n), other)) wrong(name, n, "changed", how, out, l.length);
    // and with one that is right, equal elements stay in their order
    const things = Array.from({ length: n }, (_, i) => new One(r(5), i)).sort((a, b) => a.k - b.k);
    for (let i = 1; i < n; i++) if (things[i - 1].k > things[i].k || things[i - 1].k === things[i].k && things[i - 1].n > things[i].n) { wrong("order", n, i); break; }
  }
  console.log(name, "wrong", bad);
}
// few questions for what is in order already
for (const n of [10, 100, 1000]) {
  const up = Array.from({ length: n }, (_, i) => i); let c = 0; up.toSorted((a, b) => (c++, a - b)); const first = c; c = 0; up.toReversed().sort((a, b) => (c++, a - b)); console.log(n, first < 2 * n, c < 2 * n);
  c = 0; Array.from({ length: n }, () => r(1e6)).sort((a, b) => (c++, a - b)); console.log(n, c < n * Math.log2(n) * 1.05);
}
