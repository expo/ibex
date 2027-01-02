const junk = () => { let l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "junk" + i, l: [i, i + 1, i + 2, i + 3] }, "t" + i + "ext"); return l.length; };
let n = 0; const pad = () => Array.from({ length: 40 }, (_, i) => i + n).length, apart = (make) => { n++; pad(); const x = make(); pad(); return x; };
const proxy = (t, h) => apart(() => new Proxy(t, h));
const t = (name, f) => { let r; try { r = String(f()); } catch (e) { r = e.name + ": " + e.message; } console.log(name, "=>", r); };
// The constructor is an ordinary object made on the spot, whose getter for the species uses `this`: get_key holds neither, and species() neither.
const made = () => apart(() => ({ y: "yes", get [Symbol.species]() { junk(); pad(); console.log(this.y); return undefined; } }));
const l = [1]; Object.defineProperty(l, "constructor", { get: () => made() }); l.map((x) => x);
