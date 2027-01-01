// Comprehensive edge tests for native symbol keys on compiled K_DICT objects.
function makeDict(n) {
  const d = {};
  for (let i = 0; i < n; i++) d["k" + i] = i * 10;
  return d;
}

const s1 = Symbol("s1");
const s2 = Symbol.for("shared_s2");
const s3 = Symbol("s3_proto");
const s4 = Symbol("s4_absent");
const s5 = Symbol("s5_empty");

// 1. Small dict (cap <= 8) and large dict (cap > 8, hash table)
const dSmall = makeDict(3);
dSmall[s1] = 101;
dSmall[s2] = 202;
console.log("small_get:", dSmall.k0, dSmall[s1], dSmall[s2], dSmall[s4]);
console.log("small_keys:", Object.keys(dSmall).join(","));
console.log("small_vals:", Object.values(dSmall).join(","));
console.log("small_ents:", Object.entries(dSmall).map(e => e[0] + "=" + e[1]).join(","));
console.log("small_syms:", Object.getOwnPropertySymbols(dSmall).map(s => s.description).join(","));
console.log("small_own:", Reflect.ownKeys(dSmall).map(k => typeof k === "symbol" ? "@" + k.description : k).join(","));
console.log("small_json:", JSON.stringify(dSmall));

// 2. Large dict (>8 entries -> triggers map_room + hash table) + numeric keys interleaved with symbols
const d2 = {};
d2["2"] = 20;
d2[s1] = 111;
d2["k0"] = 0;
d2["0"] = 10;
d2[s2] = 222;
for (let i = 1; i < 12; i++) d2["k" + i] = i;
d2["1"] = 15;
console.log("d2_get:", d2["0"], d2["1"], d2["2"], d2.k0, d2.k11, d2[s1], d2[s2], d2[s4]);
console.log("d2_keys:", Object.keys(d2).join(","));
console.log("d2_vals:", Object.values(d2).join(","));
console.log("d2_ents:", Object.entries(d2).map(e => e[0] + "=" + e[1]).join(","));
console.log("d2_syms:", Object.getOwnPropertySymbols(d2).map(s => s.description).join(","));
console.log("d2_own:", Reflect.ownKeys(d2).map(k => typeof k === "symbol" ? "@" + k.description : k).join(","));
console.log("d2_json:", JSON.stringify(d2));

// 3. Overwrite, delete, re-add symbol key + hasOwnProperty + in
d2[s1] = 999;
console.log("d2_ow:", d2[s1], s1 in d2, Object.hasOwn(d2, s1), Object.prototype.hasOwnProperty.call(d2, s1));
console.log("d2_del:", delete d2[s1], s1 in d2, d2[s1], Object.getOwnPropertySymbols(d2).map(s => s.description).join(","));
d2[s1] = 777;
console.log("d2_readd:", d2[s1], Object.getOwnPropertySymbols(d2).map(s => s.description).join(","));

// 4. for..in skips symbols
const fi = [];
for (const k in d2) fi.push(k);
console.log("d2_forin:", fi.join(","));

// 5. Object.assign and object spread copy symbol keys too!
const spreadCopy = { ...d2, extra: 42 };
console.log("spread_keys:", Object.keys(spreadCopy).join(","));
console.log("spread_syms:", Object.getOwnPropertySymbols(spreadCopy).map(s => s.description).join(","));
console.log("spread_vals:", spreadCopy[s1], spreadCopy[s2], spreadCopy.extra);

const assignTarget = makeDict(2);
Object.assign(assignTarget, d2);
console.log("assign_keys:", Object.keys(assignTarget).join(","));
console.log("assign_syms:", Object.getOwnPropertySymbols(assignTarget).map(s => s.description).join(","));
console.log("assign_vals:", assignTarget[s1], assignTarget[s2]);

