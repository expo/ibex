const junk = () => { let l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "junk" + i, l: [i, i + 1, i + 2, i + 3] }, "t" + i + "ext"); return l.length; };
let n = 0; const pad = () => Array.from({ length: 40 }, (_, i) => i + n).length, apart = (make) => { n++; pad(); const x = make(); pad(); return x; };
const proxy = (t, h) => apart(() => new Proxy(t, h));
const t = (name, f) => { let r; try { r = String(f()); } catch (e) { r = e.name + ": " + e.message; } console.log(name, "=>", r); };
// __lookupGetter__ goes up to a proxy that a trap makes on the spot, and goes on from it after its trap for getOwnPropertyDescriptor (look_acc).
const up = () => proxy({}, { getOwnPropertyDescriptor() { junk(); }, getPrototypeOf: () => ({ get x() { return 1; } }) });
console.log(typeof new Proxy({}, { getPrototypeOf: () => up() }).__lookupGetter__("x"));
