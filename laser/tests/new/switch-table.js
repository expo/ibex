// `switch` with a table, comparisons with globals, and many captured variables at once.
const QUOTE = "'".charCodeAt(0), SLASH = '/'.charCodeAt(0), NL = "\n".charCodeAt(0), NAME = ['na', 'me'].join('');
function num(x) {
  switch (x) { case 0: return 'zero'; case 1: return 'one'; case 2: return 'two'; case 1.5: return 'half'; case -1: return 'minus'; case Infinity: return 'inf'; case 4294967296: return 'big'; case NaN: return 'never'; default: return 'other'; }
}
console.log([0, -0, 1, 2, 1.5, -1, Infinity, -Infinity, 4294967296, NaN, 3, '1', true, null, undefined, 1n, {}, [1]].map(num).join());
function text(x) {
  let r = '';
  switch (x) { case 'a': r += 'A'; case 'bb': r += 'B'; break; case 'property': r += 'P'; break; case 'a longer name of something': r += 'L'; break; case '': r += 'E'; break; case 'a': r += 'twice'; break; case 'größe': r += 'G'; default: r += 'D'; }
  return r;
}
const made = s => s.split('').join('') + '', cut = s => ('x' + s + 'y').slice(1, -1);
for (const s of ['a', 'bb', 'property', 'a longer name of something', '', 'größe', 'c', 'propertx', 'a longer name of somethinG', '日本']) console.log(text(s), text(made(s)), text(cut(s)), text(Object(s)));
console.log(text(0), text(null), text(undefined), text(Symbol.iterator), text(5n));
function mixed(x) { switch (x) { case null: return 1; case undefined: return 2; case true: return 3; case false: return 4; case 'x': return 5; case 7: return 6; } return 0; }
console.log([null, undefined, true, false, 'x', made('x'), 7, 8, '', 0, NaN].map(mixed).join());
// The table leads back to the start of a loop, into code that needs other registers, and out of `try`.
function loop(l) {
  let a = 0, b = 1, out = [];
  for (let i = 0; i < l.length; i++) {
    switch (l[i]) { case 1: continue; case 2: a = b; b = a + 1; continue; case 3: [a, b] = [b, a]; break; case 4: out.push(a); case 5: b += 2; break; case 6: return out.concat(a, b); default: a--; }
    out.push(a, b);
  }
  return out;
}
console.log(loop([1, 2, 2, 3, 4, 5, 9, 1, 3, 6, 4]).join(), loop([5, 5, 4]).join());
function tries(x) { try { switch (x) { case 1: throw 'one'; case 2: return 'two'; case 3: null.x; case 4: return 'four'; case 5: throw new Error('five'); } return 'none'; } catch (e) { return 'caught ' + (e.message ? e.constructor.name : e); } finally { if (x === 4) console.log('at last'); } }
console.log([1, 2, 3, 4, 5, 6].map(tries).join());
function* gen(l) { for (const x of l) switch (x) { case 'a': yield 1; break; case 'b': yield* [2, 3]; case 'c': yield 4; break; case 'd': return 5; case 'e': yield 6; } }
console.log([...gen(['a', 'b', 'c', 'e', 'z', 'd', 'a'])].join());
function code(c) { switch (c) { case QUOTE: return 'quote'; case SLASH: return 'slash'; case NL: return 'line'; case NAME: return 'name'; case later: return 'later'; } return c === QUOTE || NAME !== c ? 'no' : 'yes'; }
let caught = 0; try { code(1); } catch (e) { caught = e.constructor.name; } console.log(caught);
let later = 12; console.log([39, 47, 10, 'name', made('name'), 12, 13, '39', -0].map(code).join()); later = 13; console.log(code(13), code(12)); later = NaN; console.log(code(NaN));
function outer() { let a = 1, b = 'b', c = [3], d = { d: 4 }, e = 5; const all = () => [a, b, c[0], d.d, e, () => a + e].map(x => typeof x === 'function' ? x() : x).join(); a = 10; e++; const r = all(); return [r, function () { b += a; return all() + b; }]; }
const [r, f] = outer(); console.log(r, f(), f());
let n = 0; for (let i = 0; i < 3000; i++) { n += num(i % 5 - 1).length + text(i % 3 ? 'a' : made('bb')).length + mixed(i % 9) + (code(i % 50) === 'quote' ? 1 : 0); } console.log(n);
