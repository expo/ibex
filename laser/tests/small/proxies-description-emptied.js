// The trap for defineProperty empties the description that the program gave and the one it was given, so that nobody but the engine has what was in them
let junk = 0; const waste = () => { for (let i = 0; i < 60; i++) junk += ("w" + i + junk).length; };
for (let i = 0; i < 4; i++) {
  const t = {}; const fixed = "fixed " + i;
  Object.defineProperty(t, "k", { value: fixed + "!", writable: false, configurable: false });
  const p = new Proxy(t, { defineProperty(t, k, d) { for (const n in d) delete d[n]; given = null; waste(); return true; } });
  let given = { get value() { waste(); return ["fix", "ed ", i, "!"].join(""); }, configurable: false, writable: false };
  const go = (f) => { try { console.log(f()); } catch (e) { console.log(e.message); } };
  go(() => Object.defineProperty(p, "k", given) === p);
  given = { get value() { waste(); return ["other ", i].join(""); }, configurable: false };
  go(() => Object.defineProperty(p, "k", given) === p);
  given = { get value() { waste(); return ["other ", i].join(""); } };
  go(() => Object.defineProperties(p, { k: given }) === p);
  const g = () => i; Object.defineProperty(t, "g", { get: g });
  given = { get get() { waste(); return () => ["other", i]; } };
  go(() => Object.defineProperty(p, "g", given) === p); go(() => Reflect.defineProperty(p, "g", { get: g })); go(() => Reflect.defineProperty(p, "g", { set: (x) => [x, i] }));
}
console.log(junk);
