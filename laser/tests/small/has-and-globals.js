// `in`, computed reads and global names, when what they remember changes in between.
class A { m() {} } class B extends A { constructor(i) { super(); this.own = i; if (i > 1) this.late = i } }
const l = [new B(0), new B(1), new B(2), { m: 1 }, { late: undefined }, [1, 2], Object.create(null)];
const has = (k) => l.map((x) => +(k in x)).join("");
const read = (x, k) => x[k];
const names = ["m", "own", "late", "toString", "0", "length", "zip"];
const show = () => console.log(names.map(has).join(" "), names.slice(0, 3).map((k) => l.slice(0, 5).map((x) => typeof read(x, k)).join()).join(" "));
show(); show(); A.prototype.zip = 1; show(); delete A.prototype.m; show(); Object.prototype.late = 5; show(); delete Object.prototype.late; show();
l[0].late = 1; show(); delete l[2].late; show(); Object.setPrototypeOf(B.prototype, { m: 1, zip: 2 }); show();
const kind = (x) => (x instanceof Promise ? "p" : x instanceof Map ? "m" : x instanceof Error ? "e" : "-");
const all = [Promise.resolve(1), new Map(), new Error("x"), new TypeError("y"), 1, "s", null, { a: 1 }, new B(1)];
console.log(all.map(kind).join("")); const real = globalThis.Promise; globalThis.Promise = Map; console.log(all.map(kind).join("")); globalThis.Promise = real; console.log(all.map(kind).join(""));
delete globalThis.Map; try { console.log(all.map(kind).join("")) } catch (e) { console.log(e.name, e.message) }
Object.defineProperty(globalThis, "Map", { get() { return real }, configurable: true }); console.log(all.map(kind).join(""));
