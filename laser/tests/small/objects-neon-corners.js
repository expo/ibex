// Tests for known C bugs that must be fixed, plus tricky object/array/private/prototype/GC corners.

// 1. Known C bug 1: sparse array on compiled program list:
//    const a = [1]; a[5000000] = 2; and a.length = 5000001 must NOT show phantom keys
function testSparseCompiled() {
  const a = [1];
  a[5000000] = 2;
  console.log("sparse1", a.length, Object.keys(a).join(","), a[0], a[1], a[2], a[3], a[5000000]);

  const b = [10, 20];
  b.push(30); // grows capacity beyond length
  b.length = 5000001;
  console.log("sparse2", b.length, Object.keys(b).join(","), b[0], b[1], b[2], b[3], b[4], b[5000000]);

  const c = [1];
  c.push(2);
  c.length = 1;
  c[5000000] = 99;
  console.log("sparse3", c.length, Object.keys(c).join(","), c[0], c[1], c[5000000]);

  // Shrink sparse back down and grow again
  c.length = 2;
  console.log("sparse4", c.length, Object.keys(c).join(","), 5000000 in c);
  c[5000000] = 77;
  c[5000001] = 88;
  c.length = 5000001;
  console.log("sparse5", c.length, Object.keys(c).join(","), c[5000000], 5000001 in c);
}
testSparseCompiled();

// 2. Known C bug 2: l.length = 0 with a non-configurable element must stop at index + 1 and fail/throw
function testLengthNonConfig() {
  "use strict";
  const l = [10, 20, 30, 40];
  Object.defineProperty(l, 2, { value: 300, configurable: false, writable: true, enumerable: true });
  let threw = false;
  try {
    l.length = 0;
  } catch (e) {
    threw = e instanceof TypeError;
  }
  console.log("len-noncfg1", threw, l.length, l[0], l[1], l[2], 3 in l);

  // Reflect.set with length
  const l2 = [1, 2, 3, 4];
  Object.defineProperty(l2, 1, { value: 22, configurable: false });
  const ok = Reflect.set(l2, "length", 0);
  console.log("len-noncfg2", ok, l2.length, l2[0], l2[1], 2 in l2);

  // Sparse non-configurable element
  const l3 = [1];
  l3[2000000] = 5;
  Object.defineProperty(l3, 2000000, { configurable: false });
  const ok3 = Reflect.set(l3, "length", 10);
  console.log("len-noncfg3", ok3, l3.length, l3[2000000]);

  // Sealed array with trailing holes can shrink down to last present element + 1
  const l4 = [1, 2, , , ];
  Object.seal(l4);
  const ok4a = Reflect.set(l4, "length", 2);
  const ok4b = Reflect.set(l4, "length", 1);
  console.log("len-sealed", ok4a, ok4b, l4.length, l4[0], l4[1]);

  // defineProperty on length with writable: false AND shortening past non-configurable
  const l5 = [1, 2, 3];
  Object.defineProperty(l5, 1, { configurable: false });
  const ok5 = Reflect.defineProperty(l5, "length", { value: 0, writable: false });
  console.log("len-def-ro", ok5, l5.length, Object.getOwnPropertyDescriptor(l5, "length").writable);
}
testLengthNonConfig();

