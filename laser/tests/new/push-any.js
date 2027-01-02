// Values of any form that only go into an array, a Map or a Set.
const S = Symbol("s"), big = 10n ** 20n;
function odd(i) { switch (i % 9) { case 0: return { a: i }; case 1: return Object.create({ up: i }, { own: { get() { return i; }, enumerable: true } }); case 2: return JSON.parse('{"k' + (i % 5) + '":' + i + '}'); case 3: return [i, "x"]; case 4: return i % 2 ? 10n ** 20n : 7n; case 5: return "t" + i; case 6: return S; case 7: return i % 2 ? null : undefined; default: return () => i; } }
function walk(root) { const stack = [root], out = []; while (stack.length) { const x = stack.pop(); if (Array.isArray(x)) { for (let i = x.length - 1; i >= 0; i--) stack.push(x[i]); continue; } out.push(x); if (x && typeof x === "object" && x.kids) stack.push(x.kids, "end"); } return out; }
const show = (x) => Array.isArray(x) ? "[" + x.map(show).join() + "]" : typeof x === "bigint" ? x + "n" : typeof x === "symbol" ? "sym" : typeof x === "function" ? "f" + x() : typeof x === "object" && x && "up" in x ? "up" + x.up + x.own : x && x.kids ? "kids" + x.kids.map(show) : JSON.stringify(x) ?? "undefined";
let sum = 0;
for (let r = 0; r < 60; r++) {
  const l = []; for (let i = 0; i < 30; i++) l.push(i % 4 ? odd(i + r) : { kids: [odd(i), odd(i + 1)] });
  const w = walk(l); sum += w.length; if (r === 59) console.log(w.map(show).join(" "));
  const set = new Set(), map = new Map(); for (const x of w) { set.add(x); map.set(x, map.has(x) ? map.get(x) + 1 : 1); } for (const x of w) if (!set.has(x)) sum += 1e6;
  sum += set.size * 100 + map.size; if (r === 59) console.log(set.size, map.get(big), map.get(7n), map.get(S), map.get("t5"), map.get(undefined), map.get(null), set.delete(10n ** 20n), set.has(big), set.has(10n ** 20n));
}
console.log(sum);
const own = [1, 2]; own.push = function (x) { this[this.length] = x * 2; return "mine"; }; const n = [3]; function add(a, x) { return a.push(x); } for (let i = 0; i < 40; i++) add(n, i % 3 ? i : { i }); console.log(add(own, 4), JSON.stringify(own), n.length);
const fixed = Object.freeze([1]); try { add(fixed, 2); } catch (e) { console.log(e.name, fixed.length); } class L extends Array { push(x) { return super.push(x, x); } } const l2 = new L(); console.log(add(l2, 1), l2.length, add([], odd(2)), Array.prototype.push.call({ length: 2 }, odd(1)));
const back = []; back.unshift(odd(3), odd(2)); back.unshift(odd(1)); console.log(back.map(show).join(" ")); { const a = [], b = [odd(0), odd(1), odd(4)]; a.push(...b); Array.prototype.push.apply(a, b); a.push.call(a, odd(5)); console.log(a.map(show).join(" "), a[0] === b[0], a[4] === b[1]); }
