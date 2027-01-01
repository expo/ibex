// Variables that only functions which the analysis does not get to set to certain constants.
var external = true, count = 0, name = "a", none = null, f = null;
function unseen(o) {
  // Where this comes from is not known, and what follows is not looked at.
  const g = o.make();
  external = false; count = 1.5; name = "b"; none = 7;
  f = function () { return "made"; };
  return g;
}
function work(n) { let s = 0; for (let i = 0; i < n; i++) s += external ? 1 : 2; return s; }
const l = JSON.parse('[{"a":1},{"a":2}]');
console.log(work(1000), count, name, none);
for (const x of l) { x.make = () => x.a; console.log(unseen(x)); }
// Only what comes out of JSON knows this function.
var hidden = true, sign = 1, word = "x";
function secret(o) { const g = o.make(); hidden = false; sign = -1; word = "y"; return g; }
const box = JSON.parse('{"list":[{}]}'); box.list[0].run = secret;
function look(n) { let s = 0; for (let i = 0; i < n; i++) s += hidden ? sign : sign * 3; return s + word; }
console.log(look(100)); console.log(box.list[0].run(l[1])); console.log(look(100), hidden, sign, word);
console.log(work(1000), external, count, name, none, f());
external = true; console.log(work(10), external);
globalThis.self ??= globalThis;
console.log(typeof self, self === globalThis, typeof window);
globalThis.later = 5; console.log(later, typeof later);
console.log(work(1000));
const root = JSON.parse('[1]').length ? globalThis : null;
console.log(typeof notYet); root.notYet = { a: 1 }; console.log(typeof notYet, notYet.a);
console.log(look(100));
