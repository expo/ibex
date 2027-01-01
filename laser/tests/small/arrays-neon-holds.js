// GC-holding stress tests: every `hold` in arrays.lsr and sorting.lsr is exercised with fresh
// unreachable-except-for-the-hold objects across JS callbacks under GC=2 (collect at every chance).

function allocJunk(n) {
  let s = "";
  for (let i = 0; i < n; i++) s = "junk_" + i + "_" + (i * 17);
  return s;
}

// 1. begin_this holds `o` (fresh boxed primitive) across length getter / ToNumber / callbacks
function testBoxedThis() {
  Object.defineProperty(Number.prototype, "length", {
    configurable: true,
    get() { allocJunk(20); return 2; },
    set(v) { allocJunk(20); }
  });
  Object.defineProperty(Number.prototype, "0", {
    configurable: true,
    get() { allocJunk(20); return "zero"; },
    set(v) { allocJunk(20); }
  });
  Object.defineProperty(Number.prototype, "1", {
    configurable: true,
    get() { allocJunk(20); return "one"; },
    set(v) { allocJunk(20); }
  });
  Object.defineProperty(Number.prototype, "2", {
    configurable: true,
    get() { allocJunk(20); return "two"; },
    set(v) { allocJunk(20); }
  });
  try {
    const r1 = Array.prototype.slice.call(7, { valueOf() { allocJunk(20); return 0; } }, { valueOf() { allocJunk(20); return 2; } });
    const r2 = Array.prototype.map.call(7, (x, i) => { allocJunk(10); return x + i; });
    const r3 = Array.prototype.join.call(7, { toString() { allocJunk(20); return ":"; } });
    const r4 = Array.prototype.at.call(7, { valueOf() { allocJunk(20); return -1; } });
    const r5 = Array.prototype.includes.call(7, "one", { valueOf() { allocJunk(20); return 0; } });
    const r6 = Array.prototype.indexOf.call(7, "one", { valueOf() { allocJunk(20); return 0; } });
    const r7 = Array.prototype.lastIndexOf.call(7, "zero", { valueOf() { allocJunk(20); return 1; } });
    const r8 = Array.prototype.toReversed.call(7);
    const r9 = Array.prototype.toSpliced.call(7, 1, 0, "mid");
    const r10 = Array.prototype.with.call(7, 0, "new0");
    const r11 = Array.prototype.toSorted.call(7, (a, b) => { allocJunk(10); return a < b ? -1 : a > b ? 1 : 0; });
    const r12 = Array.prototype.flat.call(7, { valueOf() { allocJunk(20); return 1; } });
    const r13 = Array.prototype.flatMap.call(7, (x) => { allocJunk(10); return [x, x]; });
    const r14 = Array.prototype.reduce.call(7, (a, b) => { allocJunk(10); return a + "|" + b; });
    const r15 = Array.prototype.toLocaleString.call(7);
    const r16 = Array.prototype.concat.call(7, ["tail"]);
    const r17 = Array.prototype.toString.call(7);
    const r18 = Array.prototype.push.call(7, "p");
    const r19 = Array.prototype.pop.call(7);
    const r20 = Array.prototype.shift.call(7);
    const r21 = Array.prototype.unshift.call(7, "u");
    const r22 = Array.prototype.splice.call(7, 0, 1, "s");
    const r23 = Array.prototype.reverse.call(7);
    const r24 = Array.prototype.fill.call(7, "f", { valueOf() { allocJunk(15); return 0; } }, { valueOf() { allocJunk(15); return 1; } });
    const r25 = Array.prototype.copyWithin.call(7, { valueOf() { allocJunk(15); return 1; } }, { valueOf() { allocJunk(15); return 0; } }, { valueOf() { allocJunk(15); return 1; } });
    const r26 = Array.prototype.sort.call(7, (a, b) => { allocJunk(10); return a < b ? -1 : a > b ? 1 : 0; });
    console.log("boxed", r1.join(), r2.join(), r3, r4, r5, r6, r7, r8.join(), r9.join(), r10.join(), r11.join(), r12.join(), r13.join(), r14, r15, r16.length, r17, r18, r19, r20, r21, r22.join(), Number(r23), Number(r24), Number(r25), Number(r26));
  } finally {
    delete Number.prototype.length;
    delete Number.prototype[0];
    delete Number.prototype[1];
    delete Number.prototype[2];
  }
}

