// Seeded differential fuzzer comparing tens of thousands of random array operations against Node.
// Tests: small ints, floats, strings, objects, holes, mixed, frozen, sealed, extra named props,
// getters in the middle, array-likes, proxies, Array subclasses, and callbacks that mutate the list.

let seed = 0x12345678;
function rnd() {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed;
}
function rndInt(n) { return rnd() % n; }

const POOL_VALS = [
  0, -0, 1, -1, 2, 7, 10, 42, -5, 1.5, -0.25, NaN, Infinity, -Infinity,
  "", "a", "b", "10", "2", "a\u2603", "hello_world_long_view_source".slice(2, 18),
  true, false, null, undefined, 0n, 3n, -7n,
  { k: 1 }, { k: 2 }, [1, 2], [3, [4]]
];

const POOL_IDX = [
  undefined, 0, 1, 2, 3, -1, -2, -5, 10, 1.7, -1.7, NaN, Infinity, -Infinity, "-0", "2", null, true, false
];

function pickVal() { return POOL_VALS[rndInt(POOL_VALS.length)]; }
function pickIdx() { return POOL_IDX[rndInt(POOL_IDX.length)]; }

// Simple deterministic hash of values and object state for comparing against Node.
let hash = 2166136261;
function mix(x) {
  hash ^= x >>> 0;
  hash = Math.imul(hash, 16777619) >>> 0;
}
function mixStr(s) {
  mix(s.length);
  for (let i = 0; i < s.length; i++) mix(s.charCodeAt(i));
}
function mixVal(v, depth) {
  if (depth > 3) { mix(999); return; }
  const t = typeof v;
  if (t === "number") {
    mix(1);
    if (v !== v) mix(0xdead);
    else if (Object.is(v, -0)) mix(0xbeef);
    else if (v === Infinity) mix(0x1111);
    else if (v === -Infinity) mix(0x2222);
    else mixStr(String(v));
  } else if (t === "string") {
    mix(2); mixStr(v);
  } else if (t === "boolean") {
    mix(v ? 3 : 4);
  } else if (v === null) {
    mix(5);
  } else if (v === undefined) {
    mix(6);
  } else if (t === "bigint") {
    mix(7); mixStr(v.toString());
  } else if (Array.isArray(v)) {
    mix(8);
    const n = Math.min(v.length, 32);
    mix(v.length);
    for (let i = 0; i < n; i++) {
      if (i in v) { mix(1); mixVal(v[i], depth + 1); }
      else mix(0);
    }
  } else if (t === "object") {
    mix(9);
    const ks = Object.keys(v);
    mix(ks.length);
    for (let i = 0; i < Math.min(ks.length, 12); i++) {
      mixStr(ks[i]);
      mixVal(v[ks[i]], depth + 1);
    }
  } else {
    mix(10);
  }
}

function snap(o) {
  try {
    const len = o.length;
    mixVal(len, 0);
    const n = typeof len === "number" && len > 0 ? Math.min(len, 24) : 0;
    for (let i = 0; i < n; i++) {
      if (i in o) { mix(11); mixVal(o[i], 0); }
      else mix(12);
    }
    const ks = Object.keys(o);
    mix(ks.length);
    for (let i = 0; i < Math.min(ks.length, 24); i++) mixStr(ks[i]);
  } catch (e) {
    mix(0xeee);
    mixStr(e && e.name ? e.name : "err");
  }
}

class SubArr extends Array {}

function makeTarget(kind) {
  const n = rndInt(9);
  if (kind === 0) { // small ints
    const a = [];
    for (let i = 0; i < n; i++) a.push(rndInt(10) - 3);
    return a;
  }
  if (kind === 1) { // floats
    const a = [];
    for (let i = 0; i < n; i++) a.push((rndInt(20) - 10) * 0.5);
    return a;
  }
  if (kind === 2) { // strings (including views)
    const base = "abcdefghijklmnopqrstuvwxyz0123456789";
    const a = [];
    for (let i = 0; i < n; i++) {
      const s = rndInt(15);
      a.push(base.slice(s, s + 10 + rndInt(8)));
    }
    return a;
  }
  if (kind === 3) { // objects
    const a = [];
    for (let i = 0; i < n; i++) a.push({ id: i, k: rndInt(5) });
    return a;
  }
  if (kind === 4) { // sparse with holes
    const a = new Array(n + 2);
    for (let i = 0; i < n + 2; i++) if (rndInt(2) === 0) a[i] = pickVal();
    return a;
  }
  if (kind === 5) { // mixed
    const a = [];
    for (let i = 0; i < n; i++) a.push(pickVal());
    return a;
  }
  if (kind === 6) { // frozen
    const a = [];
    for (let i = 0; i < n; i++) a.push(pickVal());
    return Object.freeze(a);
  }
  if (kind === 7) { // sealed
    const a = [];
    for (let i = 0; i < n; i++) a.push(pickVal());
    return Object.seal(a);
  }
  if (kind === 8) { // extra named properties
    const a = [];
    for (let i = 0; i < n; i++) a.push(rndInt(8));
    a.extra = "yes";
    a.count = n;
    return a;
  }
  if (kind === 9) { // getter in the middle
    const a = [1, 2, 3, 4, 5];
    let reads = 0;
    Object.defineProperty(a, "2", {
      configurable: true,
      enumerable: true,
      get() { reads++; return reads * 10; }
    });
    return a;
  }
  if (kind === 10) { // plain array-like object
    const o = { length: n };
    for (let i = 0; i < n; i++) if (rndInt(3) !== 0) o[i] = pickVal();
    return o;
  }
  if (kind === 11) { // proxy around array
    const a = [];
    for (let i = 0; i < n; i++) a.push(rndInt(7));
    return new Proxy(a, {
      get(t, p, r) { return Reflect.get(t, p, r); },
      set(t, p, v, r) { return Reflect.set(t, p, v, r); },
      has(t, p) { return Reflect.has(t, p); },
      deleteProperty(t, p) { return Reflect.deleteProperty(t, p); }
    });
  }
  // kind === 12: Array subclass
  const a = new SubArr();
  for (let i = 0; i < n; i++) a.push(rndInt(9));
  return a;
}

