// Targeted edge-case tests for Array, Array.from, Array.of, Array.isArray, and all Array.prototype methods.
// Designed to run identically in Node, Ibex interpreter, and Ibex compiled (plain and GC=2).

function show(x) {
  if (Array.isArray(x)) {
    const parts = [];
    for (let i = 0; i < x.length; i++) {
      parts.push(i in x ? show(x[i]) : "<hole>");
    }
    return "[" + parts.join(",") + "]#" + x.length;
  }
  if (typeof x === "symbol") return x.toString();
  if (typeof x === "bigint") return x.toString() + "n";
  if (Object.is(x, -0)) return "-0";
  if (typeof x === "string") return JSON.stringify(x);
  if (x && typeof x === "object") {
    const ks = Object.keys(x);
    return "{" + ks.map((k) => k + ":" + show(x[k])).join(",") + "}";
  }
  return String(x);
}

function check(label, fn) {
  try {
    console.log(label, "OK", show(fn()));
  } catch (e) {
    console.log(label, "ERR", e && e.name ? e.name : String(e));
  }
}

// 1. Constructor & sparse giant lengths
check("ctor-0", () => new Array());
check("ctor-1-num", () => new Array(5));
check("ctor-1-str", () => new Array("5"));
check("ctor-many", () => new Array(1, 2, 3));
check("ctor-max", () => { const a = new Array(4294967295); return [a.length, 0 in a, 4294967294 in a]; });
check("ctor-neg", () => new Array(-1));
check("ctor-frac", () => new Array(1.5));
check("ctor-nan", () => new Array(NaN));
check("ctor-inf", () => new Array(Infinity));
check("ctor-over", () => new Array(4294967296));
check("ctor-sub", () => {
  class Sub extends Array { tag() { return "sub"; } }
  const s = new Sub(3);
  return [s instanceof Sub, s instanceof Array, s.length, s.tag()];
});

// 2. Array.isArray with nested and revoked proxies
check("isArray-basic", () => [Array.isArray([]), Array.isArray({}), Array.isArray("ab"), Array.isArray(null), Array.isArray(new Int32Array(2))]);
check("isArray-proxy", () => {
  const p1 = new Proxy([], {});
  const p2 = new Proxy(p1, {});
  const p3 = new Proxy({}, {});
  return [Array.isArray(p1), Array.isArray(p2), Array.isArray(p3)];
});
check("isArray-revoked", () => {
  const r = Proxy.revocable([], {});
  r.revoke();
  return Array.isArray(r.proxy);
});
check("isArray-nested-revoked", () => {
  const r = Proxy.revocable([], {});
  const outer = new Proxy(r.proxy, {});
  r.revoke();
  return Array.isArray(outer);
});

// 3. Array.of
check("of-basic", () => [Array.of(), Array.of(3), Array.of(1, undefined, 2)]);
check("of-non-ctor", () => Array.of.call({}, 1, 2));
check("of-custom-ctor", () => {
  function Box(n) { this.createdWith = n; }
  const b = Array.of.call(Box, "a", "b");
  return [b.createdWith, b[0], b[1], b.length];
});
check("of-defines-not-sets", () => {
  function Sub() {}
  Object.defineProperty(Sub.prototype, "0", { set() { throw new Error("setter"); } });
  const x = Array.of.call(Sub, 42);
  return [x[0], x.length];
});

// 4. Array.from
check("from-iter-map", () => Array.from(new Set([10, 20, 30]), function(v, i) { return v + i + this.bias; }, { bias: 100 }));
check("from-arraylike-holes", () => Array.from({ length: 4, 1: "x", 3: "y" }));
check("from-map-closes-iter", () => {
  let closed = 0;
  const it = {
    i: 0,
    [Symbol.iterator]() { return this; },
    next() { return { value: this.i++, done: false }; },
    return() { closed++; return {}; }
  };
  try {
    Array.from(it, (v) => { if (v === 2) throw new RangeError("stop"); return v; });
  } catch (e) {
    return [e.name, closed];
  }
  return ["no-err", closed];
});
check("from-create-throws-closes-iter", () => {
  let closed = 0;
  const it = {
    [Symbol.iterator]() { return this; },
    next() { return { value: 1, done: false }; },
    return() { closed++; return {}; }
  };
  function Frozen() { return Object.freeze({}); }
  try {
    Array.from.call(Frozen, it);
  } catch (e) {
    return [e.name, closed];
  }
  return ["no-err", closed];
});
check("from-string-surrogates", () => Array.from("a\uD83D\uDE00b"));

