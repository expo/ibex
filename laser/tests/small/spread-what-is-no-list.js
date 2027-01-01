// A call spreads something that can be a list or an object that is none.
const said = f => { try { console.log(f()); } catch (e) { console.log(e.name); } };
function none(a, b = 2, ...l) {}
function some(a, b = 2, ...l) { return [a, b, l.length]; }
function rest(...l) { return l; }
function f3(p1) { return none(...p1); }
function f4(p1) { return some(...p1); }
function f5(p1) { return rest(1, ...p1); }
for (const x of [[1, 2], {}, [3], { a: 1 }, [4, 5, 6], undefined, "xy", null, 5, new Set([1, 2]), { [Symbol.iterator]: function* () { yield 8; } }])
  for (const f of [f3, f4, f5]) said(() => f(x));
for (let r = 0; r < 4; r++) for (const f of [f3, f4, f5]) said(() => f(r % 3 === 2 ? {} : [1, 2]));
