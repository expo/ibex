// A copy has the public fields and no private name, also with a symbol among them.
const s = Symbol("s"); class E { #p = 1; x = 1; [s] = 2; y = 3; z = 4; w = 5; static has(o) { return #p in o; } p() { return this.#p; } }
const c = structuredClone(new E); console.log(Object.keys(c).join(), Reflect.ownKeys(c).length, E.has(c), JSON.stringify(c));
class F { #a = 1; #b = "b"; x = 1; #c = 3; y = { q: 1 }; z = 2; sum() { return this.#a + this.#b + this.#c; } } const f = structuredClone(new F); console.log(JSON.stringify(f), Reflect.ownKeys(f).join()); f.v = 1; console.log(JSON.stringify(f), JSON.stringify(structuredClone(f)));
class G { #p = 1; a = 1; get() { return this.#p; } } const g = new G; delete g.a; g.b = 2; g[s] = 1; g.c = 3; g.d = 4; console.log(JSON.stringify(structuredClone(g)), g.get());
