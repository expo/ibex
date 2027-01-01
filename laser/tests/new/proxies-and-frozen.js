"use strict";
// Comprehensive edge-case test for Round 27:
// 1. Object.freeze / Object.seal / Object.isFrozen / Object.isSealed on G_OBJ (small, big 250-key, empty, accessor, private fields, already frozen, sealed-then-frozen, preventExtensions-with-manual-defineProperty)
// 2. { ...obj } (q_lit single-pass unzeroed clone) on frozen G_OBJ (small & 250-key >8KB), object with F_HID, F_ACC, symbol keys, index keys, deleted keys (holes), private fields, followed by mutating & adding keys to the clone (verifying hash table integrity + writability + configurability!)
// 3. Reflect.ownKeys / Object.keys / Object.getOwnPropertyNames / Object.getOwnPropertySymbols on G_OBJ and K_DICT (no symbols, with symbols, with hidden symbols, with index keys, with holes, with private fields)
// 4. g_geti / g_geti_more with dynamic string keys ("k" + i) on G_OBJ (frozen & unfrozen, hits, misses, inherited prototype props, getters, index strings "0", empty string "")
// 5. Proxy trap() (K_REC handler, G_OBJ handler, handler with getter trap, handler with inherited trap, revoked proxy) and proxy_get / proxy_set invariant enforcement (non-configurable RO prop mismatch throws TypeError, target frozen DURING trap throws TypeError, K_REC target, K_ROW target, array length invariant)

const log = (tag, v) => console.log(tag + ":", typeof v === "object" ? JSON.stringify(v) : String(v));

// --- 1. Freeze / Seal / isFrozen / isSealed ---
const big = {};
for (let i = 0; i < 260; i++) big["k" + i] = { id: i, v: i * 3 };
log("big_pre_frozen", Object.isFrozen(big));
log("big_pre_sealed", Object.isSealed(big));
Object.freeze(big);
log("big_frozen_1", Object.isFrozen(big));
log("big_frozen_2", Object.isFrozen(big)); // hits X_FROZEN cache
log("big_sealed_after_freeze", Object.isSealed(big));
log("big_refreeze", Object.freeze(big) === big);
try { "use strict"; big.k0 = 999; log("big_mut", "BAD"); } catch (e) { log("big_mut", e.name); }
try { "use strict"; big.extra = 1; log("big_add", "BAD"); } catch (e) { log("big_add", e.name); }

// Sealed but not frozen, then frozen
const sObj = { a: 1, b: 2 };
Object.seal(sObj);
log("seal_isSealed", Object.isSealed(sObj));
log("seal_isFrozen", Object.isFrozen(sObj));
sObj.a = 10;
log("seal_mut", sObj.a);
Object.freeze(sObj);
log("seal_then_freeze_frozen", Object.isFrozen(sObj));
log("seal_then_freeze_sealed", Object.isSealed(sObj));

// Manual preventExtensions + defineProperty making it frozen without calling Object.freeze
const mObj = { x: 1 };
Object.preventExtensions(mObj);
log("man_pre_frozen", Object.isFrozen(mObj));
Object.defineProperty(mObj, "x", { writable: false, configurable: false });
log("man_post_frozen_1", Object.isFrozen(mObj));
log("man_post_frozen_2", Object.isFrozen(mObj));
log("man_post_sealed", Object.isSealed(mObj));