// 3. Known C bug 3: private name whose text is NOT Latin-1 (UTF-16)
function testUnicodePrivate() {
  class Box {
    #π = 314;
    #αβ = 42;
    #日本語() { return this.#π + this.#αβ; }
    get #λ() { return this.#π * 2; }
    set #λ(v) { this.#π = v; }
    read() { return [this.#π, this.#αβ, this.#日本語(), this.#λ]; }
    write(v) { this.#λ = v; }
    has(o) { return [#π in o, #αβ in o, #日本語 in o, #λ in o]; }
  }
  const b = new Box();
  console.log("priv-uni1", b.read().join(","), b.has(b).join(","), b.has({}).join(","));
  b.write(100);
  console.log("priv-uni2", b.read().join(","));
  console.log("priv-uni-keys", Object.keys(b).length, Object.getOwnPropertyNames(b).length, Reflect.ownKeys(b).length);
  Object.freeze(b);
  console.log("priv-uni-frozen", Object.isFrozen(b), b.read().join(","));
  b.write(200); // private field on frozen object is still writable!
  console.log("priv-uni-after", b.read().join(","));
  const p = new Proxy(b, {
    getOwnPropertyDescriptor() { throw new Error("trap must not run for private"); },
    ownKeys() { return []; }
  });
  // Private field on Proxy target is not accessible via Proxy unless initialized on Proxy
  console.log("priv-uni-proxy-has", b.has(p).join(","));

  // Private field initialized on a Proxy (via base class returning proxy)
  class Base { constructor(x) { return x; } }
  class Sub extends Base {
    #π = 777;
    static getVal(o) { return o.#π; }
    static setVal(o, v) { o.#π = v; }
  }
  const target = { a: 1 };
  const pr = new Proxy(target, {
    ownKeys() { return ["a"]; }
  });
  const s = new Sub(pr);
  console.log("priv-uni-on-proxy", Sub.getVal(s), Reflect.ownKeys(s).join(","));
  Sub.setVal(s, 888);
  console.log("priv-uni-on-proxy2", Sub.getVal(s));
}
testUnicodePrivate();

// 4. Reflect.set with different receiver (`this` != target)
function testRecv() {
  const proto = {};
  let setterThis = null, setterVal = null;
  Object.defineProperty(proto, "acc", {
    get() { return this.x * 10; },
    set(v) { setterThis = this; setterVal = v; }
  });
  Object.defineProperty(proto, "ro", { value: 5, writable: false });
  proto.rw = 9;

  const target = Object.create(proto);
  target.own = 1;
  const recv = { x: 7 };

  const r1 = Reflect.set(target, "acc", 55, recv);
  console.log("recv-acc", r1, setterThis === recv, setterVal, Reflect.get(target, "acc", recv));

  const r2 = Reflect.set(target, "ro", 99, recv);
  console.log("recv-ro", r2, "ro" in recv);

  const r3 = Reflect.set(target, "rw", 42, recv);
  console.log("recv-rw", r3, recv.rw, target.rw);

  const r4 = Reflect.set(target, "own", 123, recv);
  console.log("recv-own", r4, recv.own, target.own);

  // recv has non-writable own property
  Object.defineProperty(recv, "locked", { value: 1, writable: false });
  const r5 = Reflect.set(target, "locked", 2, recv);
  console.log("recv-locked", r5, recv.locked);

  // recv is not extensible
  Object.preventExtensions(recv);
  const r6 = Reflect.set(target, "brandNew", 3, recv);
  console.log("recv-noext", r6, "brandNew" in recv);

  // recv is a primitive
  const r7 = Reflect.set(target, "own", 1, 42);
  console.log("recv-prim", r7);
}
testRecv();

// 5. TypedArray odd numeric keys & property rules
function testTypedArrayKeys() {
  const ta = new Int32Array([10, 20, 30]);
  ta.foo = "bar";
  console.log("ta1", ta[0], ta["1"], ta["-0"], ta["1.5"], ta["3"], ta["-1"], ta["Infinity"], ta["NaN"], ta.foo);
  console.log("ta-in", 0 in ta, "1" in ta, "-0" in ta, "1.5" in ta, 3 in ta, "-1" in ta, "foo" in ta);
  console.log("ta-def",
    Reflect.defineProperty(ta, "-0", { value: 1 }),
    Reflect.defineProperty(ta, "1.5", { value: 1 }),
    Reflect.defineProperty(ta, 3, { value: 1 }),
    Reflect.defineProperty(ta, 1, { value: 99, writable: true, enumerable: true, configurable: true }),
    Reflect.defineProperty(ta, 1, { value: 99, configurable: false }),
    Reflect.defineProperty(ta, 1, { value: 99, writable: false }),
    Reflect.defineProperty(ta, 1, { value: 99, enumerable: false }),
    ta[1]
  );
  console.log("ta-del", Reflect.deleteProperty(ta, 0), Reflect.deleteProperty(ta, 5), Reflect.deleteProperty(ta, "foo"), "foo" in ta);

  // Float16Array & BigInt64Array & Uint8ClampedArray
  const f16 = new Float16Array([0, 1.5, -0, NaN, 65504, 100000]);
  console.log("ta-f16", f16[0], f16[1], Object.is(f16[2], -0), Number.isNaN(f16[3]), f16[4], f16[5]);
  const b64 = new BigInt64Array([0n, -1n, 9007199254740993n]);
  b64[1] = -9007199254740993n;
  console.log("ta-b64", b64[0].toString(), b64[1].toString(), b64[2].toString());
  const cl = new Uint8ClampedArray(5);
  cl[0] = -5; cl[1] = 0.5; cl[2] = 1.5; cl[3] = 2.5; cl[4] = 300;
  console.log("ta-cl", cl[0], cl[1], cl[2], cl[3], cl[4]);

  // Empty TypedArray CAN be frozen; non-empty throws TypeError
  const emptyTa = new Uint8Array(0);
  Object.freeze(emptyTa);
  console.log("ta-freeze-empty", Object.isFrozen(emptyTa));
  let fThrew = false;
  try { Object.freeze(new Uint8Array(1)); } catch (e) { fThrew = e instanceof TypeError; }
  console.log("ta-freeze-nonempty", fThrew);
}
testTypedArrayKeys();

// 6. GC holding stress: every path that calls JS (getters, setters, ToNumber, ToBigInt, proxy traps, Error.stack)
function testGCHolding() {
  "use strict";
  // 6a. Array length coercion via valueOf running allocations (triggers GC in gc mode!)
  const arr = [1, 2, 3, 4, 5];
  let garbage = [];
  const lenObj = {
    valueOf() {
      for (let i = 0; i < 200; i++) garbage.push({ a: i, b: "str" + i });
      garbage = [];
      return 2;
    }
  };
  arr.length = lenObj;
  console.log("gc-arr-len", arr.length, arr[0], arr[1], 2 in arr);

  // 6b. TypedArray element write via valueOf triggering GC
  const ta = new Int32Array(4);
  ta[2] = {
    valueOf() {
      for (let i = 0; i < 200; i++) garbage.push([i, i + 1]);
      garbage = [];
      return 12345;
    }
  };
  const bta = new BigInt64Array(2);
  bta[1] = {
    valueOf() {
      for (let i = 0; i < 200; i++) garbage.push({ k: "v" + i });
      garbage = [];
      return 9876543210123n;
    }
  };
  console.log("gc-ta-put", ta[2], bta[1].toString());

  // 6c. TypedArray defineProperty via valueOf triggering GC
  Object.defineProperty(ta, 3, {
    value: {
      valueOf() {
        for (let i = 0; i < 200; i++) garbage.push("x".repeat(20));
        garbage = [];
        return 54321;
      }
    },
    writable: true, enumerable: true, configurable: true
  });
  console.log("gc-ta-def", ta[3]);

  // 6d. Error.stack getter on custom name/message during define/freeze/delete/put
  const err = new Error("boom");
  Object.defineProperty(err, "name", {
    get() {
      for (let i = 0; i < 200; i++) garbage.push({ e: i });
      garbage = [];
      return "CustomErr";
    }
  });
  Object.defineProperty(err, "stack", { enumerable: true });
  console.log("gc-err-def", err.stack.startsWith("CustomErr: boom"), Object.getOwnPropertyDescriptor(err, "stack").enumerable);

  const err2 = new Error("boom2");
  Object.defineProperty(err2, "name", {
    get() {
      for (let i = 0; i < 200; i++) garbage.push({ e: i });
      garbage = [];
      return "FrozenErr";
    }
  });
  Object.freeze(err2);
  console.log("gc-err-freeze", Object.isFrozen(err2), err2.stack.startsWith("FrozenErr: boom2"));

  // 6e. Proxy freeze/seal/isFrozen/isSealed where traps allocate heavily and return fresh string keys
  const pt = {};
  for (let i = 0; i < 20; i++) pt["k" + i] = i;
  const pp = new Proxy(pt, {
    ownKeys(t) {
      for (let i = 0; i < 100; i++) garbage.push("fresh_" + i);
      garbage = [];
      return Reflect.ownKeys(t).map(k => "" + k);
    },
    getOwnPropertyDescriptor(t, k) {
      for (let i = 0; i < 50; i++) garbage.push({ k, i });
      garbage = [];
      return Reflect.getOwnPropertyDescriptor(t, k);
    },
    defineProperty(t, k, d) {
      for (let i = 0; i < 50; i++) garbage.push({ k, d });
      garbage = [];
      return Reflect.defineProperty(t, k, d);
    },
    preventExtensions(t) {
      for (let i = 0; i < 50; i++) garbage.push([1, 2, 3]);
      garbage = [];
      return Reflect.preventExtensions(t);
    },
    isExtensible(t) {
      for (let i = 0; i < 50; i++) garbage.push([4, 5, 6]);
      garbage = [];
      return Reflect.isExtensible(t);
    }
  });
  Object.freeze(pp);
  console.log("gc-proxy-freeze", Object.isFrozen(pp), Object.isSealed(pp), Object.isExtensible(pp), pp.k19);

  // 6f. put_key with Reflect.set onto Proxy receiver whose ownKeys/getOwnPropertyDescriptor/defineProperty collect
  const recvTarget = { z: 1 };
  const recvProxy = new Proxy(recvTarget, {
    getOwnPropertyDescriptor(t, k) {
      for (let i = 0; i < 100; i++) garbage.push({ g: i });
      garbage = [];
      return Reflect.getOwnPropertyDescriptor(t, k);
    },
    defineProperty(t, k, d) {
      for (let i = 0; i < 100; i++) garbage.push({ d: i });
      garbage = [];
      return Reflect.defineProperty(t, k, d);
    }
  });
  const baseObj = { z: 2, y: 3 };
  const freshVal = { payload: "alive" };
  const freshKey = "dyn_" + ("key" + 123456789);
  Reflect.set(baseObj, "z", freshVal, recvProxy);
  Reflect.set(baseObj, freshKey, freshVal, recvProxy);
  console.log("gc-recv-proxy", recvTarget.z.payload, recvTarget[freshKey].payload);

  // 6g. put_c refusal path after setter/proxy collects
  const roProxy = new Proxy({}, {
    set() {
      for (let i = 0; i < 100; i++) garbage.push("alloc_" + i);
      garbage = [];
      return false;
    }
  });
  let pThrew = false;
  try {
    "use strict";
    roProxy["k_" + "long_key_name_" + 99] = { v: 1 };
  } catch (e) {
    pThrew = e instanceof TypeError;
  }
  console.log("gc-put-refused", pThrew);

  // 6h. define_or_throw failure after proxy trap collects
  const badDef = new Proxy({}, {
    defineProperty() {
      for (let i = 0; i < 100; i++) garbage.push("d_" + i);
      garbage = [];
      return false;
    }
  });
  let dThrew = false;
  try {
    Object.defineProperty(badDef, "prop_" + "not_interned_" + 77, { value: { live: 1 } });
  } catch (e) {
    dThrew = e instanceof TypeError;
  }
  console.log("gc-def-refused", dThrew);
}
testGCHolding();

// 7. Iterators with own properties / prototype changes
function testIterExtras() {
  const m = new Map([[1, "a"], [2, "b"]]);
  const it = m.entries();
  it.tag = "map-it";
  console.log("it-map", it.tag, Object.keys(it).join(","), it.next().value.join(":"));
  const a = [10, 20];
  const ait = a.values();
  ait.custom = 42;
  Object.setPrototypeOf(ait, { extraProto: 99 });
  console.log("it-arr", ait.custom, ait.extraProto, Object.getPrototypeOf(ait).extraProto);
}
testIterExtras();