// 5. Symbol.species accessor / constructor checks
check("species-custom", () => {
  class MyArr extends Array {}
  const a = new MyArr(1, 2, 3);
  const s = a.slice(1);
  const m = a.map((x) => x * 10);
  const f = a.filter((x) => x > 1);
  const c = a.concat([4]);
  const fl = new MyArr([1], [2]).flat();
  const sp = a.splice(1, 1);
  return [s instanceof MyArr, m instanceof MyArr, f instanceof MyArr, c instanceof MyArr, fl instanceof MyArr, sp instanceof MyArr];
});
check("species-null-fallback", () => {
  class NullSp extends Array { static get [Symbol.species]() { return null; } }
  const a = new NullSp(1, 2, 3);
  const s = a.slice(0);
  return [s instanceof NullSp, s instanceof Array, s];
});
check("species-non-ctor", () => {
  class BadSp extends Array { static get [Symbol.species]() { return 123; } }
  return new BadSp(1, 2).slice(0);
});
check("species-accessor-on-proto", () => {
  // Replacing Array.prototype.constructor with a getter that returns Array must still invoke the getter!
  let getterCalls = 0;
  const orig = Object.getOwnPropertyDescriptor(Array.prototype, "constructor");
  Object.defineProperty(Array.prototype, "constructor", {
    configurable: true,
    get() { getterCalls++; return Array; }
  });
  try {
    const out = [1, 2, 3].slice(1);
    return [getterCalls, out];
  } finally {
    Object.defineProperty(Array.prototype, "constructor", orig);
  }
});
check("species-toSorted-ignores-species", () => {
  let called = 0;
  class Sp extends Array { static get [Symbol.species]() { called++; return Sp; } }
  const a = new Sp(3, 1, 2);
  const b = a.toSorted();
  const c = a.toReversed();
  const d = a.toSpliced(1, 1, 9);
  const e = a.with(0, 8);
  return [called, b instanceof Sp, c instanceof Sp, d instanceof Sp, e instanceof Sp, b, c, d, e];
});

// 6. Push / pop / shift / unshift / splice / copyWithin / fill / reverse on weird receivers
check("push-limit", () => Array.prototype.push.call({ length: 9007199254740991 }, 1));
check("unshift-limit", () => Array.prototype.unshift.call({ length: 9007199254740991 }, 1));
check("unshift-0-at-limit", () => {
  const o = { length: 9007199254740991 };
  return [Array.prototype.unshift.call(o), o.length];
});
check("pop-frozen", () => Array.prototype.pop.call(Object.freeze([1, 2])));
check("pop-empty-frozen", () => Array.prototype.pop.call(Object.freeze([])));
check("shift-holes", () => {
  const a = [1, , 3, , 5];
  const x = a.shift();
  return [x, a];
});
check("shift-long-queue", () => {
  const q = [];
  for (let i = 0; i < 100; i++) q.push(i);
  let sum = 0;
  for (let i = 0; i < 80; i++) sum += q.shift();
  return [sum, q.length, q[0], q[q.length - 1]];
});
check("splice-grow-shrink", () => {
  const a = [1, 2, 3, 4, 5];
  const r1 = a.splice(1, 2, 10, 20, 30, 40);
  const r2 = a.splice(-3, 2, 99);
  const r3 = a.splice(2);
  return [r1, r2, r3, a];
});
check("splice-holes-preserved", () => {
  const a = [1, , 3, , 5];
  const r = a.splice(1, 3, "x");
  return [r, a];
});
check("copyWithin-overlap", () => {
  const a = [0, 1, 2, 3, 4, 5, 6, 7];
  a.copyWithin(2, 0, 5);
  const b = [0, 1, 2, 3, 4, 5, 6, 7];
  b.copyWithin(0, 2, 7);
  const c = [0, , 2, , 4];
  c.copyWithin(1, 0, 4);
  return [a, b, c];
});
check("reverse-holes-and-proto", () => {
  const o = { length: 5, 0: "a", 3: "d" };
  Array.prototype.reverse.call(o);
  return [0 in o, 1 in o, 2 in o, 3 in o, 4 in o, o[1], o[4]];
});
check("reverse-delete-fails", () => {
  const o = { length: 2 };
  Object.defineProperty(o, "0", { value: 1, configurable: false, writable: true });
  return Array.prototype.reverse.call(o);
});
check("fill-edges", () => {
  const a = [1, 2, 3, 4, 5];
  a.fill(9, -3, -1);
  a.fill(7, 3, 1);
  return a;
});

