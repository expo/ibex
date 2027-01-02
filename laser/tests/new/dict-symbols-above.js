function makeDict(n) { const d = {}; for (let i = 0; i < n; i++) d["k" + i] = i; return d; }
const s3 = Symbol("s3_proto"), s5 = Symbol("s5_ro");
let setCalls = 0;
Object.defineProperty(Object.prototype, s3, {
  get() { return 303; },
  set(v) { setCalls += v; },
  configurable: true,
});
Object.defineProperty(Object.prototype, s5, { value: 505, writable: false, configurable: true });
const d = makeDict(10);
console.log("get:", d[s3], d[s5]);
d[s3] = 7;
console.log("set:", setCalls, Object.hasOwn(d, s3), d[s3]);
try { d[s5] = 999; console.log("ro:no-throw"); } catch (e) { console.log("ro:", e.name); }
console.log("ro_val:", d[s5], Object.hasOwn(d, s5));
delete Object.prototype[s3];
delete Object.prototype[s5];
