// Targeted GC-holding tests for every explicit `with m.hold(...)` site in mine/s/objects.lsr
// and every C door KEEP in mine/vm/object_doors.c.
// Each test creates a fresh heap-allocated object whose ONLY live reference is the local variable
// inside objects.lsr across a JS callback that allocates heavily (triggering GC in gc mode).
// If the corresponding `hold` is removed, the object is collected and overwritten with 0xDD.
"use strict";

function churn(n) {
  let a = [];
  for (let i = 0; i < (n || 120); i++) {
    a.push({ k: "junk_" + i, v: [i, i + 1, i + 2], s: "abcdefghij".slice(1) + i });
  }
  return a.length;
}

// 1. store_prop (K_TA element via Object.defineProperty): holds `r` across ask_number / s_to_big.
//    The TypedArray is returned by a getter/factory with no outer variable holding it during defineProperty!
function testHoldStorePropTA() {
  const mk = () => new Int32Array(4);
  const res = Reflect.defineProperty(mk(), 2, {
    value: { valueOf() { churn(150); return 4242; } },
    writable: true, enumerable: true, configurable: true
  });
  const mkBig = () => new BigInt64Array(4);
  const resBig = Reflect.defineProperty(mkBig(), 1, {
    value: { valueOf() { churn(150); return 999999999999n; } },
    writable: true, enumerable: true, configurable: true
  });
  // Also test on a TypedArray that stays referenced via a proxy target only temporarily
  let holder = new Int32Array(3);
  const target = holder;
  const val = { valueOf() { holder = null; churn(200); return 777; } };
  Object.defineProperty(target, 1, { value: val, writable: true, enumerable: true, configurable: true });
  console.log("hold-store-ta", res, resBig, target[1]);
}
testHoldStorePropTA();

// 2. overwrite_prop (array.length = obj): holds `r` across as_len (calls valueOf twice).
function testHoldOverwriteArrLen() {
  let ref = [10, 20, 30, 40, 50];
  let calls = 0;
  const lenObj = {
    valueOf() {
      calls++;
      ref = null; // drop outer reference before second coercion / length write
      churn(200);
      return 3;
    }
  };
  const a = ref;
  a.length = lenObj;
  console.log("hold-overwrite-len", calls, a.length, a[0], a[2], 3 in a);
}
testHoldOverwriteArrLen();

// 3. set_array_length (Object.defineProperty(arr, 'length', { value: obj })): holds `r` across as_len.
function testHoldDefineArrLen() {
  let ref = [1, 2, 3, 4, 5, 6];
  const a = ref;
  const desc = {
    value: {
      valueOf() {
        ref = null;
        churn(200);
        return 2;
      }
    },
    writable: false
  };
  Object.defineProperty(a, "length", desc);
  console.log("hold-def-len", a.length, a[0], a[1], 2 in a, Object.getOwnPropertyDescriptor(a, "length").writable);
}
testHoldDefineArrLen();

// 4. stack_own (do_read = true): holds `r` across obj_error_stack (which reads err.name / err.message getters).
function testHoldStackOwn() {
  function makeErr() {
    const e = new Error("mymsg");
    Object.defineProperty(e, "name", {
      get() {
        churn(200);
        return "HeldErr";
      }
    });
    return e;
  }
  // Freeze triggers stack_own(d, true) on the Error object.
  const e1 = Object.freeze(makeErr());
  // defineProperty without value/get/set triggers stack_own(r, true).
  const e2 = makeErr();
  Object.defineProperty(e2, "stack", { enumerable: true });
  console.log("hold-stack-own", Object.isFrozen(e1), e1.stack.startsWith("HeldErr: mymsg"), e2.stack.startsWith("HeldErr: mymsg"), Object.getOwnPropertyDescriptor(e2, "stack").enumerable);
}
testHoldStackOwn();

// 5. put_key_slow (K_TA element write): holds `q` across ask_number / s_to_big.
function testHoldPutKeyTA() {
  const ta = new Int32Array(4);
  ta[2] = { valueOf() { churn(200); return 13579; } };
  const bta = new BigInt64Array(4);
  bta[3] = { valueOf() { churn(200); return -1234567890123n; } };
  // Also on a detached-free fresh array returned inline
  const fresh = (() => {
    const t = new Uint16Array(3);
    t[1] = { valueOf() { churn(200); return 65000; } };
    return t[1];
  })();
  console.log("hold-put-ta", ta[2], bta[3].toString(), fresh);
}
testHoldPutKeyTA();

// 6. put_key_slow (Error.stack on a prototype): holds `q` and `first` across obj_error_stack!
//    On V8 `Error.stack` is an own accessor on Error.prototype or Error instance; on Ibex it is a data property.
//    To match Node deterministically, use an ordinary own setter on prototype that collects, AND separately
//    trigger obj_error_stack on a prototype via Reflect.set / read without relying on hasOwn('stack') difference.
function testHoldPutKeyProtoErrorStack() {
  let errProto = new Error("proto-err");
  let nameReads = 0;
  Object.defineProperty(errProto, "name", {
    get() {
      nameReads++;
      churn(200);
      return "ProtoErr";
    }
  });
  const child = Object.create(errProto);
  errProto = null;
  child.stack = "overridden-stack";
  console.log("hold-put-proto-stack", child.stack);
}
testHoldPutKeyProtoErrorStack();

