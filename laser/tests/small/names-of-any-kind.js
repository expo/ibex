// Names of properties that are sometimes a symbol or an object.
const sym = Symbol("s"), ob = { toString() { return "obj" } }; const pick = (i) => i === 0 ? "a" : i === 1 ? 7 : i === 2 ? sym : i === 3 ? ob : i === 4 ? undefined : null;
const d = {}; for (let r = 0; r < 2; r++) for (let i = 0; i < 6; i++) { d[pick(i)] = (d[pick(i)] || 0) + 1 } console.log(d, d[sym], d.obj);
const e = Object.create(null); for (const x of [{ c: "u" }, { c: "v" }, { c: "u" }, { c: null }]) e[x.c] = (e[x.c] || 0) + 1; console.log(Object.keys(e).join(), e.u);
