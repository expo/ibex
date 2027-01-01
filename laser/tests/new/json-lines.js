// Many small JSON texts whose objects have the same names, almost the same, or the same in another order
const row = (i) => i % 11 === 0 ? `{"id":${i},"n":1,"id":${i + 1}}` : i % 7 === 0 ? `{"n":${i},"id":${i}}` : i % 5 === 0 ? `{"id":${i},"n":${i / 2},"user":{"name":"u${i % 3}","tags":["a","b${i % 4}"]},"${i % 2}":true}` : `{"id":${i},"n":${i / 2},"user":{"name":"u${i % 3}","tags":["a","b${i % 4}"]}}`;
let garbage = [], sum = 0; const kinds = new Map();
for (let round = 0; round < 6; round++) {
  const rows = []; for (let i = 0; i < 3000; i++) { rows.push(JSON.parse(row(i))); if (i % 100 === 0) garbage = Array.from({ length: 200 }, (_, k) => ({ k, s: "x" + k })); }
  for (const r of rows) { sum += r.id + r.n; if (r.user) { sum += r.user.tags.length; r.user.name += "!"; } const k = Object.keys(r).join(); kinds.set(k, (kinds.get(k) ?? 0) + 1); }
  const [p, q] = [JSON.parse(row(1)), JSON.parse(row(2))]; p.id = "changed"; p.more = 1; delete p.n; console.log(JSON.stringify(p), JSON.stringify(q), JSON.stringify(JSON.parse(row(3))));
  console.log(rows.flatMap((r) => r.user ? r.user.tags : []).length, rows.flatMap((r) => r.user?.tags ?? "none").slice(0, 9).join(), new Set(rows.flatMap((r) => r.user ? [r.user.name, r.id % 2] : [])).size);
}
console.log(sum, [...kinds].map((x) => x.join(":")).join(" "));
const wide = (i, n) => "{" + Array.from({ length: n }, (_, k) => `"key${k}":${k * i}`).join() + "}"; let t = 0;
for (const n of [1, 4, 5, 8, 9, 16, 17, 24, 25, 33, 40]) for (let i = 0; i < 40; i++) { const o = JSON.parse(wide(i, n)); t += o["key" + (n - 1)] + o.key0 + (o.key7 ?? 1) + Object.keys(o).length + ("key99" in o ? 1 : 0); o["key" + n] = 1; o.key1 = 2; t += Object.keys(o).length; } console.log(t);
for (const s of ['{"__proto__":{"a":1},"b":2}', '{"__proto__":{"a":3},"b":4}', '{"":1,"\\u0061":2,"a":3}', '{"":1,"\\u0061":2,"a":4}', '{"é":1,"日本":2}', '{"é":3,"日本":4}', '{"toString":1}', '{"toString":2}', '{"10":1,"9":2,"x":3}', '{"10":1,"9":2,"x":4}']) { const o = JSON.parse(s); console.log(JSON.stringify(o), Object.keys(o).length, o.a, o.b, typeof o.toString, o.constructor === Object); }
const holes = [[1, , 3], [4], , [[5], 6], "s", []]; console.log(holes.flatMap((x) => x).length, JSON.stringify(holes.flatMap((x) => x)), JSON.stringify(holes.flat()), JSON.stringify([1, 2, 3].flatMap((x) => [x, [x * 2.5]])));
