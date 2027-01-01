// GC-holding stress tests: every reference held across a JS callback in s/maps.lsr
// has a dedicated test that allocates heavily (triggers GC under GC=2) and mutates tables.

function churn() {
  let a = [];
  for (let i = 0; i < 64; i++) a.push({ x: i, s: "garbage_" + i + "_" + (i * 17) });
  return a.length;
}

// 1. construct_map: hold newly created Map `r` and `add_fn` across get(r, 'set') and iterator calls
{
  const log = [];
  class CustomMap extends Map {
    get set() {
      churn();
      return function(k, v) {
        churn();
        log.push(k + ":" + v);
        return Map.prototype.set.call(this, k, v);
      };
    }
  }
  const src = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          churn();
          if (i >= 12) return { done: true, value: undefined };
          const idx = i++;
          return {
            done: false,
            value: {
              get 0() { churn(); return "k" + idx; },
              get 1() { churn(); return { n: idx * 3 }; },
            },
          };
        },
      };
    },
  };
  const cm = new CustomMap(src);
  console.log("1:custom_map", cm.size, cm.get("k5").n, log.length);
}

// 2. construct_map fast Map->Map copy with overridden set method (holds t, r, add_fn, ek, ev)
{
  const orig = new Map();
  for (let i = 0; i < 16; i++) orig.set("m" + i, { v: i * 10 });
  const origSet = Map.prototype.set;
  let calls = 0;
  Map.prototype.set = function(k, v) {
    calls++;
    churn();
    if (calls === 3) {
      for (let j = 0; j < 20; j++) orig.set("extra" + j, { v: j });
    }
    return origSet.call(this, k, v);
  };
  let copyMap;
  try {
    copyMap = new Map(orig);
  } finally {
    Map.prototype.set = origSet;
  }
  console.log("2:map_copy_override", copyMap.size, copyMap.get("m10").v, copyMap.get("extra5").v, calls);
}

// 3. construct_map for Set with overridden add (holds r, add_fn, t, item x)
{
  const origAdd = Set.prototype.add;
  let n = 0;
  Set.prototype.add = function(x) {
    n++;
    churn();
    return origAdd.call(this, x);
  };
  const iter = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          churn();
          return i < 10 ? { done: false, value: { id: i++ } } : { done: true, value: undefined };
        },
      };
    },
  };
  let cs;
  try {
    cs = new Set(iter);
  } finally {
    Set.prototype.add = origAdd;
  }
  console.log("3:set_override", cs.size, n);
}

// 4. construct_map direct Map entry with getter on entry[0] and entry[1] (holds x, k across element_at(1))
{
  const entries = [];
  for (let i = 0; i < 10; i++) {
    entries.push({
      get 0() { churn(); return { keyId: i }; },
      get 1() { churn(); return { valId: i * 2 }; },
    });
  }
  const m = new Map(entries);
  let sum = 0;
  for (const [k, v] of m) sum += k.keyId + v.valId;
  console.log("4:direct_entry_getters", m.size, sum);
}

// 5. construct_map closes iterator on throw from add_fn or non-object entry
{
  let closed = 0;
  const src = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          churn();
          return i++ === 0 ? { done: false, value: ["a", 1] } : { done: false, value: 42 };
        },
        return() { closed++; churn(); return { done: true }; },
      };
    },
  };
  let caught = "";
  try { new Map(src); } catch (e) { caught = e.name; }
  console.log("5:entry_throw_close", caught, closed);
}

// 6. Map.prototype.forEach and Set.prototype.forEach: hold o, f, t, iter, args across callbacks & GC & growth
{
  const m = new Map();
  for (let i = 0; i < 12; i++) m.set({ k: i }, { v: i * 5 });
  const thisArg = { factor: 3 };
  let sum = 0;
  const cb = function(v, k, self) {
    churn();
    if (k.k === 2) {
      for (let j = 12; j < 25; j++) self.set({ k: j }, { v: j * 5 });
    }
    if (k.k === 5) self.delete(k);
    sum += v.v * this.factor + (self === m ? 1 : 0);
  };
  m.forEach(cb, thisArg);
  console.log("6a:map_foreach_gc", sum, m.size);

  const s = new Set();
  for (let i = 0; i < 10; i++) s.add({ k: i });
  let ssum = 0;
  s.forEach(function(v, k, self) {
    churn();
    if (v.k === 1) {
      for (let j = 10; j < 22; j++) self.add({ k: j });
    }
    ssum += v.k * this.factor + (v === k && self === s ? 1 : 0);
  }, thisArg);
  console.log("6b:set_foreach_gc", ssum, s.size);
}

// 7. Map.groupBy: hold out, t, x, k, callback across GC + fresh key objects + throw closing iterator
{
  const items = [];
  for (let i = 0; i < 20; i++) items.push({ n: i });
  const g = Map.groupBy(items, (x, idx) => {
    churn();
    if (idx === 0) return -0;
    if (idx === 1) return 0;
    if (idx === 2) return NaN;
    if (idx === 3) return 0 / 0;
    return "grp_" + (x.n % 4) + "_longsuffix";
  });
  console.log("7a:groupby", g.size, g.get(0).length, g.get(NaN).length, g.get("grp_0_longsuffix").length);

  let closed = 0;
  const badIter = {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() { churn(); return { done: false, value: { n: i++ } }; },
        return() { closed++; churn(); return { done: true }; },
      };
    },
  };
  let err = "";
  try {
    Map.groupBy(badIter, (x, idx) => {
      churn();
      if (idx === 3) throw new RangeError("stop");
      return "k" + idx;
    });
  } catch (e) { err = e.name + ":" + e.message; }
  console.log("7b:groupby_close", err, closed);
}