// Private fields on frozen class instance
class WithPriv {
  #secret = 42;
  constructor(v) { this.pub = v; }
  getSecret() { return this.#secret; }
  setSecret(v) { this.#secret = v; }
}
const wp = new WithPriv(7);
Object.freeze(wp);
log("priv_frozen", Object.isFrozen(wp));
wp.setSecret(99);
log("priv_mut_ok", wp.getSecret());
log("priv_still_frozen", Object.isFrozen(wp));
log("priv_keys", Reflect.ownKeys(wp));

// --- 2. { ...obj } (q_lit fast clone & fallbacks) ---
const bigCopy = { ...big };
log("copy_not_frozen", Object.isFrozen(bigCopy));
log("copy_len", Object.keys(bigCopy).length);
log("copy_k0", bigCopy.k0.v);
log("copy_k259", bigCopy.k259.v);
// Mutate existing and add new keys to verify hash table integrity
bigCopy.k13 = { id: 13, v: 9999 };
bigCopy.k259 = { id: 259, v: -1 };
bigCopy.newKey = { id: 999, v: 1234 };
log("copy_mut_k13", bigCopy.k13.v);
log("copy_mut_k259", bigCopy.k259.v);
log("copy_newKey", bigCopy.newKey.v);
log("orig_untouched", big.k13.v);
// Ensure descriptor is writable & configurable
const d13 = Object.getOwnPropertyDescriptor(bigCopy, "k13");
log("copy_desc", [d13.writable, d13.enumerable, d13.configurable]);

// Fallbacks for q_lit: hidden prop, getter, symbol, index key, holes
const sym1 = Symbol("s1");
const symHid = Symbol("sh");
const tricky = { a: 1, b: 2 };
Object.defineProperty(tricky, "hid", { value: 99, enumerable: false });
Object.defineProperty(tricky, sym1, { value: "symv", enumerable: true });
Object.defineProperty(tricky, symHid, { value: "symh", enumerable: false });
const tc = { ...tricky };
log("tricky_copy", [tc.a, tc.b, "hid" in tc, tc[sym1], symHid in tc]);

let gCalls = 0;
const withGet = { a: 1, get b() { gCalls++; return 77; } };
const gc1 = { ...withGet };
log("get_copy", [gc1.a, gc1.b, gCalls]);

const withIdx = { b: 1, 2: "two", a: 3, 0: "zero" };
const ic = { ...withIdx };
log("idx_copy_keys", Object.keys(ic));

const withHole = { a: 1, b: 2, c: 3 };
delete withHole.b;
const hc = { ...withHole };
log("hole_copy_keys", Object.keys(hc));

// --- 3. Reflect.ownKeys & Object.keys / Symbols ---
log("tricky_reflect", Reflect.ownKeys(tricky).map(k => typeof k === "symbol" ? k.description : k));
log("tricky_names", Object.getOwnPropertyNames(tricky));
log("tricky_syms", Object.getOwnPropertySymbols(tricky).map(s => s.description));
log("big_reflect_len", Reflect.ownKeys(big).length);
log("idx_reflect", Reflect.ownKeys(withIdx));

// --- 4. Dynamic string key lookup (g_geti / g_geti_more) ---
let dynSum = 0;
for (let r = 0; r < 5; r++) {
  for (let i = 0; i < 260; i++) {
    const k = "k" + i;
    dynSum += big[k].v;
    dynSum += bigCopy[k].v;
  }
}
log("dyn_sum", dynSum);
const proto = { inheritedDyn: 555 };
const child = Object.create(proto);
for (let i = 0; i < 20; i++) child["p" + i] = i;
Object.defineProperty(child, "dynGet", { get() { return 888; } });
child[""] = 111;
child["0"] = 222;
const dk1 = "inherited" + "Dyn";
const dk2 = "dyn" + "Get";
const dk3 = "missing" + "Key";
const dk4 = "" + "";
const dk5 = "" + 0;
log("dyn_special", [child[dk1], child[dk2], child[dk3], child[dk4], child[dk5]]);

// --- 5. Proxy trap() & invariant checks ---
// 5a. Plain K_REC target + K_REC handler
const recTarget = { x: 10, y: 20 };
let trapGets = 0, trapSets = 0;
const pRec = new Proxy(recTarget, {
  get(t, k) { trapGets++; return t[k] + 1; },
  set(t, k, v) { trapSets++; t[k] = v * 2; return true; }
});
log("pRec_get", pRec.x);
pRec.y = 5;
log("pRec_set", [recTarget.y, trapGets, trapSets]);

// 5b. Handler with getter for `get` trap
let hGetCount = 0;
const pHGet = new Proxy({ a: 3 }, {
  get get() { hGetCount++; return (t, k) => t[k] * 10; }
});
log("pHGet", [pHGet.a, hGetCount]);

// 5c. Handler with inherited `get` trap on prototype
const hProto = { get(t, k) { return t[k] + 100; } };
const pHProto = new Proxy({ a: 7 }, Object.create(hProto));
log("pHProto", pHProto.a);

// 5d. Non-configurable read-only invariant violation must throw TypeError
const fixTarget = {};
Object.defineProperty(fixTarget, "c", { value: 42, writable: false, configurable: false });
const pFix = new Proxy(fixTarget, { get() { return 99; }, set() { return true; } });
try { void pFix.c; log("pFix_get", "BAD"); } catch (e) { log("pFix_get", e.name); }
try { pFix.c = 99; log("pFix_set", "BAD"); } catch (e) { log("pFix_set", e.name); }

// 5e. Target frozen DURING the trap must still enforce invariant!
const lateTarget = { z: 123 };
const pLate = new Proxy(lateTarget, {
  get(t, k) { Object.freeze(t); return 999; }
});
try { void pLate.z; log("pLate_get", "BAD"); } catch (e) { log("pLate_get", e.name); }

// 5f. Revocable proxy
const { proxy: revP, revoke } = Proxy.revocable({ a: 1 }, { get(t, k) { return t[k]; } });
log("rev_before", revP.a);
revoke();
try { void revP.a; log("rev_after", "BAD"); } catch (e) { log("rev_after", e.name); }

// 5g. Array proxy length invariant
const arrTarget = [1, 2, 3];
const pArr = new Proxy(arrTarget, {
  get(t, k) { return k === "length" ? 99 : t[k]; }
});
log("pArr_len", pArr.length); // length is writable on normal array so 99 is allowed
Object.freeze(arrTarget);
try { void pArr.length; log("pArr_frozen_len", "BAD"); } catch (e) { log("pArr_frozen_len", e.name); }
