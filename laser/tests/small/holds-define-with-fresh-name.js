// lib_object.c: the name comes from toString of the second argument, and nobody holds it while the getters of the descriptor run.
const junk = () => { const a = []; for (let i = 0; i < 60; i++) a.push({ a: "x" + i, b: [i, "y" + i] }); return a.length; };
const name = () => ({ toString() { return "a name " + "that is new"; } });
const desc = () => ({ get value() { junk(); return 1; }, enumerable: true, configurable: true });
const o = {}, q = {};
Reflect.defineProperty(o, name(), desc());
console.log(Object.keys(o).join());
Object.defineProperty(q, name(), desc());
console.log(Object.keys(q).join());