// 8. Set set-like methods: hold has_fn, keys_fn, out, q (own iter), t (keys iter), y (next result) across GC & mutation
{
  function makeLike(arr, mutateTarget) {
    return {
      get size() { churn(); return arr.length; },
      get has() {
        churn();
        return function(x) {
          churn();
          if (mutateTarget && x === 2) {
            for (let j = 100; j < 115; j++) mutateTarget.add(j);
          }
          return arr.includes(x);
        };
      },
      get keys() {
        churn();
        return function() {
          churn();
          let i = 0;
          return {
            next() {
              churn();
              if (i >= arr.length) return { done: true, value: undefined };
              const val = arr[i++];
              return {
                get done() { churn(); return false; },
                get value() { churn(); return val; },
              };
            },
            return() { churn(); return { done: true }; },
          };
        };
      },
    };
  }

  const a = new Set([1, 2, 3, 4, 5]);
  const u = a.union(makeLike([4, 5, 6, -0, NaN]));
  console.log("8a:union", [...u].map(String).join(","));

  const a2 = new Set([1, 2, 3]);
  const inter1 = a2.intersection(makeLike([2, 3, 4, 5, 6, 7], a2)); // r.live <= l.size (uses own iter q + has)
  const inter2 = new Set([1, 2, 3, 4, 5, 6]).intersection(makeLike([2, 5])); // r.live > l.size (uses keys iter t)
  console.log("8b:inter", [...inter1].join(","), [...inter2].join(","));

  const diff1 = new Set([1, 2, 3]).difference(makeLike([2, 4, 5, 6, 7])); // r.live <= l.size
  const diff2 = new Set([1, 2, 3, 4, 5]).difference(makeLike([2, 5])); // r.live > l.size
  console.log("8c:diff", [...diff1].join(","), [...diff2].join(","));

  const sym = new Set([1, 2, 3]).symmetricDifference(makeLike([2, 3, 4, 4, 5]));
  console.log("8d:sym", [...sym].join(","));

  const sub1 = new Set([1, 2]).isSubsetOf(makeLike([1, 2, 3]));
  const sub2 = new Set([1, 9]).isSubsetOf(makeLike([1, 2, 3]));
  const sup1 = new Set([1, 2, 3]).isSupersetOf(makeLike([1, 3]));
  const sup2 = new Set([1, 2, 3]).isSupersetOf(makeLike([1, 9]));
  const disj1 = new Set([1, 2]).isDisjointFrom(makeLike([3, 4, 5]));
  const disj2 = new Set([1, 2, 3, 4]).isDisjointFrom(makeLike([4, 9]));
  console.log("8e:preds", sub1, sub2, sup1, sup2, disj1, disj2);
}

// 9. WeakMap, WeakSet, WeakRef, FinalizationRegistry with non-registered vs registered Symbols + GC
{
  const symLocal = Symbol("local");
  const symGlobal = Symbol.for("global_sym_for_weak_test");
  const obj = { ok: 1 };
  const wm = new WeakMap([[obj, 10], [symLocal, 20]]);
  const ws = new WeakSet([obj, symLocal]);
  churn();
  console.log("9a:weak", wm.get(obj), wm.get(symLocal), wm.has(symGlobal), ws.has(obj), ws.has(symLocal), ws.has(symGlobal));
  let errs = 0;
  for (const bad of [null, undefined, 1, "a", 1n, true, symGlobal]) {
    try { wm.set(bad, 1); } catch (e) { if (e instanceof TypeError) errs++; }
    try { ws.add(bad); } catch (e) { if (e instanceof TypeError) errs++; }
    try { new WeakRef(bad); } catch (e) { if (e instanceof TypeError) errs++; }
  }
  const wr = new WeakRef(obj);
  const wrs = new WeakRef(symLocal);
  churn();
  console.log("9b:wref", errs, wr.deref() === obj, wrs.deref() === symLocal);

  const fr = new FinalizationRegistry(() => {});
  const tok = {};
  fr.register(obj, "held", tok);
  fr.register(symLocal, "held2", symLocal);
  churn();
  console.log("9c:final", fr.unregister(tok), fr.unregister(tok), fr.unregister(symLocal));
  let frErrs = 0;
  try { fr.register(obj, obj); } catch (e) { if (e instanceof TypeError) frErrs++; }
  try { fr.register(symGlobal, "x"); } catch (e) { if (e instanceof TypeError) frErrs++; }
  try { fr.register(obj, "x", symGlobal); } catch (e) { if (e instanceof TypeError) frErrs++; }
  try { fr.unregister(symGlobal); } catch (e) { if (e instanceof TypeError) frErrs++; }
  console.log("9d:final_errs", frErrs);
}
