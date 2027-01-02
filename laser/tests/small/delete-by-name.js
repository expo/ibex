// Taking away properties by computed names, of all sorts of objects.
function del(o, k) { return delete o[k] }
const big = {}; for (let i = 0; i < 20; i++) big["k" + i] = i; const proto = { up: 1, own: 2 }, child = Object.create(proto); child.own = 3;
const get = { get a() { return 1 }, b: 2 }, list = [1, 2, 3]; list.name = "n"; class C { constructor() { this.x = 1; this.y = 2 } } const c = new C();
for (const [o, ks] of [[{ a: 1, b: 2, c: 3 }, ["b", "zz", "a"]], [big, ["k3", "k19", "k0", "none"]], [child, ["own", "up"]], [proto, ["up"]], [get, ["a", "b"]], [list, ["name", 1, "2", "x"]], [c, ["x", "q"]], [new Map([[1, 2]]), ["size"]], [{ 5: 1, "05": 2 }, ["5", "05"]], [function (a) {}, ["name", "length"]]]) {
  for (const k of ks) console.log(String(k), del(o, k), Object.keys(o).join(), child.up, child.own, list.length); o.back = 1; console.log(Object.keys(o).join()) }
for (const o of [Object.freeze({ a: 1 }), Object.seal({ a: 1 }), Object.preventExtensions({ a: 1 }), [1], null, undefined, "abc", 5]) for (const k of ["a", "length", 0]) { try { console.log(k, del(o, k)) } catch (e) { console.log(k, e.name) } }
const seen = {}; for (let i = 0; i < 100; i++) { seen["i" + i % 7] = i; if (i % 3 === 0) del(seen, "i" + i % 5) } console.log(JSON.stringify(seen)); const p = new Proxy({ a: 1 }, { deleteProperty(t, k) { console.log("trap", k); return delete t[k] } }); console.log(del(p, "a"), "a" in p);
