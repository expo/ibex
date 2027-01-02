// Maps and Sets that are put in a new order, or emptied, while something goes over them.
const show = (name, x) => console.log(name + ": " + JSON.stringify(x));
// A work list: every element taken out puts new ones in, so that the entries move again and again.
function work(limit) {
  const todo = new Set([1]);
  let steps = 0, sum = 0;
  for (const x of todo) {
    todo.delete(x);
    sum = (sum * 31 + x) % 1000003;
    if (++steps < limit) { todo.add(x + steps); if (steps % 3 === 0) todo.add(x * 2 % 1001 + 5000); }
  }
  return [steps, sum, todo.size];
}
show("work", [work(1), work(5), work(9), work(100), work(3000)]);
// The same with a Map, where some entries that were seen stay.
function churn(n, keep) {
  const m = new Map();
  for (let i = 0; i < 6; i++) m.set(i, "v" + i);
  let seen = "", next = 6;
  for (const [k, v] of m) {
    if (seen.length < 400) seen += k + v + " ";
    if (k % keep) m.delete(k);
    if (next < n) { m.set(next, "w" + next); next++; }
    if (next < n && k % 4 === 0) { m.set(next, "x" + next); next++; }
  }
  return [seen, m.size, Array.from(m.keys()).slice(0, 12)];
}
show("churn", [churn(20, 2), churn(60, 5), churn(300, 7)]);
// Emptied in the middle, then filled again.
function emptied(n) {
  const m = new Map();
  for (let i = 0; i < n; i++) m.set("k" + i, i);
  const out = [];
  let left = 3;
  for (const [k, v] of m) {
    out.push(k + ":" + v);
    if (v === n - 2 && left-- > 0) { m.clear(); for (let i = 0; i < n; i++) m.set("again" + left + "." + i, i); }
  }
  return out;
}
show("emptied", [emptied(2), emptied(5), emptied(12)]);
function gone() { const s = new Set([1, 2, 3]); let n = 0; for (const x of s) { n = n * 10 + x; if (x === 2) s.clear(); } s.add(7); for (const x of s) n = n * 10 + x; return n; }
show("gone", gone());
// Two loops over one Set, one inside the other.
function nested() {
  const s = new Set([1, 2, 3, 4]);
  let out = "", next = 5;
  for (const a of s) {
    for (const b of s) { if (b === a + 1) s.delete(b); if (next < 24) s.add(next++); out += a + "." + b + " "; if (out.length > 900) return out; }
    s.delete(a);
  }
  return out + s.size;
}
show("nested", nested());
// Iterators that live longer than a loop.
function byHand() {
  const m = new Map([[1, "a"], [2, "b"], [3, "c"], [4, "d"]]);
  const it = m.entries(), keys = m.keys();
  const out = [];
  const take = () => { const r = it.next(); out.push(r.done ? "end" : r.value[0] + r.value[1]); };
  take(); take(); keys.next();
  m.delete(1); m.delete(2);
  for (let i = 5; i < 12; i++) m.set(i, "n" + i);
  take(); take(); take();
  m.delete(5); m.delete(6); m.delete(7);
  for (let i = 12; i < 30; i++) m.set(i, "o" + i);
  take(); take();
  out.push([...keys].join("+"));
  m.clear();
  m.set("x", "y");
  take(); take();
  return out;
}
show("by hand", byHand());
// forEach, with changes to what it goes over.
function each(n) {
  const s = new Set([0, 1, 2]);
  let out = 0, count = 0;
  s.forEach((x) => { out = (out * 7 + x) % 100003; count++; if (x % 3) s.delete(x); if (x < n) { s.add(x + 3); s.add(x + 4); } });
  return [out, count, s.size];
}
show("each", [each(3), each(20), each(200)]);
const live = new Map([["a", 1], ["b", 2], ["c", 3], ["d", 4]]);
live.forEach((v, k) => { live.delete(k); if (v < 40) live.set(k + v, v + 4); });
show("live", [...live]);
// Emptied over and over without anything going over it.
const scratch = new Map();
let total = 0;
for (let i = 0; i < 200; i++) { scratch.clear(); for (let j = 0; j < 20; j++) scratch.set(j * i, j); total += scratch.size + (scratch.get(i) || 0); }
show("scratch", total);
