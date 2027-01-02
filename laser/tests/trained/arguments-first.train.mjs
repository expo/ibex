// What a function takes its arguments to be is looked at before the first thing it does. Here that is something nobody needs, with a branch right behind it: the arguments must have their values on both ways.
const M = 0;
const all = []; const tried = (f, ...xs) => { try { all.push(f(...xs)); } catch (e) { all.push(e.name); } };
function less(a, b, c) { const never = x => x - c; if (b) return 1; return 10 - c; }
function added(a, b, c) { const never = () => a + c; if (b) return c; let s = a; for (const x of [1, 2, 3]) s += x; return s * 10 - c; }
function named(a, b, c) { const never = [() => a, () => c]; if (b) { if (a) return "both"; return "b"; } return a ? "a" + c : "none" + c; }
function held(a, b, c) { const never = () => b; if (c) return b.n; for (let i = 0; i < 2; i++) b = { n: b.n + a }; return b.n; }
for (let r = 0; r < 12; r++) {
  for (const f of [less, added]) { tried(f, 1e3, M && r % 4 === 3 ? NaN : false, M && r % 12 === 11 ? NaN : 5); tried(f, 2, M && r % 4 === 1 ? "" : false, 7); if (M && r > 5) tried(f, 3, "x", 8); }
  tried(named, M && r % 3 === 2 ? NaN : false, M && r % 4 === 3 ? 0 : false, M && r % 5 === 4 ? "s" : 5); tried(named, true, M && r % 4 === 2 ? null : false, 6); if (M && r > 5) tried(named, 0, 1, 1);
  tried(held, 1, { n: r }, M && r % 4 === 3 ? NaN : false); tried(held, M && r === 7 ? "t" : 2, { n: 1 }, M && r % 4 === 2 ? "" : false); if (M && r > 8) tried(held, 1, { n: 4 }, r);
}
console.log(all.join(" "));