// 6. Object rest destructuring { k0, ...rest } copies symbols!
const { k0, ...rest } = d2;
console.log("rest_k0:", k0, "rest_syms:", Object.getOwnPropertySymbols(rest).map(s => s.description).join(","), "rest_s1:", rest[s1]);

// 7. Loosen transition: store unfit value or defineProperty after symbol keys exist
const dLoosen = makeDict(10);
dLoosen[s1] = 123;
dLoosen[s2] = 456;
Object.defineProperty(dLoosen, "ro", { value: 88, writable: false, enumerable: true, configurable: true });
console.log("loosen:", dLoosen.k5, dLoosen[s1], dLoosen[s2], dLoosen.ro, Object.getOwnPropertySymbols(dLoosen).map(s => s.description).join(","));

// 8. Loosen by storing non-fitting value (forces K_DICT -> G_OBJ)
const dUnfit = makeDict(10);
dUnfit[s1] = 55;
dUnfit.k0 = { nested: true };
console.log("unfit:", dUnfit.k0.nested, dUnfit[s1], Object.getOwnPropertySymbols(dUnfit).map(s => s.description).join(","));

// 9. Prototype symbol getter/setter (via Object.setPrototypeOf on a K_DICT and via custom proto)
let setCalls = 0;
const symProto = {};
Object.defineProperty(symProto, s3, {
  get() { return 303; },
  set(v) { setCalls += v; },
  configurable: true,
});
Object.defineProperty(symProto, s5, { value: 505, writable: false, configurable: true });
const dProto = makeDict(10);
dProto[s1] = 88;
Object.setPrototypeOf(dProto, symProto);
console.log("proto_get:", dProto[s1], dProto[s3]);
dProto[s3] = 7;
console.log("proto_set:", setCalls, Object.hasOwn(dProto, s3), dProto[s3]);
try {
  dProto[s5] = 999;
  console.log("ro_set:no-throw");
} catch (e) {
  console.log("ro_set:", e.name);
}
console.log("ro_val:", dProto[s5], Object.hasOwn(dProto, s5));

// 10. Verify Object.prototype with symbol data prop (via direct assignment if extensible, or custom proto)
const dProto2 = Object.create(symProto);
for (let i = 0; i < 10; i++) dProto2["p" + i] = i;
dProto2[s1] = 44;
dProto2[s3] = 9;
console.log("proto2:", dProto2.p5, dProto2[s1], setCalls, Object.hasOwn(dProto2, s3));

// 11. Symbol with empty/undefined description (tests LEN(sym)==0, same_text edge!)
const sUndef = Symbol();
const sEmpty = Symbol("");
const dZero = makeDict(10);
dZero[""] = 1;
dZero[sUndef] = 2;
dZero[sEmpty] = 3;
console.log("zero:", dZero[""], dZero[sUndef], dZero[sEmpty], Object.keys(dZero).length, Object.getOwnPropertySymbols(dZero).length);

// 12. Object.create(null) bare K_DICT with symbols
const bare = Object.create(null);
for (let i = 0; i < 12; i++) bare["b" + i] = i;
bare[s1] = 888;
console.log("bare:", bare.b5, bare[s1], Object.keys(bare).length, Object.getOwnPropertySymbols(bare).length, JSON.stringify(bare).includes("s1"));

// 13. Non-enumerable symbol from Object.defineProperty + GC stress with many symbols
const syms = [];
const dMany = makeDict(10);
for (let i = 0; i < 50; i++) {
  const si = Symbol("m" + i);
  syms.push(si);
  dMany[si] = i + 1000;
}
let sum = 0;
for (let i = 0; i < 50; i++) sum += dMany[syms[i]];
console.log("many:", sum, Object.keys(dMany).length, Object.getOwnPropertySymbols(dMany).length);

// 14. Reflect.deleteProperty with symbol key on K_DICT
const dRefl = makeDict(10);
dRefl[s1] = 42;
console.log("refl_del:", Reflect.deleteProperty(dRefl, s1), s1 in dRefl, dRefl[s1]);
