const mk = i => ({ a: i }), rd = o => o.zz, rk = (o, k) => o[k], wr = (o, v) => { o.zz = v; return Object.keys(o).join() }, wk = (o, k, v) => { o[k] = v; return Object.keys(o).join() }; class C { constructor() { this.q = 1 } }
const T = f => { try { return String(f()) } catch (e) { return e.name } }; const all = () => [T(() => rd(mk(1))), T(() => rk(mk(1), "zz")), T(() => rk({ b: 1 }, "z" + "z")), T(() => wr(mk(1), 5)), T(() => wk({}, "zz", 5)), T(() => rd([1])), T(() => rk([1], 3)), T(() => rd(new C)), T(() => new C().zz ?? "no"), T(() => "zz" in mk(1)), T(() => rk({}, "__proto__") === Object.prototype), T(() => rk({}, "toString") === Object.prototype.toString)].join(" ");
for (let i = 0; i < 5; i++) all(); console.log(all());
Object.prototype.zz = "set"; console.log(all()); delete Object.prototype.zz; console.log(all());
Object.defineProperty(Object.prototype, "zz", { value: "ro", configurable: true }); console.log(all()); delete Object.prototype.zz; console.log(all());
Object.defineProperty(Object.prototype, "zz", { get() { return "got" }, set(v) { seen = v }, configurable: true }); let seen = 0; console.log(all(), seen); delete Object.prototype.zz; console.log(all());
Object.defineProperty(Object.prototype, 3, { value: "idx", configurable: true }); console.log(all()); delete Object.prototype[3];
C.prototype.zz = "class"; console.log(all()); delete C.prototype.zz; Object.setPrototypeOf(C.prototype, { zz: "above" }); console.log(all());
