"use strict";
// Randomized differential fuzz test against Node across many object kinds, prototype chains,
// and property operations (get, set, Reflect.set with different receiver, defineProperty, delete,
// in, setPrototypeOf, array length, freeze/seal/preventExtensions, prototype mutations).
// Deterministic PRNG so Node and Ibex (interpreter & compiled, plain & gc) print identical output.
// Runs 10,000 steps over 25 objects of 13 kinds with polymorphic access sites.

let seed = 0x12345678;
function rng() {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0);
}
function pick(n) { return rng() % n; }

const symA = Symbol("a");
const symB = Symbol("b");
const KEYS = ["a", "b", "c", "0", "1", "2", "10", "length", symA, symB, "x_long_key_name"];

class Cls {
  constructor(v) { this.a = v; }
  m() { return this.a; }
}

function makeObj(kind) {
  switch (kind) {
    case 0: return { a: 1, b: 2 };
    case 1: return Object.create(null);
    case 2: return [10, 20, 30];
    case 3: { const f = function fn(x) { return x + 1; }; f.a = 3; return f; }
    case 4: return new Cls(7);
    case 5: return new Int32Array([4, 5, 6]);
    case 6: return new Error("err");
    case 7: return new Map([[1, 2]]);
    case 8: return new String("abc");
    case 9: return /ab/g;
    case 10: {
      const t = { a: 5, 0: 8 };
      return new Proxy(t, {
        get(tg, k, r) { return Reflect.get(tg, k, r); },
        set(tg, k, v, r) { return Reflect.set(tg, k, v, r); },
        has(tg, k) { return Reflect.has(tg, k); },
        deleteProperty(tg, k) { return Reflect.deleteProperty(tg, k); },
        defineProperty(tg, k, d) { return Reflect.defineProperty(tg, k, d); },
        getOwnPropertyDescriptor(tg, k) { return Reflect.getOwnPropertyDescriptor(tg, k); },
        ownKeys(tg) { return Reflect.ownKeys(tg); }
      });
    }
    case 11: { const o = { a: 1, 0: 2 }; Object.freeze(o); return o; }
    default: { const o = { a: 1, b: 2 }; Object.seal(o); return o; }
  }
}

function hashStr(h, s) {
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619) | 0;
  return h;
}
function keyTag(k) { return typeof k === "symbol" ? "S:" + k.description : "K:" + k; }
function valTag(v) {
  if (v === undefined) return "U";
  if (v === null) return "N";
  const t = typeof v;
  if (t === "number") return Number.isNaN(v) ? "NaN" : Object.is(v, -0) ? "-0" : "D:" + v;
  if (t === "boolean") return v ? "T" : "F";
  if (t === "string") return "R:" + (v.length > 20 ? v.slice(0, 20) : v);
  if (t === "function") return "Fn";
  if (t === "symbol") return "Sy";
  return "O";
}

function snap(objs) {
  let h = 2166136261 | 0;
  for (let i = 0; i < objs.length; i++) {
    const o = objs[i];
    h = Math.imul(h ^ (Object.isExtensible(o) ? 1 : 0), 16777619) | 0;
    if (!ArrayBuffer.isView(o)) {
      h = Math.imul(h ^ (Object.isSealed(o) ? 2 : 0), 16777619) | 0;
      h = Math.imul(h ^ (Object.isFrozen(o) ? 4 : 0), 16777619) | 0;
    }
    const keys = Reflect.ownKeys(o);
    h = Math.imul(h ^ keys.length, 16777619) | 0;
    for (let j = 0; j < keys.length; j++) {
      const k = keys[j];
      h = hashStr(h, keyTag(k));
      // Error.stack is a V8 accessor vs Ibex data property; still verify key order above.
      if (k === "stack") continue;
      const d = Object.getOwnPropertyDescriptor(o, k);
      if (d) {
        const fl = (d.enumerable ? 1 : 0) | (d.configurable ? 2 : 0) | (d.writable ? 4 : 0) | (d.get ? 8 : 0) | (d.set ? 16 : 0);
        h = Math.imul(h ^ fl, 16777619) | 0;
        if (!d.get && !d.set) h = hashStr(h, valTag(d.value));
      }
    }
    // Polymorphic read and `in` across the prototype chain
    for (let j = 0; j < 4; j++) {
      const k = KEYS[j];
      const has = k in o;
      h = Math.imul(h ^ (has ? 11 : 13), 16777619) | 0;
      const v = o[k];
      h = hashStr(h, valTag(v));
    }
  }
  return h >>> 0;
}

