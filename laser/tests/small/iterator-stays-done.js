// An iterator of a map or a set that came to its end stays there, also if something is added later
const ways = { from: it => Array.from(it).length, spread: it => [...it].length, loop: it => { let n = 0; for (const x of it) n++; return n; }, next: it => { let n = 0; while (!it.next().done) n++; return n; }, set: it => new Set(it).size };
for (const way of Object.keys(ways)) for (const many of [0, 1, 2, 9]) {
  const m = new Map(Array.from({ length: many }, (_, i) => [i, 'v' + i])), s = new Set(Array.from({ length: many }, (_, i) => i));
  const a = m.values(), b = m.keys(), c = m.entries(), d = s.values(), n = [a, b, c, d].map(ways[way]).join();
  m.set('new', 'c'); s.add('new');
  const first = [a, b, c, d].map(x => x.next().done).join();
  for (let i = 0; i < 40; i++) { m.set('more' + i, i); s.add('more' + i); }
  m.delete('new'); s.delete('new');
  console.log(way, many, n, first, [a, b, c, d].map(x => x.next().done).join(), [...a].length, [...m.values()].length);
}
const half = new Map([[1, 'a'], [2, 'b'], [3, 'c']]), it = half.values(); for (const x of it) { if (x === 'b') break; }
half.set(4, 'd'); console.log(JSON.stringify(it.next()), JSON.stringify([...it]), it.next().done);