// 1b. Non-iterable boxed primitive receiver in Array.from (holds boxed `o`) and throwing custom constructor in Array.of
function testBoxedFromAndSortCompare() {
  Object.defineProperty(Number.prototype, "length", {
    configurable: true,
    get() { allocJunk(20); return 2; }
  });
  Object.defineProperty(Number.prototype, "0", {
    configurable: true,
    get() { allocJunk(20); return { tag: "n0" }; }
  });
  Object.defineProperty(Number.prototype, "1", {
    configurable: true,
    get() { allocJunk(20); return { tag: "n1" }; }
  });
  try {
    const f = Array.from(42, (x, i) => { allocJunk(20); return x.tag + "_" + i; });
    // Also exercise `sort_with_fn` with fresh comparator holding `lb` and `args` across merge passes (> 16 items)
    const big = [];
    for (let i = 0; i < 24; i++) big.push({ k: (i * 11) % 7, id: i });
    const cmp = (a, b) => { allocJunk(25); return a.k - b.k; };
    big.sort(cmp);
    // Also exercise `Array.prototype.sort` on non-simple object where comparator triggers GC and writeback holds `l`
    const likeSort = {
      length: 5,
      get 0() { allocJunk(15); return { k: 4 }; }, set 0(v) { allocJunk(15); this._0 = v; },
      get 1() { allocJunk(15); return { k: 1 }; }, set 1(v) { allocJunk(15); this._1 = v; },
      get 2() { allocJunk(15); return { k: 3 }; }, set 2(v) { allocJunk(15); this._2 = v; },
      get 3() { allocJunk(15); return { k: 2 }; }, set 3(v) { allocJunk(15); this._3 = v; },
      get 4() { allocJunk(15); return { k: 0 }; }, set 4(v) { allocJunk(15); this._4 = v; }
    };
    Array.prototype.sort.call(likeSort, (a, b) => { allocJunk(20); return a.k - b.k; });
    console.log("boxed2", f.join(","), big[0].k, big[23].k, likeSort._0.k, likeSort._4.k);
  } finally {
    delete Number.prototype.length;
    delete Number.prototype[0];
    delete Number.prototype[1];
    delete Number.prototype[2];
  }
}

// 2. pop / shift / reverse hold extracted elements `x` (and `y`) across delete/put/set_len traps
function testPopShiftReverseHolds() {
  function freshProxy(items) {
    const target = items.slice();
    return new Proxy(target, {
      get(t, p, r) {
        if (p === "0" || p === String(t.length - 1)) {
          allocJunk(15);
          return { tag: "fresh_" + p + "_" + t[p] };
        }
        return Reflect.get(t, p, r);
      },
      deleteProperty(t, p) { allocJunk(25); return Reflect.deleteProperty(t, p); },
      set(t, p, v, r) { allocJunk(25); return Reflect.set(t, p, v, r); }
    });
  }
  const popped = Array.prototype.pop.call(freshProxy([10, 20, 30]));
  const shifted = Array.prototype.shift.call(freshProxy([10, 20, 30]));
  const rev = freshProxy(["a", "b", "c", "d"]);
  Array.prototype.reverse.call(rev);
  console.log("psr", popped.tag, shifted.tag, rev[0].tag, rev[3].tag);
}

