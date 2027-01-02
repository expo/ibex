// The text "@@iterator" is a name like any other, and so are those that begin like the names that symbols have in the compiler.
const faux = { "@@iterator": 5, "@@toStringTag": "x", "@@sym:0": 1, "@@sym:": 2, "@@": 3, [Symbol.iterator]: function* () { yield 1; }, [Symbol.toStringTag]: "Faux" };
class K { constructor() { this["@@iterator"] = 9; } ["@@toStringTag"]() { return "called"; } *[Symbol.iterator]() { yield 2; yield this["@@iterator"]; } }
const get = (o) => (Symbol.iterator && o[Symbol.iterator]) || o["@@iterator"];
console.log(faux["@@iterator"], [...faux], String(faux), faux["@@toStringTag"], faux["@@sym:0"], faux["@@sym:"], faux["@@"], Object.keys(faux).join("|"), JSON.stringify(faux));
const k = new K(); console.log([...k].join(), k["@@iterator"], k["@@toStringTag"](), Object.keys(k).join(), typeof get({}), typeof get(k), get({ "@@iterator": 4 }), "@@iterator" in {}, "@@iterator" in k, String(k));
const a = [1, 2]; console.log(a["@@iterator"], typeof a[Symbol.iterator], "@@iterator" in a, {}["@@toStringTag"]); a["@@iterator"] = 1; console.log([...a].join(), a["@@iterator"]);
for (const n of ["iterator", "toStringTag", "sym:3"]) { const o = {}; o["@@" + n] = n; console.log(o["@@" + n], Object.keys(o).join(), JSON.stringify(o)); }
