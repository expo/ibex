const junk = () => { let l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "junk" + i, l: [i, i + 1, i + 2, i + 3] }, "t" + i + "ext"); return l.length; };
let n = 0; const pad = () => Array.from({ length: 40 }, (_, i) => i + n).length, apart = (make) => { n++; pad(); const x = make(); pad(); return x; };
const proxy = (t, h) => apart(() => new Proxy(t, h));
const t = (name, f) => { let r; try { r = String(f()); } catch (e) { r = e.name + ": " + e.message; } console.log(name, "=>", r); };
// The same cause: invoke() in run.c uses the proxy as `this` after the lookup.
const made = () => proxy({}, { get get() { junk(); pad(); return (t, k) => k === "toLocaleString" ? function () { return "e" + this.id; } : "id"; } });
const l = [0]; Object.defineProperty(l, 0, { get: () => made() }); console.log(l.toLocaleString());
