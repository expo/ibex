// An iterator may still be pointing into a previous store when clear()
// replaces its entries. No next() between growing and clearing.
function afterGrowth(count) {
  const m = new Map([[1, "first"]]);
  const s = new Set([1]);
  const a = m.values(), b = s.keys();
  console.log(a.next().value, b.next().value);
  for (let i = 2; i <= count; ++i) {
    m.set(i, String(i));
    s.add(i);
  }
  m.clear();
  s.clear();
  m.set("a", "fresh");
  m.set("b", "last");
  s.add("fresh");
  s.add("last");
  console.log(a.next().value, b.next().value);
  console.log(a.next().value, b.next().value);
  console.log(a.next().done, b.next().done);
}
for (const n of [1, 5, 11, 129]) afterGrowth(n);

const m = new Map([[0, true], [1, false]]);
const visited = [];
m.forEach((v, k) => {
  visited.push(k);
  if (k !== 0) return;
  for (let i = 2; i < 64; ++i) m.set(i, false);
  m.clear();
  m.set(100, true);
});
console.log(visited.join());
