// Map, Set, their iterators, and iterating over class instances.
const show = (name, x) => console.log(name + ": " + JSON.stringify(x));
const m = new Map;
m.set("b", 1).set("a", 2).set("c", 3).set("b", 10);
show("size", [m.size, m.get("a"), m.get("zz") === undefined, m.has("c"), m.has("d")]);
for (const k of m.keys()) console.log("key " + k);
for (const v of m.values()) console.log("value " + v);
for (const [k, v] of m) console.log(k + "=" + v);
for (const [k, v] of m.entries()) console.log(k + "=" + v);
m.delete("a");
show("deleted", [m.delete("a"), m.size, Array.from(m.keys()), Array.from(m.values())]);
m.set("a", 4);
show("again", Array.from(m.keys()));
m.forEach((v, k) => console.log("each " + k + " " + v));
// Many entries, with numbers, holes and growth.
const big = new Map;
for (let i = 0; i < 1000; i++) big.set(i * 3, i);
for (let i = 0; i < 1000; i += 2) big.delete(i * 3);
let sum = 0, count = 0;
for (const [k, v] of big) { sum += k * 2 + v; count++; }
show("big", [big.size, sum, count, big.get(3), big.get(6) === undefined, big.get(2997)]);
for (let i = 0; i < 3000; i++) big.set(i, -i);
let first = 0, n = 0;
for (const k of big.keys()) { if (n++ < 5) first = first * 10000 + k; }
show("grown", [big.size, first, big.get(2999), big.get(0)]);
big.clear();
show("cleared", [big.size, big.has(3)]);
big.set(1, 2);
show("refilled", Array.from(big.values()));
// Keys of several kinds at once.
const mixed = new Map;
const o1 = { x: 1 }, o2 = { x: 2 };
mixed.set(o1, "one"); mixed.set(o2, "two"); mixed.set("1", "text"); mixed.set(1, "number"); mixed.set(true, "bool"); mixed.set(null, "null"); mixed.set(undefined, "undef"); mixed.set(NaN, "nan"); mixed.set("", "empty"); mixed.set(-0, "zero");
show("mixed", [mixed.get(o1), mixed.get(o2), mixed.get("1"), mixed.get(1), mixed.get(true), mixed.get(null), mixed.get(undefined), mixed.get(0 / 0), mixed.get(""), mixed.get(0), mixed.size]);
show("other object", mixed.get({ x: 1 }) === undefined);
// The same text from different places.
const words = new Map;
const text = "the cat and the dog and the bird sat on the mat by the old oak tree near the red barn";
for (const w of text.split(" ")) words.set(w, (words.get(w) || 0) + 1);
for (const [w, c] of words) console.log(w + " " + c);
show("joined", [words.get("t" + "he"), words.get("bi" + "rd"), words.has("b"), words.size]);
// Changing a Map while going over it.
const live = new Map([[1, "a"], [2, "b"]]);
let steps = 0;
for (const [k, v] of live) { console.log("live " + k + v); if (k < 3) live.set(k + 2, v + "+"); if (++steps > 20) break; }
for (const k of live.keys()) { if (k % 2) live.delete(k); }
show("left", Array.from(live.keys()));
// Sets.
const s = new Set([3, 1, 3, 2, 1]);
show("set", [s.size, s.has(3), s.has(4), Array.from(s)]);
s.add(9).add(1);
let total = 0;
for (const x of s) total = total * 10 + x;
show("set total", total);
show("unique words", new Set(text.split(" ")).size);
show("spread set", [...s, ...m.keys(), ...new Set("a,b,a".split(","))]);
s.forEach((x) => console.log("member " + x));
show("set entries", Array.from(s.entries()));
show("empty", [new Set().size, new Map().size, Array.from(new Set()).length]);
// Iterators by hand.
const it = m.entries();
let r = it.next();
while (!r.done) { console.log("next " + r.value[0] + " " + r.value[1]); r = it.next(); }
show("after", [it.next().done, it.next().value === undefined]);
const [key, value] = m.entries().next().value;
show("first", [key, value]);
const part = m.keys();
part.next();
show("rest", Array.from(part));
show("rest again", Array.from(part));
for (const k of part) console.log("never " + k);
// Iterating over instances of classes.
class Range {
  constructor(a, b) { this.a = a; this.b = b; }
  [Symbol.iterator]() { return new RangeIterator(this.a, this.b); }
}
class RangeIterator {
  constructor(a, b) { this.at = a; this.end = b; }
  next() { return this.at < this.end ? { done: false, value: this.at++ } : { done: true, value: undefined }; }
  [Symbol.iterator]() { return this; }
}
let acc = 0;
for (const x of new Range(1, 6)) { if (x === 4) continue; acc = acc * 10 + x; }
show("range", acc);
for (const x of new Range(1, 6)) { if (x === 3) break; console.log("range " + x); }
class Pairs {
  constructor(m) { this.m = m; }
  [Symbol.iterator]() { return this.m.entries(); }
}
for (const [a, b] of new Pairs(m)) console.log("pair " + a + b);
// A tree of Maps that keeps two kinds of thing in one Map.
const LEAF = "";
const insert = (node, word, id) => {
  outer: for (let pos = 0; pos < word.length;) {
    for (const k of node.keys()) {
      if (k !== LEAF && word[pos] === k[0]) {
        const len = Math.min(word.length - pos, k.length);
        let off = 1;
        while (off < len && word[pos + off] === k[off]) ++off;
        const child = node.get(k);
        if (off === k.length) node = child;
        else { const mid = new Map; mid.set(k.slice(off), child); node.set(word.slice(pos, pos + off), mid); node.delete(k); node = mid; }
        pos += off;
        continue outer;
      }
    }
    const child = new Map;
    node.set(word.slice(pos), child);
    node = child;
    pos = word.length;
  }
  let data = node.get(LEAF);
  if (data === undefined) node.set(LEAF, data = new Map);
  data.set(id, (data.get(id) || 0) + 1);
};
const tree = new Map;
"romane romanus romulus rubens ruber rubicon rubicundus romane ruber".split(" ").forEach((w, i) => insert(tree, w, i));
const walk = (node, prefix) => {
  for (const [k, v] of node) {
    if (k === LEAF) { for (const [id, c] of v) console.log(prefix + " " + id + "x" + c); } else walk(v, prefix + k);
  }
};
walk(tree, "");
// Dropping a Map's contents again and again must not make it grow for ever.
const churn = new Map;
let kept = 0;
for (let i = 0; i < 100000; i++) { churn.set("k" + (i % 50), i); churn.delete("k" + ((i + 25) % 50)); kept += churn.size; }
show("churn", [churn.size, kept]);
// An iterator goes on where it was left, whoever goes over it.
function shared() { const it = new Map([[1, "a"], [2, "b"], [3, "c"]]).keys(); const x = Array.from(it), y = Array.from(it); return [x, y]; }
show("shared", shared());
function parts() { const it = new Set([1, 2, 3, 4]).values(); let s = 0; for (const x of it) { s = s * 10 + x; if (x === 2) break; } s *= 100; for (const x of it) s = s * 10 + x; return s; }
show("parts", parts());