// 3. Array.of & Array.from hold constructed `o`, iterator `g`, `over_it`, `out`
function testOfFromHolds() {
  function Custom() { return { made: "custom_" + allocJunk(5) }; }
  const ofRes = Array.of.call(Custom, { v: 1 }, { v: 2 }, { v: 3 });

  // Iterator with getter for Symbol.iterator returning a fresh function and fresh iterator
  const src = {};
  Object.defineProperty(src, Symbol.iterator, {
    get() {
      allocJunk(15);
      return function() {
        let i = 0;
        return {
          next() {
            allocJunk(15);
            if (i >= 4) return { done: true };
            return { value: { k: i++ }, done: false };
          }
        };
      };
    }
  });
  const f1 = Array.from.call(Custom, src, (x, i) => { allocJunk(20); return { m: x.k * 10 + i }; });
  const f2 = Array.from(src, (x) => { allocJunk(20); return { q: x.k + 1 }; });
  const like = {
    get length() { allocJunk(15); return 3; },
    get 0() { allocJunk(15); return { v: "a" }; },
    get 1() { allocJunk(15); return { v: "b" }; },
    get 2() { allocJunk(15); return { v: "c" }; }
  };
  const f3 = Array.from.call(Custom, like, (x, i) => { allocJunk(20); return x.v + i; });
  console.log("offrom", ofRes[0].v, ofRes[2].v, ofRes.length, f1[3].m, f1.length, f2.map((e) => e.q).join(), f3[0], f3[2], f3.length);
}

// 4. slice / splice / concat / map / filter / find / findLast / flat / flatMap hold `out` & extracted `x`
function testOutAndElemHolds() {
  // Fresh elements that are deleted from source array inside callback before filter/find returns them!
  const a = [{ id: 0 }, { id: 1 }, { id: 2 }, { id: 3 }, { id: 4 }];
  const filt = a.filter((x, i, arr) => {
    arr[i] = null; // drop reference from `a`
    allocJunk(30);
    return (x.id & 1) === 1;
  });
  const b = [{ id: 10 }, { id: 20 }, { id: 30 }];
  const fnd = b.find((x, i, arr) => {
    arr[i] = null;
    allocJunk(30);
    return x.id === 20;
  });
  const c = [{ id: 100 }, { id: 200 }, { id: 300 }];
  const fndl = c.findLast((x, i, arr) => {
    arr[i] = null;
    allocJunk(30);
    return x.id === 200;
  });
  // map with fresh result array that only `over_fn` holds while callbacks collect
  const mp = [1, 2, 3, 4].map((x) => {
    allocJunk(30);
    return { sq: x * x };
  });
  // reduce holding accumulator in b[0] across collections
  const red = [1, 2, 3, 4].reduce((acc, x) => {
    allocJunk(30);
    return { sum: acc.sum + x };
  }, { sum: 0 });
  // flatMap where mapper creates a fresh nested array and drops everything else
  const fm = [1, 2, 3].flatMap((x) => {
    allocJunk(30);
    return [{ v: x }, { v: x + 10 }];
  });
  // flat on nested fresh arrays returned by getters
  const nested = {
    length: 3,
    get 0() { allocJunk(20); return [{ n: 1 }, [{ n: 2 }]]; },
    get 1() { allocJunk(20); return { n: 3 }; },
    get 2() { allocJunk(20); return [[{ n: 4 }]]; }
  };
  const fl = Array.prototype.flat.call(nested, 2);
  // concat holding output `t` while getters on spreadables collect
  const csrc = {
    length: 2,
    [Symbol.isConcatSpreadable]: true,
    get 0() { allocJunk(20); return { c: "p" }; },
    get 1() { allocJunk(20); return { c: "q" }; }
  };
  const cc = [{ c: "start" }].concat(csrc, { c: "end" });
  // slice & splice holding output `t` while getters collect
  const ssrc = {
    length: 4,
    get 0() { allocJunk(20); return { s: 0 }; },
    get 1() { allocJunk(20); return { s: 1 }; },
    get 2() { allocJunk(20); return { s: 2 }; },
    get 3() { allocJunk(20); return { s: 3 }; }
  };
  const sl = Array.prototype.slice.call(ssrc, 1, 3);
  const spObj = {
    length: 3,
    0: { s: 10 },
    get 1() { allocJunk(20); return { s: 20 }; },
    set 1(v) { allocJunk(10); },
    2: { s: 30 }
  };
  const sp = Array.prototype.splice.call(spObj, 1, 1, { s: 99 });
  console.log("holds", filt.map((e) => e.id).join(), fnd.id, fndl.id, mp.map((e) => e.sq).join(), red.sum, fm.map((e) => e.v).join(), fl.map((e) => e.n).join(), cc.map((e) => e.c).join(), sl.map((e) => e.s).join(), sp[0].s);
}