const POOL = [];
for (let i = 0; i < 20; i++) POOL.push(makeObj(i % 13));
for (let i = 0; i < 5; i++) {
  const child = Object.create(POOL[i]);
  child.a = i;
  POOL.push(child);
}

let total = 0;
let stepLog = [];
const STEPS = 10000;
for (let step = 0; step < STEPS; step++) {
  const o = POOL[pick(POOL.length)];
  const k = KEYS[pick(KEYS.length)];
  const op = pick(11);
  let res = 0;
  try {
    switch (op) {
      case 0: { // polymorphic read
        const v = o[k];
        res = v === undefined ? 1 : typeof v === "number" ? (v | 0) : 2;
        break;
      }
      case 1: { // polymorphic write
        const v = pick(20) - 5;
        res = Reflect.set(o, k, v) ? 1 : 0;
        break;
      }
      case 2: { // Reflect.set with different receiver
        const recv = POOL[pick(POOL.length)];
        res = Reflect.set(o, k, pick(100), recv) ? 1 : 0;
        break;
      }
      case 3: { // defineProperty with random data descriptor
        const d = {};
        if (pick(2)) d.value = pick(50);
        if (pick(2)) d.writable = !!pick(2);
        if (pick(2)) d.enumerable = !!pick(2);
        if (pick(2)) d.configurable = !!pick(2);
        res = Reflect.defineProperty(o, k, d) ? 1 : 0;
        break;
      }
      case 4: { // defineProperty with accessor
        const val = pick(30);
        const d = { enumerable: !!pick(2), configurable: !!pick(2) };
        if (pick(2)) d.get = function () { return val; };
        if (pick(2)) d.set = function (x) { this._last = x; };
        if (!d.get && !d.set) d.get = function () { return val; };
        res = Reflect.defineProperty(o, k, d) ? 1 : 0;
        break;
      }
      case 5: { // delete
        res = Reflect.deleteProperty(o, k) ? 1 : 0;
        break;
      }
      case 6: { // in
        res = (k in o) ? 1 : 0;
        break;
      }
      case 7: { // setPrototypeOf
        const p = pick(5) === 0 ? null : POOL[pick(POOL.length)];
        res = Reflect.setPrototypeOf(o, p) ? 1 : 0;
        break;
      }
      case 8: { // array length change
        if (Array.isArray(o)) {
          res = Reflect.set(o, "length", pick(6)) ? 1 : 0;
        } else {
          res = Object.keys(o).length;
        }
        break;
      }
      case 9: { // freeze / seal / preventExtensions
        const idx = 10 + pick(POOL.length - 10);
        const target = POOL[idx];
        if (ArrayBuffer.isView(target)) {
          res = Object.isExtensible(target) ? 1 : 0;
          break;
        }
        const m = pick(3);
        if (m === 0) Object.preventExtensions(target);
        else if (m === 1) Object.seal(target);
        else Object.freeze(target);
        res = (Object.isFrozen(target) ? 4 : 0) | (Object.isSealed(target) ? 2 : 0) | (Object.isExtensible(target) ? 1 : 0);
        break;
      }
      case 10: { // mutate a prototype & periodically refresh a pool slot
        const p = Object.getPrototypeOf(o);
        if (p && p !== Object.prototype && p !== Array.prototype && p !== Function.prototype) {
          Reflect.set(p, k, pick(40));
        }
        if (step % 50 === 0) {
          POOL[10 + pick(POOL.length - 10)] = makeObj(pick(13));
        }
        res = 7;
        break;
      }
    }
  } catch (e) {
    res = e instanceof TypeError ? 99 : e instanceof RangeError ? 98 : 97;
  }
  total = (total + Math.imul(res + 17, step + 1)) | 0;
  if (step % 1000 === 999) {
    const h = snap(POOL);
    stepLog.push(step + ":" + h + ":" + (total >>> 0));
  }
}

console.log("fuzz-sum", total >>> 0);
console.log("fuzz-checkpoints", stepLog.join(" "));
