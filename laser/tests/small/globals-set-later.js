// Global variables that only a function sets which nothing but the interpreter calls, and that others read before and after.
const lazy = (f, r) => () => { if (f) r = f(f = 0); return r; };
var names, table, count = 0, Kind;
const start = lazy(() => { names = ["get", "post", "put"]; table = { a: 1, b: 2 }; Kind = class { constructor(x) { this.x = x; } }; return 7; });
function size() { return names === undefined ? -1 : names.length; }
function look(k) { return table ? table[k] : "none"; }
class App {
  constructor() { [...names, "all"].forEach((n) => { this[n] = (a, ...l) => { l.forEach(() => { count++; }); return this; }; }); }
}
async function run(k) { await null; return size() + ":" + look(k); }
let l = [];
for (let i = 0; i < 3; i++) l.push(size(), look("a"));
l.push(await run("b"));
try { new App(); } catch (e) { l.push(e.constructor.name); }
l.push(await Promise.resolve().then(() => start()));
for (let i = 0; i < 3; i++) l.push(size(), look("a"));
l.push(await run("b"));
const a = new App();
a.get("x", 1, 2).all("y", 3);
l.push(count, Object.keys(a).join(), new Kind(5).x);
console.log(l.join(" "));
