// it_async in run.c: Symbol.asyncIterator and Symbol.iterator that a getter has just made, while for await calls them
const kept = []; const mk = () => { for (let i = 0; i < 40; i++) kept[i] = { i, t: "t" + i, l: [i, { i }], f: () => i }; return kept.length; };
const body = (c, v) => { mk(); const k = [c], a = v + 1, b = v + 2, d = v + 3, e = v + 4, f = v + 5, g = v + 6, h = v + 7, j = v + 8; mk(); return () => { mk(); mk(); mk(); let i = 0; const all = [a, b, d, e, f, g, h, j].join(), l = k[0].deep.v; mk(); return { next() { mk(); return { done: i > 2, value: all + l + k[0].deep.v + i++ }; } }; }; };
const h = v => { const c = { deep: { v } }; return { get [Symbol.asyncIterator]() { return body(c, v); } }; };
const s = v => { const c = { deep: { v } }; return { get [Symbol.iterator]() { return body(c, v); } }; };
const one = async o => { const r = []; for await (const x of o) { mk(); r.push(x); } return r.join(" "); };
(async () => { for (let k = 0; k < 6; k++) { console.log(await one(h("a" + k))); console.log(await one(s("b" + k))); } })();
