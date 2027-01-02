// One object literal in several copies of a function, each with other names: what one copy gives, the others do not have.
const d = v => ({ a: 1, ...v }), two = (v, g) => ({ ...v, b: 2, ...g }), key = (k, v) => ({ first: 0, [k]: v }), show = o => console.log(Object.keys(o).join(), JSON.stringify(o), "x" in o, "y" in o, Object.hasOwn(o, "x"), o.x, o.y, typeof o.get);
show(d({ x: 4 })); show(d({ y: 5 })); show(d({ y: 6, x: 7 })); show(d({ x: 8, y: 9 })); show(d({})); show(d(undefined)); show(d({ get() { return 1; } }));
show(two({ x: 1 }, { y: 2 })); show(two({ y: 1 }, { x: 2 })); show(two({ b: 1 }, { b: 3 })); show(two({ b: 1, x: undefined }));
show(key("x", 1)); show(key("y", 2)); show(key("first", 3)); show(key("x", "s"));
const def = (v, g) => Object.defineProperty({ a: 1 }, "x", { ...v, ...g }); console.log(def({ value: 4 }).x, def({ get() { return 5; } }).x, def({ get() { return 6; } }, { enumerable: true }).x, def({ value: 7 }, { configurable: true }).x);
const o = d({ x: 1 }), p = d({ y: 1 }); o.z = 3; show(o); show(p); delete o.x; show(o); console.log(Object.entries({ ...o, ...p }).join("|"), Object.assign({}, p, o).x);
const { a, ...rest } = d({ y: 3 }); show(rest); for (const k in d({ x: 1 })) console.log(k); class K { constructor(v) { this.o = { ...v, k: 1 }; } } show(new K({ x: 1 }).o); show(new K({ y: 1 }).o);
