// Every getter may start a collection. Keep the iterator, callback, first
// entry component and result reachable only through the operation being tested.
const kept = [];
function churn() {
  for (let i = 0; i < 32; ++i) kept[i] = { i, s: "heap-" + i, a: [i, { i }] };
}
function integrity() {
  for (const x of kept) if (x.s !== "heap-" + x.i || x.a[1].i !== x.i) throw Error("clobbered");
}
function entries(offset) {
  return {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          churn();
          if (i === 9) return { done: true };
          const n = offset + i++;
          return { get done() { churn(); return false; }, get value() {
            churn();
            return {
              get 0() { churn(); return { id: n, a: [n + 1] }; },
              get 1() { churn(); return { value: n * 10 }; }
            };
          } };
        }
      };
    }
  };
}
class ReMap extends Map {
  get set() {
    const state = { calls: 0 };
    churn();
    return function(k, v) {
      churn();
      Map.prototype.set.call(this, k, v.value + ++state.calls);
    };
  }
}
class ReSet extends Set {
  get add() {
    const state = { factor: 3 };
    churn();
    return function(v) { churn(); Set.prototype.add.call(this, v * state.factor); };
  }
}
function numbers(from, n) {
  return { [Symbol.iterator]() {
    let i = 0;
    return { next() {
      churn();
      return { done: i >= n, value: from + i++ };
    } };
  } };
}
for (let i = 0; i < 3; ++i) {
  const m = new ReMap(entries(i * 20)), s = new ReSet(numbers(i, 6));
  let sum = 0;
  m.forEach(function(v, k, owner) {
    churn();
    if (owner !== m || this !== s) throw Error("receiver");
    sum += k.a[0] + k.id + v;
    if (k.id === i * 20) {
      for (let j = 0; j < 50; ++j) Map.prototype.set.call(m, {id: 200 + j, a: [1]}, j);
      churn();
    }
    if (k.id === 202) {
      m.clear(); churn();
      Map.prototype.set.call(m, {id: 500, a: [2]}, 33);
    }
  }, s);
  let log = [];
  s.forEach((v, k, owner) => {
    churn(); log.push(v === k && s === owner ? v : -1);
    if (v === i * 3) { s.clear(); s.add(99); churn(); }
  });
  console.log("nested", i, sum, m.size, log.join());
  integrity();
}
const array = [{get 0() { array.length = 1; this[1] = 44; array.push([2, 55]); return 1; }}];
console.log("live array", [...new Map(array)].join());
const changed = [1, 2, 3];
const g = Map.groupBy(changed, function(v, i) {
  "use strict";
  if (this !== undefined) throw Error("callback this");
  if (i === 0) { changed.shift(); changed.push(4, 5); }
  churn(); return i === 0 ? -0 : i < 3 ? NaN : 0;
});
console.log("groups", [...g.keys()].map(x => Object.is(x, -0) ? "minus" : String(x)).join(), g.get(0).join(), g.get(NaN).join());
for (let k = 0; k < 4; ++k) {
  const result = Map.groupBy(entries(k), (x, i) => { churn(); return i % 3; });
  const list = result.get(k % 3);
  console.log("held groups", result.size, list.length, list[0][0].id, list[2][1].value);
  integrity();
}
function thrown(body) {
  const trace = [];
  const input = { [Symbol.iterator]() { return {
    next() { churn(); return { done: false, value: { get 0() { churn(); return {}; }, get 1() { churn(); throw {tag: "entry"}; } } }; },
    return() { trace.push("closed"); churn(); throw {tag: "close"}; }
  }; } };
  try { body(input); } catch (e) { churn(); trace.push(e.tag); }
  console.log(trace.join());
}
thrown(x => new Map(x));
thrown(x => Map.groupBy(x, () => { throw {tag: "group"}; }));
class Throwing extends Set { add() { throw {tag: "adder"}; } }
thrown(x => new Throwing(x));
const exposed = new Map([[1,2], [3,4]]).entries();
console.log("iterator consumed", [...new Map(exposed)].join(), exposed.next().done);
integrity();

// Copy a dense table, a sparse table, and a partially consumed iterator.
// Mutation after the copy must leave each of the three results unchanged.
const a = new Map(), b = new Set();
for (let i = 0; i < 65; ++i) { a.set(i, i + 1); b.add(i); }
const dense = new Map(a), denseSet = new Set(b);
for (let i = 0; i < 60; i += 2) { a.delete(i); b.delete(i); }
const sparse = new Map(a), sparseSet = new Set(b);
const rest = a.entries();
rest.next();
const copied = new Map(rest);
a.set(1, 20); a.delete(3); b.clear();
console.log("copies", dense.size, dense.get(4), denseSet.has(4), sparse.size, sparse.get(3),
            sparseSet.has(4), sparseSet.has(5), copied.size, copied.has(1), rest.next().done);
// A getter returning the built-in set can still modify the destination.
const before = Map.prototype.set;
let prior;
try {
  Object.defineProperty(Map.prototype, "set", {configurable: true, get() {
    before.call(this, -1, 7);
    return before;
  }});
  prior = new Map(sparse);
} finally {
  Object.defineProperty(Map.prototype, "set", {configurable: true, writable: true, value: before});
}
console.log("pre-filled", prior.size, prior.get(-1), prior.get(3));
