// Each run follows two collections and a list of pairs. Slots in the list
// never move until clear. A cursor past the end stays finished forever.
let seed = 0x5e7219d;
function draw(n) {
  seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
  return (seed >>> 8) % n;
}
const keys = [false, true, undefined, null, "", 0, -0, NaN, 0 / 0, Infinity, -Infinity,
  0.125, -2.5, Number.MIN_VALUE, Number.MAX_VALUE, 4294967295, 4294967296, -(2 ** 51), 2 ** 53,
  0n, 1n, -1n, 123456789012345678901234567890n, -123456789012345678901234567890n,
  Symbol.iterator, Symbol("one"), Symbol("one"), Symbol.for("two"), {}, {}, [], [], function k() {}];
for (let i = 0; i < 40; ++i) {
  const w = (i % 2 ? "abcdefgh-" : "晴天の空の下で歩く-") + i;
  keys.push(w, ("!" + w + "?").slice(1, -1), (w + "tail").slice(0, w.length));
  keys.push(i, i - 18.25, { i }, BigInt("123456789012345678901234567890") + BigInt(i));
}
const map = new Map(), set = new Set(), cursors = [];
let pairs = [], size = 0, errors = 0, sum = 0, step = 0;
function check(ok, label) {
  if (!ok && errors++ < 6) console.log("different", step, label, size, map.size, set.size);
}
function equal(a, b) { return a === b || (a !== a && b !== b); }
function find(x) {
  for (let i = 0; i < pairs.length; ++i) {
    const p = pairs[i];
    if (p && equal(p[0], x)) return i;
  }
  return -1;
}
function put(k, v, i) {
  if (i < 0) { pairs.push([k === 0 ? 0 : k, v]); ++size; }
  else pairs[i][1] = v;
  check(map.set(k, v) === map && set.add(k) === set, "add");
}
function remove(k, i) {
  check(map.delete(k) === (i >= 0), "map.delete");
  check(set.delete(k) === (i >= 0), "set.delete");
  if (i >= 0) { pairs[i] = null; --size; }
}
function open(index) {
  const kind = draw(3);
  cursors[index] = { mi: kind === 0 ? map.entries() : kind === 1 ? map.keys() : map.values(),
    si: kind === 0 ? set.entries() : kind === 1 ? set.keys() : set.values(),
    kind, at: 0, done: false };
}
function advance(c) {
  while (c.at < pairs.length && !pairs[c.at]) ++c.at;
  c.done = c.done || c.at === pairs.length;
  const a = c.mi.next(), b = c.si.next();
  check(a.done === c.done && b.done === c.done, "end");
  if (c.done || a.done || b.done) { sum = Math.imul(sum, 7) + 1 | 0; return; }
  const p = pairs[c.at++], k = p[0], v = p[1];
  const x = a.value, y = b.value;
  if (c.kind === 0) {
    check(Object.is(x[0], k) && x[1] === v, "map entry");
    check(Object.is(y[0], k) && Object.is(y[1], k), "set entry");
  } else {
    check(Object.is(x, c.kind === 1 ? k : v), "map next");
    check(Object.is(y, k), "set next");
  }
  sum = (Math.imul(sum, 17) + map.get(k) + v) | 0;
}
for (let i = 0; i < 6; ++i) open(i);
for (; step < 40000; ++step) {
  const k = keys[draw(keys.length)], i = find(k), op = draw(256);
  if (op < 96) put(k, step, i);
  else if (op < 145) remove(k, i);
  else if (op < 161) { remove(k, i); put(k, step, -1); }
  else if (op === 161) {
    map.clear(); set.clear(); pairs = []; size = 0;
    for (let j = 0; j < cursors.length; ++j) cursors[j].at = 0;
  } else if (op < 169) open(draw(cursors.length));
  else if (op < 219) advance(cursors[draw(cursors.length)]);
  else {
    check(map.has(k) === (i >= 0) && set.has(k) === (i >= 0), "has");
    check(map.get(k) === (i < 0 ? undefined : pairs[i][1]), "get");
  }
  check(size === map.size && size === set.size, "size");
  sum = (sum + 3 * map.size + set.size + i) | 0;
  if ((step & 7) === 0) advance(cursors[draw(cursors.length)]);
}
for (let j = 0; j < cursors.length; ++j) {
  if (j === 0) open(j);
  while (!cursors[j].done) advance(cursors[j]);
  advance(cursors[j]);
}
console.log("steps", step, "sum", sum, "errors", errors);
