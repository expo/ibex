// Edge cases for ES2025 Set methods (mutation during has/keys, duplicate keys in other,
// Infinity/-Infinity/NaN/negative/string sizes, iterator close on early exit and throw),
// Map/Set constructor edge cases, Map.groupBy edge cases, WeakRef/FinalizationRegistry subclasses,
// and compiled layout loosening.

// 1. Set methods with mutation during iteration / has()
{
  // intersection: r.live <= l.size, has() clears/mutates receiver
  const a = new Set([1, 2, 3, 4]);
  const res1 = a.intersection({
    size: 10,
    has(v) {
      if (v === 1) { a.delete(2); a.add(5); }
      return v === 1 || v === 3 || v === 5;
    },
    keys() { throw new Error("should not call keys"); },
  });
  console.log("1a:inter_mut", [...res1].join(","));

  // intersection: r.live > l.size, keys() yields duplicates and mutates receiver
  const b = new Set([1, 2, 3, 4, 5]);
  const res2 = b.intersection({
    size: 2,
    has() { throw new Error("should not call has"); },
    keys() {
      const vals = [2, 2, 4, 6, 3];
      let i = 0;
      return {
        next() {
          if (i === 1) b.delete(4);
          return i < vals.length ? { done: false, value: vals[i++] } : { done: true };
        },
      };
    },
  });
  console.log("1b:inter_keys_mut", [...res2].join(","));

  // symmetricDifference: keys() yields same element twice when present in receiver vs absent
  const c = new Set([1, 2]);
  const res3 = c.symmetricDifference({
    size: 4,
    has() { return false; },
    keys() {
      const vals = [1, 1, 3, 3, 2, 4];
      let i = 0;
      return { next: () => i < vals.length ? { done: false, value: vals[i++] } : { done: true } };
    },
  });
  console.log("1c:sym_dups", [...res3].join(","));

  // symmetricDifference: keys() deletes from receiver before yielding element
  const d = new Set([1, 2, 3]);
  const res4 = d.symmetricDifference({
    size: 2,
    has() { return false; },
    keys() {
      let i = 0;
      return {
        next() {
          if (i === 0) { i++; d.delete(2); return { done: false, value: 2 }; }
          if (i === 1) { i++; d.add(4); return { done: false, value: 4 }; }
          return { done: true };
        },
      };
    },
  });
  console.log("1d:sym_mut", [...res4].join(","));

  // difference: r.live <= l.size, has() mutates receiver (output already copied!)
  const e = new Set([1, 2, 3]);
  const res5 = e.difference({
    size: 10,
    has(v) {
      if (v === 1) { e.clear(); e.add(99); }
      return v === 2;
    },
    keys() { throw new Error("no keys"); },
  });
  console.log("1e:diff_mut", [...res5].join(","));

  // difference: r.live > l.size, keys() deletes element
  const f = new Set([1, 2, 3, 4, 5]);
  const res6 = f.difference({
    size: 2,
    has() { throw new Error("no has"); },
    keys() {
      const vals = [2, -0, 4, 2];
      let i = 0;
      return { next: () => i < vals.length ? { done: false, value: vals[i++] } : { done: true } };
    },
  });
  console.log("1f:diff_keys", [...res6].join(","));
}

// 2. Set methods size coercion and errors
{
  const s = new Set([1, 2]);
  const cases = [
    { size: Infinity, has: () => true, keys: () => [][Symbol.iterator]() },
    { size: "2", has: (x) => x === 1 || x === 2, keys: () => [1, 2][Symbol.iterator]() },
    { size: 2.9, has: (x) => x === 1, keys: () => [1][Symbol.iterator]() },
    { size: -0, has: () => false, keys: () => [][Symbol.iterator]() },
  ];
  console.log("2a:sizes",
    s.isSubsetOf(cases[0]),
    s.isSubsetOf(cases[1]),
    s.isSupersetOf(cases[2]),
    s.isDisjointFrom(cases[3])
  );

  const badSizes = [NaN, undefined, -1, -Infinity, "abc", Symbol("x")];
  const errs = [];
  for (const sz of badSizes) {
    try { s.union({ size: sz, has() {}, keys() {} }); errs.push("ok"); }
    catch (e) { errs.push(e.name); }
  }
  console.log("2b:bad_sizes", errs.join(","));

  // isSupersetOf and isDisjointFrom must close keys iterator on early false return
  let closedSup = 0, closedDisj = 0;
  const rSup = new Set([1, 2, 3]).isSupersetOf({
    size: 2,
    has() { return false; },
    keys() {
      let i = 0;
      return {
        next() { return { done: false, value: i++ === 0 ? 1 : 99 }; },
        return() { closedSup++; return { done: true }; },
      };
    },
  });
  const rDisj = new Set([1, 2, 3]).isDisjointFrom({
    size: 2,
    has() { return false; },
    keys() {
      let i = 0;
      return {
        next() { return { done: false, value: i++ === 0 ? 99 : 2 }; },
        return() { closedDisj++; return { done: true }; },
      };
    },
  });
  console.log("2c:early_close", rSup, closedSup, rDisj, closedDisj);
}