// 7. refused (strict write fails, walks chain calling s_own on non-proxy object):
//    Make a non-extensible object with a read-only own property and a prototype with a getter/Error
//    so `refused` walks the prototype chain and calls s_own across GC.
function testHoldRefusedErrorStack() {
  const protoErr = new Error("refuse-msg");
  Object.defineProperty(protoErr, "name", {
    get() {
      churn(200);
      return "RefuseErr";
    }
  });
  const child = Object.create(protoErr);
  Object.preventExtensions(child);
  let threw = false;
  try {
    child.notOnProto = "nope";
  } catch (e) {
    threw = e instanceof TypeError;
  }
  // Also trigger refused when walking an Error whose stack is materialized on proto
  let threwStack = false;
  try {
    Object.defineProperty(protoErr, "ro", { value: 1, writable: false });
    child.ro = 2;
  } catch (e) {
    threwStack = e instanceof TypeError;
  }
  console.log("hold-refused-stack", threw, threwStack);
}
testHoldRefusedErrorStack();

// 8. s_make_fixed on Proxy: holds `l` (ownKeys list) and `key` (fresh string key from ask_key_of)
//    across `s_own` (getOwnPropertyDescriptor trap) and `s_define_or_throw` (defineProperty trap).
function testHoldMakeFixedProxy() {
  const backing = {};
  for (let i = 0; i < 12; i++) backing["fresh_prop_" + i] = i;
  let seen = 0;
  const p = new Proxy(backing, {
    ownKeys(t) {
      churn(100);
      // Return freshly constructed non-interned strings
      const out = [];
      for (let i = 0; i < 12; i++) out.push("fresh_" + "prop_" + i);
      return out;
    },
    getOwnPropertyDescriptor(t, k) {
      churn(120);
      seen++;
      return Reflect.getOwnPropertyDescriptor(t, k);
    },
    defineProperty(t, k, d) {
      churn(120);
      return Reflect.defineProperty(t, k, d);
    },
    preventExtensions(t) {
      churn(120);
      return Reflect.preventExtensions(t);
    }
  });
  Object.freeze(p);
  console.log("hold-make-fixed-proxy", seen, Object.isFrozen(backing), backing.fresh_prop_0, backing.fresh_prop_11);
}
testHoldMakeFixedProxy();

// 9. s_is_fixed on Proxy: holds `l` (ownKeys list) and `key` (fresh string key from ask_key_of)
//    across `s_own` (getOwnPropertyDescriptor trap) in every iteration!
function testHoldIsFixedProxy() {
  const backing = {};
  for (let i = 0; i < 12; i++) backing["seal_key_" + i] = i * 2;
  Object.freeze(backing);
  let descCalls = 0;
  const p = new Proxy(backing, {
    isExtensible(t) {
      churn(100);
      return Reflect.isExtensible(t);
    },
    ownKeys(t) {
      churn(100);
      const out = [];
      for (let i = 0; i < 12; i++) out.push("seal_" + "key_" + i);
      return out;
    },
    getOwnPropertyDescriptor(t, k) {
      churn(120);
      descCalls++;
      return Reflect.getOwnPropertyDescriptor(t, k);
    }
  });
  console.log("hold-is-fixed-proxy", Object.isSealed(p), Object.isFrozen(p), descCalls);
}
testHoldIsFixedProxy();

// 10. Proxy with Symbol keys and numeric index keys during freeze/isFrozen + getter on Reflect.set
function testHoldProxySymbolsAndReflect() {
  const s1 = Symbol("s1_" + "dyn");
  const s2 = Symbol("s2_" + "dyn");
  const t = { 0: "zero", [s1]: 11, [s2]: 22 };
  const p = new Proxy(t, {
    ownKeys(tg) { churn(100); return ["0", s1, s2]; },
    getOwnPropertyDescriptor(tg, k) { churn(100); return Reflect.getOwnPropertyDescriptor(tg, k); },
    defineProperty(tg, k, d) { churn(100); return Reflect.defineProperty(tg, k, d); },
    preventExtensions(tg) { churn(100); return Reflect.preventExtensions(tg); },
    isExtensible(tg) { churn(100); return Reflect.isExtensible(tg); },
    get(tg, k, r) { churn(100); return Reflect.get(tg, k, r); },
    set(tg, k, v, r) { churn(100); return Reflect.set(tg, k, v, r); },
    has(tg, k) { churn(100); return Reflect.has(tg, k); },
    deleteProperty(tg, k) { churn(100); return Reflect.deleteProperty(tg, k); },
    setPrototypeOf(tg, pr) { churn(100); return Reflect.setPrototypeOf(tg, pr); }
  });
  const proto = { inherited: 99 };
  Reflect.setPrototypeOf(p, proto);
  const okSet = Reflect.set(p, "dyn_" + "k1", { nested: "alive" });
  const okHas = ("dyn_" + "k1") in p;
  const got = p["dyn_" + "k1"].nested;
  const okDel = delete p["dyn_" + "k1"];
  Object.freeze(p);
  console.log("hold-proxy-all", okSet, okHas, got, okDel, Object.isFrozen(p), p[s1], p[s2], p.inherited);
}
testHoldProxySymbolsAndReflect();