const STEPS = 15000;
let okCount = 0;
let errCount = 0;
const checkpoints = [];

for (let step = 0; step < STEPS; step++) {
  const kind = step % 13;
  const o = makeTarget(kind);
  const op = rndInt(28);
  let res;
  try {
    switch (op) {
      case 0: res = Array.prototype.push.call(o, pickVal()); break;
      case 1: res = Array.prototype.push.call(o, pickVal(), pickVal()); break;
      case 2: res = Array.prototype.pop.call(o); break;
      case 3: res = Array.prototype.shift.call(o); break;
      case 4: res = Array.prototype.unshift.call(o, pickVal(), pickVal()); break;
      case 5: res = Array.prototype.slice.call(o, pickIdx(), pickIdx()); break;
      case 6: res = Array.prototype.splice.call(o, pickIdx(), rndInt(4), pickVal()); break;
      case 7: res = Array.prototype.splice.call(o, pickIdx()); break;
      case 8: res = Array.prototype.concat.call(o, [1, 2], pickVal()); break;
      case 9: res = Array.prototype.reverse.call(o); break;
      case 10: res = Array.prototype.fill.call(o, pickVal(), pickIdx(), pickIdx()); break;
      case 11: res = Array.prototype.copyWithin.call(o, pickIdx(), pickIdx(), pickIdx()); break;
      case 12: res = Array.prototype.indexOf.call(o, pickVal(), pickIdx()); break;
      case 13: res = Array.prototype.lastIndexOf.call(o, pickVal(), pickIdx()); break;
      case 14: res = Array.prototype.includes.call(o, pickVal(), pickIdx()); break;
      case 15: res = Array.prototype.at.call(o, pickIdx()); break;
      case 16: {
        let s = 0;
        Array.prototype.forEach.call(o, (v, i) => { s += i; if (typeof v === "number" && v === v) s += v | 0; });
        res = s;
        break;
      }
      case 17: res = Array.prototype.map.call(o, (v, i, arr) => {
        if (i === 0 && rndInt(4) === 0 && !Object.isFrozen(arr)) try { arr.push(99); } catch (_) {}
        return typeof v === "number" ? v + i : String(v);
      }); break;
      case 18: res = Array.prototype.filter.call(o, (v, i, arr) => {
        if (i === 1 && rndInt(4) === 0 && !Object.isFrozen(arr)) try { delete arr[2]; } catch (_) {}
        return Boolean(v) && (i & 1) === 0;
      }); break;
      case 19: res = Array.prototype.some.call(o, (v) => v === 2 || v === "a"); break;
      case 20: res = Array.prototype.every.call(o, (v) => v !== null); break;
      case 21: res = Array.prototype.find.call(o, (v, i) => i === 2 || v === 1); break;
      case 22: res = Array.prototype.findIndex.call(o, (v) => v === 1 || v === "b"); break;
      case 23: res = Array.prototype.findLast.call(o, (v) => typeof v === "number" && v > 0); break;
      case 24: res = Array.prototype.findLastIndex.call(o, (v) => v === undefined); break;
      case 25: res = Array.prototype.reduce.call(o, (a, b, i) => String(a) + ":" + i + "=" + typeof b, "init"); break;
      case 26: res = Array.prototype.reduceRight.call(o, (a, b, i) => String(a) + ":" + i + "=" + typeof b, "init"); break;
      case 27: {
        const sub = rndInt(7);
        if (sub === 0) res = Array.prototype.flat.call(o, rndInt(3));
        else if (sub === 1) res = Array.prototype.flatMap.call(o, (v) => [v, 0]);
        else if (sub === 2) res = Array.prototype.sort.call(o);
        else if (sub === 3) res = Array.prototype.toSorted.call(o, (a, b) => {
          const sa = String(a), sb = String(b);
          return sa < sb ? -1 : sa > sb ? 1 : 0;
        });
        else if (sub === 4) res = Array.prototype.toReversed.call(o);
        else if (sub === 5) res = Array.prototype.toSpliced.call(o, pickIdx(), rndInt(3), pickVal());
        else if (sub === 6) {
          const w = rndInt(3);
          if (w === 0) res = Array.prototype.with.call(o, pickIdx(), pickVal());
          else if (w === 1) res = Array.prototype.join.call(o, rndInt(2) ? "," : "|");
          else res = Array.from(o);
        }
        break;
      }
    }
    okCount++;
    mix(0x55);
    mixVal(res, 0);
  } catch (e) {
    errCount++;
    mix(0xaa);
    mixStr(e && e.name ? e.name : "err");
  }
  snap(o);
  if ((step + 1) % 3000 === 0) checkpoints.push((step + 1) + ":" + hash);
}

console.log("fuzz", STEPS, okCount, errCount, hash, checkpoints.join(" "));