// 5. sort & toSorted hold `l`, `lb`, `t` (text pairs), comparator `f`, and elements across GC in comparator & toString
function testSortHolds() {
  // Custom comparator allocating heavily and clearing source array
  const arr = [];
  for (let i = 0; i < 30; i++) arr.push({ k: (i * 13) % 11, label: "item_" + i });
  arr.sort((a, b) => {
    allocJunk(20);
    return a.k - b.k;
  });
  // Default sort calling toString() that allocates heavily (exercises `t` pair list hold & `l` hold)
  const objs = [];
  for (let i = 0; i < 20; i++) {
    const idx = (i * 7) % 20;
    objs.push({
      id: idx,
      toString() {
        allocJunk(25);
        return (idx < 10 ? "0" : "") + idx;
      }
    });
  }
  const ts = objs.toSorted();
  // Sort on proxy/getter object where gather_to_sort and writeback both trigger GC
  const proxyArr = new Proxy([5, 2, 8, 1, 4], {
    get(t, p, r) { allocJunk(10); return Reflect.get(t, p, r); },
    set(t, p, v, r) { allocJunk(10); return Reflect.set(t, p, v, r); }
  });
  proxyArr.sort((a, b) => { allocJunk(15); return a - b; });
  console.log("sort", arr[0].k, arr[29].k, arr.length, ts[0].id, ts[19].id, Array.from(proxyArr).join());
}

// 6. join & toLocaleString hold `sep`, `l`, and element `x` across toString / toLocaleString
function testJoinLocaleHolds() {
  const sep = { toString() { allocJunk(20); return "::" + "sep" + "::"; } };
  const items = [];
  for (let i = 0; i < 10; i++) {
    items.push({
      toString() { allocJunk(25); return "s" + i; },
      toLocaleString() { allocJunk(25); return "L" + i; }
    });
  }
  const j = items.join(sep);
  // Fresh element returned by getter for toLocaleString (must hold `x` across field(T_toLocaleString) & call)
  const locObj = {
    length: 3,
    get 0() { allocJunk(20); return { toLocaleString() { allocJunk(25); return "G0"; } }; },
    get 1() { allocJunk(20); return null; },
    get 2() { allocJunk(20); return { toLocaleString() { allocJunk(25); return "G2"; } }; }
  };
  const loc = Array.prototype.toLocaleString.call(locObj);
  console.log("joinloc", j, loc);
}

// 7. toReversed / toSpliced / with holding output `l` across getters
function testCopyHolds() {
  const o = {
    length: 4,
    get 0() { allocJunk(20); return { v: "a" }; },
    get 1() { allocJunk(20); return { v: "b" }; },
    get 2() { allocJunk(20); return { v: "c" }; },
    get 3() { allocJunk(20); return { v: "d" }; }
  };
  const r = Array.prototype.toReversed.call(o);
  const s = Array.prototype.toSpliced.call(o, 1, 2, { v: "X" });
  const w = Array.prototype.with.call(o, 2, { v: "W" });
  console.log("copy", r.map((e) => e.v).join(), s.map((e) => e.v).join(), w.map((e) => e.v).join());
}

testBoxedThis();
testBoxedFromAndSortCompare();
testPopShiftReverseHolds();
testOfFromHolds();
testOutAndElemHolds();
testSortHolds();
testJoinLocaleHolds();
testCopyHolds();
