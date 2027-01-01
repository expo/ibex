// Random differential fuzzing of Map and Set against plain pair-list models:
// add, update, delete, clear, grow/shrink/compact, concurrent iterators,
// keys of every kind including -0, NaN, slices, equal strings, BigInts, symbols, objects.

let seed = 0x12345678;
function rng() {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed;
}
function pick(n) { return rng() % n; }

// Build a diverse pool of keys: equal strings from different origins, long slices (>8 chars),
// wide UTF-16 strings and slices, small/large ints, fractions, -0, +0, NaN, BigInts, Symbols, objects.
const bigBase1 = "abcdefghijklmnopqrstuvwxyz0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789";
const bigBase2 = "αβγδεζηθικλμνξοπρστυφχψω_0123456789_ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ";

const objPool = [];
for (let i = 0; i < 20; i++) objPool.push({ id: i, tag: "o" + i });
const symPool = [];
for (let i = 0; i < 12; i++) symPool.push(Symbol("s" + i));
for (let i = 0; i < 4; i++) symPool.push(Symbol.for("reg_" + i));

function makeKey(id) {
  const mode = id % 13;
  const k = (id / 13) | 0;
  switch (mode) {
    case 0: return k; // small int
    case 1: return k * 1000003 - 500000; // larger signed int
    case 2: return k + 0.25; // fraction
    case 3: return (rng() & 1) ? -0 : 0; // -0 vs +0
    case 4: return (rng() & 1) ? NaN : 0 / 0; // NaN
    case 5: return "k" + k; // short string (newly built each call)
    case 6: { // long Latin-1 slice (>8 chars, forces slice views under SLICES=2)
      const off = k % 30;
      const len = 10 + (k % 20);
      return (rng() & 1)
        ? bigBase1.slice(off, off + len)
        : (bigBase1.slice(off, off + 5) + bigBase1.slice(off + 5, off + len));
    }
    case 7: { // long UTF-16 slice (>8 chars)
      const off = k % 20;
      const len = 10 + (k % 15);
      return (rng() & 1)
        ? bigBase2.slice(off, off + len)
        : (bigBase2.slice(off, off + 4) + bigBase2.slice(off + 4, off + len));
    }
    case 8: { // BigInt (fresh object each time)
      const base = (BigInt(k + 1) << 70n) + BigInt(k * 997 + 1);
      const neg = (k & 1) ? -base : base;
      return (rng() & 1) ? neg : BigInt(String(neg));
    }
    case 9: return k === 0 ? 0n : (BigInt(k) * 100000000000000000003n - BigInt(k));
    case 10: return symPool[k % symPool.length];
    case 11: return objPool[k % objPool.length];
    default: return k === 0 ? null : k === 1 ? undefined : k === 2 ? true : k === 3 ? false : "";
  }
}

function sameValueZero(a, b) {
  if (a === b) return true;
  return a !== a && b !== b;
}

// Reference model for Map backed by an array of live/tombstone entries, plus live iterators.
class RefMap {
  constructor() {
    this.entries = []; // { key, val, dead }
    this.live = 0;
  }
  find(k) {
    for (let i = 0; i < this.entries.length; i++) {
      if (!this.entries[i].dead && sameValueZero(this.entries[i].key, k)) return i;
    }
    return -1;
  }
  get(k) {
    const i = this.find(k);
    return i < 0 ? undefined : this.entries[i].val;
  }
  has(k) { return this.find(k) >= 0; }
  set(k, v) {
    if (k === 0) k = 0;
    const i = this.find(k);
    if (i >= 0) this.entries[i].val = v;
    else { this.entries.push({ key: k, val: v, dead: false }); this.live++; }
  }
  delete(k) {
    const i = this.find(k);
    if (i < 0) return false;
    this.entries[i].dead = true;
    this.live--;
    return true;
  }
  clear() {
    for (let i = 0; i < this.entries.length; i++) this.entries[i].dead = true;
    this.live = 0;
  }
  iter(kind) {
    return { map: this, pos: 0, done: false, kind };
  }
}

function refNext(it) {
  if (it.done) return { value: undefined, done: true };
  const ents = it.map.entries;
  while (it.pos < ents.length && ents[it.pos].dead) it.pos++;
  if (it.pos >= ents.length) {
    it.done = true;
    return { value: undefined, done: true };
  }
  const e = ents[it.pos++];
  const value = it.kind === 0 ? e.key : it.kind === 1 ? e.val : [e.key, e.val];
  return { value, done: false };
}

function valEq(a, b) {
  if (Object.is(a, b)) return true;
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && Object.is(a[0], b[0]) && Object.is(a[1], b[1]);
  }
  return false;
}