// 7. indexOf, lastIndexOf, includes, at with -0, NaN, BigInt, holes, wide strings
check("search-numbers", () => {
  const a = [NaN, -0, 1, 2n, "abc", "a\u2603b", undefined, , "0123456789longtext"];
  return [
    a.indexOf(NaN),
    a.includes(NaN),
    a.indexOf(0),
    a.indexOf(-0),
    a.lastIndexOf(0),
    a.includes(0),
    a.indexOf(2n),
    a.lastIndexOf(2n),
    a.includes(2n),
    a.indexOf("a" + "\u2603" + "b"),
    a.lastIndexOf("a" + "\u2603" + "b"),
    a.includes("0123456789" + "longtext"),
    a.indexOf(undefined),
    a.lastIndexOf(undefined),
    a.includes(undefined),
    [, ,].indexOf(undefined),
    [, ,].includes(undefined),
    a.lastIndexOf(1, -100),
    a.lastIndexOf(1, 100),
    a.indexOf(1, -20),
    a.at(-1),
    a.at(-100),
    a.at(NaN),
    a.at(1.9)
  ];
});

// 8. Callbacks mutating the array during iteration
check("map-mutates-and-holes", () => {
  const a = [1, , 3, 4];
  const seen = [];
  const res = a.map((v, i, arr) => {
    seen.push(i + ":" + v);
    if (i === 0) { delete arr[2]; arr.push(99); }
    return v * 2;
  });
  return [seen, res, a];
});
check("find-visits-holes", () => {
  const a = [1, , 3];
  const seen = [];
  const found = a.find((v, i) => { seen.push(i + ":" + v); return v === undefined; });
  const fi = a.findIndex((v) => v === undefined);
  const fl = a.findLast((v, i) => i === 1);
  const fli = a.findLastIndex((v) => v === undefined);
  return [seen, found, fi, fl, fli];
});
check("reduce-holes-and-empty", () => {
  const a = [, , 10, , 20, ,];
  const r1 = a.reduce((acc, x, i) => acc + x + i);
  const r2 = a.reduceRight((acc, x, i) => acc + x + i);
  return [r1, r2];
});
check("reduce-empty-throws", () => [, ,].reduce((a, b) => a + b));
check("reduceRight-empty-throws", () => [].reduceRight((a, b) => a + b));

// 9. flat & flatMap edge cases
check("flat-depths", () => {
  const a = [1, [2, , [3, [4]]], , 5];
  return [a.flat(0), a.flat(), a.flat(2), a.flat(Infinity), a.flat(-1), a.flat(NaN)];
});
check("flatMap-nested-not-deep", () => [1, 2, 3].flatMap((x) => [[x], x * 10]));
check("flat-revoked-proxy", () => {
  const r = Proxy.revocable([1], {});
  r.revoke();
  return [r.proxy].flat();
});

