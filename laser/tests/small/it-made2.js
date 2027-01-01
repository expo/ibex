// s_q_new: a class that was made just now, while its constructor runs in the interpreter, because no compiled copy takes all these kinds of arguments
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const V = v => { const a = v + 1, b = v + 2, c = v + 3, d = v + 4, e = v + 5, f = v + 6, g = v + 7, h = v + 8, i = v + 9, j = v + 10; return function (x, y) { mk(); mk(); this.x = [a, b, c, d, e, f, g, h, i, j, typeof x, typeof y].join(); mk(); this.y = a + j; }; };
const W = v => { const a = v + 1, b = v + 2, c = v + 3, d = v + 4, e = v + 5, f = v + 6, g = v + 7, h = v + 8, i = v + 9, j = v + 10; return class { constructor(x, y) { mk(); mk(); this.x = [a, b, c, d, e, f, g, h, i, j, typeof x, typeof y].join(); mk(); this.y = a + j; } }; };
const kinds = [1, "s", null, undefined, { a: 1 }, [1], ["a"], () => 1, 12n, true, new Map, /x/, Symbol(), { b: "c" }, 1.5, new Date(0), [[1]], new Set([1]), new Uint8Array(2)];
const pick = k => k % 2 ? W : V;
const one = (k, x, y) => new (pick(k)("a" + k))(x, y);
let n = 0; for (const x of kinds) for (const y of kinds) { const o = one(n++, x, y); if (n % 20 === 0) console.log(o.x, o.y); else if (o.x !== [1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map(i => "a" + (n - 1) + i).join() + "," + typeof x + "," + typeof y) console.log("wrong", n, o.x); }