const KEY_SPACE = 160;
const m = new Map();
const rm = new RefMap();
const s = new Set();
const rs = new RefMap();
const mIters = [];
const sIters = [];

let diffs = 0;
let checksum = 0;

function check(label, got, want) {
  if (!valEq(got, want)) {
    if (diffs < 10) console.log("DIFF", label, String(got), "!==", String(want));
    diffs++;
  }
}

const STEPS = 18000;
for (let step = 0; step < STEPS; step++) {
  const op = pick(100);
  const id = pick(KEY_SPACE);
  const k = makeKey(id);
  const v = (step * 7 + id) & 0xffff;

  if (op < 36) {
    m.set(k, v); rm.set(k, v);
    s.add(k); rs.set(k, k === 0 ? 0 : k);
    checksum = (checksum + m.size + s.size) | 0;
  } else if (op < 56) {
    const gm = m.get(k), grm = rm.get(k);
    check("m.get@" + step, gm, grm);
    const hm = m.has(k), hrm = rm.has(k);
    check("m.has@" + step, hm, hrm);
    const hs = s.has(k), hrs = rs.has(k);
    check("s.has@" + step, hs, hrs);
    checksum = (checksum + (hm ? 3 : 1) + (hs ? 5 : 2) + (gm | 0)) | 0;
  } else if (op < 78) {
    const dm = m.delete(k), drm = rm.delete(k);
    check("m.del@" + step, dm, drm);
    const ds = s.delete(k), drs = rs.delete(k);
    check("s.del@" + step, ds, drs);
    checksum = (checksum + (dm ? 11 : 0) + (ds ? 13 : 0)) | 0;
  } else if (op < 84) {
    const kind = pick(3);
    if (mIters.length < 6) {
      const mi = kind === 0 ? m.keys() : kind === 1 ? m.values() : m.entries();
      mIters.push([mi, rm.iter(kind)]);
    }
    if (sIters.length < 6) {
      const si = kind === 0 ? s.keys() : kind === 1 ? s.values() : s.entries();
      sIters.push([si, rs.iter(kind === 2 ? 2 : 0)]);
    }
  } else if (op < 98) {
    if (mIters.length > 0) {
      const idx = pick(mIters.length);
      const [mi, ri] = mIters[idx];
      const a = mi.next(), b = refNext(ri);
      check("mit.done@" + step, a.done, b.done);
      check("mit.val@" + step, a.value, b.value);
      checksum = (checksum + (a.done ? 1 : 7)) | 0;
      if (a.done) mIters.splice(idx, 1);
    }
    if (sIters.length > 0) {
      const idx = pick(sIters.length);
      const [si, ri] = sIters[idx];
      const a = si.next(), b = refNext(ri);
      check("sit.done@" + step, a.done, b.done);
      check("sit.val@" + step, a.value, b.value);
      checksum = (checksum + (a.done ? 2 : 9)) | 0;
      if (a.done) sIters.splice(idx, 1);
    }
  } else {
    // Periodic clear while iterators are live and across growth boundaries
    m.clear(); rm.clear();
    s.clear(); rs.clear();
    check("m.clear.size@" + step, m.size, 0);
    check("s.clear.size@" + step, s.size, 0);
  }

  if ((step & 255) === 0) {
    check("m.size@" + step, m.size, rm.live);
    check("s.size@" + step, s.size, rs.live);
  }
}

// Drain remaining iterators and verify full order against reference
for (const [mi, ri] of mIters) {
  while (true) {
    const a = mi.next(), b = refNext(ri);
    check("drain.m.done", a.done, b.done);
    check("drain.m.val", a.value, b.value);
    if (a.done) break;
  }
}
for (const [si, ri] of sIters) {
  while (true) {
    const a = si.next(), b = refNext(ri);
    check("drain.s.done", a.done, b.done);
    check("drain.s.val", a.value, b.value);
    if (a.done) break;
  }
}

// Verify forEach order matches reference
const mSeen = [];
m.forEach((v, k) => mSeen.push([k, v]));
const rmRef = rm.entries.filter(e => !e.dead).map(e => [e.key, e.val]);
check("final.m.len", mSeen.length, rmRef.length);
for (let i = 0; i < Math.min(mSeen.length, rmRef.length); i++) {
  check("final.m." + i, mSeen[i], rmRef[i]);
}

const sSeen = [];
s.forEach((v, k) => { check("set.fe.kv", v, k); sSeen.push(v); });
const rsRef = rs.entries.filter(e => !e.dead).map(e => e.key);
check("final.s.len", sSeen.length, rsRef.length);
for (let i = 0; i < Math.min(sSeen.length, rsRef.length); i++) {
  check("final.s." + i, sSeen[i], rsRef[i]);
}

console.log("fuzz_done", diffs, checksum, m.size, s.size);
