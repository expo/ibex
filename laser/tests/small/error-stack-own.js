// The stack of an error can be read, written, taken away and defined anew, and it doesn't show among its properties.
{
const e = new Error("x"); e.key = [1]; e.stack = "Error: x"; console.log(e);
}
{
const e = new Error("x"); e.stack = undefined; console.log(typeof e.stack, Object.getOwnPropertyNames(e));
const f = new TypeError("y"); f.stack = "mine"; console.log(f.stack, Object.getOwnPropertyNames(f), Object.keys(f)); delete f.stack; console.log(f.stack, "stack" in f);
}
{
class E extends Error { constructor(m) { super(m); this.more = 1; this.stack = "S:" + m; } }
const e = new E("x"); console.log(e.stack, Object.getOwnPropertyNames(e), e.more, Object.keys(e)); const c = structuredClone(e); console.log(c.stack, c instanceof Error);
const k = Object.assign(new Error("q"), { stack: "abc", code: 5 }); try { throw k; } catch (x) { console.log(x.stack, x.code, Object.keys(x)); }
}
{
const e = new Error("a"), f = new Error("b"); f.stack = "x"; console.log(e.stack.split("\n")[0], f.stack); f.stack += "y"; console.log(f.stack, Object.keys(f), JSON.stringify(f));
for (const k in f) console.log(k); const g = new RangeError("g"); g.code = 7; g.stack = g.stack.split("\n")[0]; console.log(g.stack, g.code, Object.keys(g), { ...g });
const w = new Error("w"); delete w.stack; w.stack = "again"; console.log(Object.keys(w), w.stack, Reflect.ownKeys(w).length);
const old = Object.create(Error.prototype); old.stack = "o"; const nu = new Error("n"); nu.stack = "p"; console.log(Object.keys(old), Object.keys(nu), Reflect.ownKeys(nu)); console.log("stack" in new Error("i"), Object.hasOwn(new Error("i"), "stack"));
const u = new Error("u"); Object.defineProperty(u, "stack", { get() { return "got"; }, configurable: true }); console.log(u.stack, Reflect.ownKeys(u)); console.log(Reflect.set(new Error("r"), "stack", 5), Object.assign({}, nu)); let t = new Error("t"); t.stack = 42; console.log(t.stack, typeof t.stack); t.stack = undefined; console.log(t.stack, Object.hasOwn(t, "stack"));
for (let i = 0; i < 3; i++) { const q = new Error("q" + i); if (i) q.stack = "s" + i; console.log(q.stack.split("\n")[0], Reflect.ownKeys(q)); }
}
{ // To write to it, take it away or define it anew asks the program for nothing.
const made = () => Object.defineProperty(new Error("m"), "name", { get() { console.log("asked"); throw new Error("no name"); }, configurable: true });
const a = made(); a.stack = "S"; console.log(a.stack); const b = made(); console.log(delete b.stack, b.stack); const c = made(); Object.defineProperty(c, "stack", { value: 1 }); console.log(c.stack);
const d = made(); Object.defineProperty(d, "stack", { get: () => "got" }); console.log(d.stack);
}