// 10. sort & toSorted: stability, UTF-16 default, undefined & holes, hostile comparator
check("sort-default-utf16", () => [10, 9, 2, "100", "20", undefined, , "a\uD800", "a\u00FF", "a\uE000"].sort());
check("sort-stable", () => {
  const items = [];
  for (let i = 0; i < 60; i++) items.push({ k: i % 5, i });
  items.sort((a, b) => a.k - b.k);
  let ok = true;
  for (let i = 1; i < items.length; i++) {
    if (items[i - 1].k > items[i].k) ok = false;
    if (items[i - 1].k === items[i].k && items[i - 1].i > items[i].i) ok = false;
  }
  return [ok, items.length];
});
check("sort-inconsistent-comparator", () => {
  const a = [];
  for (let i = 0; i < 50; i++) a.push(i);
  let step = 0;
  a.sort(() => ((step++ * 7) % 3) - 1);
  // Result order is unspecified, but multiset must be intact!
  const sorted = a.slice().sort((x, y) => x - y);
  let ok = sorted.length === 50;
  for (let i = 0; i < 50; i++) if (sorted[i] !== i) ok = false;
  return ok;
});
check("sort-mutates-receiver", () => {
  const a = [4, 2, 5, 1, 3];
  a.sort((x, y) => { a.length = 2; return x - y; });
  return a;
});
check("sort-throws", () => {
  const a = [3, 1, 2];
  return a.sort(() => { throw new RangeError("cmp"); });
});
check("toSorted-holes-become-undefined", () => [3, , 1, undefined, 2].toSorted((a, b) => a - b));
check("toSorted-does-not-mutate", () => {
  const a = [3, 1, 2];
  const b = a.toSorted();
  return [a, b];
});

// 11. join, toString, toLocaleString, circular join, views of strings
check("join-circular", () => {
  const a = [1];
  a.push(a);
  a.push(2);
  return [a.join("-"), a.toString()];
});
check("join-slice-views", () => {
  const big = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
  const v1 = big.slice(5, 30);
  const v2 = big.slice(10, 45);
  const sep = big.slice(2, 15);
  return [v1, v2, 42, null, undefined, , true, false].join(sep);
});
check("join-wide", () => ["hello", "\u2603\uD83D\uDE00", 123].join("\u2014"));
check("toString-fallback", () => {
  const o = { join: 42 };
  return Array.prototype.toString.call(o);
});
check("toLocaleString-basic", () => {
  const custom = { toLocaleString() { return "CUSTOM"; } };
  return [1, null, undefined, , custom, "x"].toLocaleString();
});
check("toLocaleString-throws", () => [{ toLocaleString: 5 }].toLocaleString());

// 12. with / toSpliced / toReversed edge cases
check("with-edges", () => {
  const a = [10, , 30];
  return [a.with(1, 20), a.with(-1, 99), a.with(NaN, 7), a];
});
check("with-oob-pos", () => [1, 2].with(2, 9));
check("with-oob-neg", () => [1, 2].with(-3, 9));
check("toSpliced-edges", () => {
  const a = [1, , 3, 4];
  return [a.toSpliced(1, 2, "a", "b"), a.toSpliced(), a.toSpliced(2), a];
});
check("toReversed-holes", () => [1, , 3, ,].toReversed());

// 13. concat with Symbol.isConcatSpreadable
check("concat-spreadable", () => {
  const a = [1, 2];
  a[Symbol.isConcatSpreadable] = false;
  const b = { length: 2, 0: "x", 1: "y", [Symbol.isConcatSpreadable]: true };
  return [0].concat(a, b, 3);
});

// 14. Array.prototype.slice.call(arguments, k)
check("args-cut", () => {
  function f(a, b) {
    return [
      Array.prototype.slice.call(arguments),
      Array.prototype.slice.call(arguments, 1),
      Array.prototype.slice.call(arguments, 2),
      Array.prototype.slice.call(arguments, 10),
      Array.prototype.slice.call(arguments, -1)
    ];
  }
  return f(10, 20, 30, 40);
});

// 15. Big indices (> 2^32 - 1) on array-like objects
check("big-index-arraylike", () => {
  const base = 4294967294;
  const o = { length: base + 3 };
  o[base] = "a";
  o[base + 1] = "b";
  o[base + 2] = "c";
  return [
    Array.prototype.at.call(o, -1),
    Array.prototype.at.call(o, base),
    Array.prototype.slice.call(o, base),
    Array.prototype.indexOf.call(o, "c", base),
    Array.prototype.lastIndexOf.call(o, "a", base + 2),
    Array.prototype.includes.call(o, "b", base)
  ];
});