// 3. -0 normalization across Set methods, Map, Map.groupBy
{
  const a = new Set([-0]);
  const b = new Set([0]);
  console.log("3a:negzero_set",
    Object.is([...a][0], 0),
    Object.is([...new Set().union({ size: 1, has: () => false, keys: () => [-0][Symbol.iterator]() })][0], 0),
    Object.is([...a.intersection(b)][0], 0),
    a.difference(b).size,
    a.symmetricDifference(b).size
  );
  const m = new Map([[-0, "z"]]);
  console.log("3b:negzero_map", Object.is([...m.keys()][0], 0), m.get(0), m.get(-0));
  const g = Map.groupBy([1, 2], () => -0);
  console.log("3c:negzero_groupby", Object.is([...g.keys()][0], 0), g.get(0).length);
}

// 4. Compiled Map/Set layout loosening (mixing keys and values dynamically)
{
  const m = new Map();
  for (let i = 0; i < 10; i++) m.set(i, i * 2);
  // Loosen key type and value type via dynamic Map.prototype.set call
  const setFn = Map.prototype.set;
  setFn.call(m, "str_key", { obj: true });
  setFn.call(m, 123456789012345678901234567890n, "big");
  console.log("4a:loosen_map", m.size, m.get(5), m.get("str_key").obj, m.get(123456789012345678901234567890n));

  const s = new Set();
  for (let i = 0; i < 10; i++) s.add(i);
  const addFn = Set.prototype.add;
  addFn.call(s, "hello_long_string");
  addFn.call(s, 999999999999999999999n);
  console.log("4b:loosen_set", s.size, s.has(3), s.has("hello_long_string"), s.has(999999999999999999999n));
}

// 5. Subclassing Map, Set, WeakMap, WeakSet, WeakRef, FinalizationRegistry & Symbol.species
{
  class MyMap extends Map {}
  class MySet extends Set {}
  class MyWeakMap extends WeakMap {}
  class MyWeakSet extends WeakSet {}
  class MyWeakRef extends WeakRef {}
  class MyFR extends FinalizationRegistry {}

  const o = {};
  const mm = new MyMap([["a", 1]]);
  const ms = new MySet([1, 2]);
  const mwm = new MyWeakMap([[o, 9]]);
  const mws = new MyWeakSet([o]);
  const mwr = new MyWeakRef(o);
  const mfr = new MyFR(() => {});
  mfr.register(o, 1, o);
  console.log("5a:subclasses",
    mm instanceof MyMap, mm instanceof Map, mm.get("a"),
    ms instanceof MySet, ms instanceof Set, ms.has(2),
    mwm instanceof MyWeakMap, mwm.get(o),
    mws instanceof MyWeakSet, mws.has(o),
    mwr instanceof MyWeakRef, mwr.deref() === o,
    mfr instanceof MyFR, mfr.unregister(o)
  );
  console.log("5b:species", Map[Symbol.species] === Map, Set[Symbol.species] === Set, MyMap[Symbol.species] === MyMap);
}

// 6. Map.prototype.size / Set.prototype.size override invalidates fast size_usual cache
{
  const m = new Map([[1, 2]]);
  const s = new Set([1, 2, 3]);
  const before = [m.size, s.size];
  const origMDesc = Object.getOwnPropertyDescriptor(Map.prototype, "size");
  const origSDesc = Object.getOwnPropertyDescriptor(Set.prototype, "size");
  Object.defineProperty(Map.prototype, "size", { get() { return 777; }, configurable: true });
  Object.defineProperty(Set.prototype, "size", { get() { return 888; }, configurable: true });
  const during = [m.size, s.size];
  Object.defineProperty(Map.prototype, "size", origMDesc);
  Object.defineProperty(Set.prototype, "size", origSDesc);
  const after = [m.size, s.size];
  console.log("6:size_override", before.join(","), during.join(","), after.join(","));
}

// 7. WeakRef / FinalizationRegistry receiver errors & non-new constructor errors
{
  const errs = [];
  for (const fn of [
    () => Map(),
    () => Set(),
    () => WeakMap(),
    () => WeakSet(),
    () => WeakRef({}),
    () => FinalizationRegistry(() => {}),
    () => WeakRef.prototype.deref.call({}),
    () => FinalizationRegistry.prototype.register.call({}, {}, 1),
    () => FinalizationRegistry.prototype.unregister.call({}, {}),
    () => Map.prototype.get.call(new Set(), 1),
    () => Set.prototype.has.call(new Map(), 1),
    () => WeakMap.prototype.get.call(new Map(), {}),
    () => WeakSet.prototype.has.call(new Set(), {}),
    () => Map.groupBy([], 123),
  ]) {
    try { fn(); errs.push("ok"); } catch (e) { errs.push(e.name); }
  }
  console.log("7:errors", errs.join(","));
}
