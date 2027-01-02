// construct_map in lib_map.c: the set of a class, which a getter has just made, while a Map of that class is filled
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
class M extends Map { get set() { const c = [{ k: "kk" }]; mk(); return function (a, b) { mk(); mk(); return Map.prototype.set.call(this, a + c[0].k, b); }; } }
const from = v => ({ [Symbol.iterator]() { let i = 0; return { next() { mk(); return { done: i > 2, value: [v + i++, i] }; } }; } });
for (let k = 0; k < 5; k++) console.log([...new M([[1, 2], [3, 4]])].join(), [...new M(from("m" + k))].join());
