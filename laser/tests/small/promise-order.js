// In which order things go on that wait for each other, and what happens once Promise is changed.
const log = [];
const tick = (name, n) => { let p = Promise.resolve(); for (let i = 1; i <= n; i++) p = p.then(() => { log.push(name + i); }); return p; };
const thenable = (v) => ({ then(f) { log.push("then" + v); f(v); } });
class Box { constructor(v) { this.v = v; } }
class Late extends Box { get then() { log.push("get then"); return undefined; } }
async function plain(v) { return v; }
async function nested(v) { return plain(v); }
async function wait(v) { return await plain(v); }
async function fails(v) { throw new Error("no " + v); }
async function* count(n) { for (let i = 0; i < n; i++) { log.push("make" + i); yield i % 2 ? plain(i) : i; } return "end"; }
async function all() {
  const t = tick("a", 12);
  log.push(await plain(1)); log.push(await nested(2)); log.push(await wait(3)); log.push(await 4); log.push(await null);
  log.push(await thenable(5)); log.push((await new Box(6)).v); log.push((await new Late(7)).v); log.push((await { x: 8 }).x);
  try { await fails(9); } catch (e) { log.push(e.message); }
  await t;
  const u = tick("b", 14);
  for await (const x of count(4)) log.push("got" + x);
  for await (const x of [plain(10), 11, thenable(12)]) log.push("got" + x);
  const g = count(3), l = await Promise.all([g.next(), g.next(), g.next(), g.next(), g.return("r"), g.next()]);
  log.push(l.map((r) => String(r.value) + r.done).join());
  await u;
  // Several that wait for the same promise, before and after it is settled.
  let go; const p = new Promise((r) => { go = r; }), w = [];
  for (let i = 0; i < 3; i++) { w.push((async () => { log.push("one" + i + await p); })()); w.push(p.then((x) => { log.push("two" + i + x); })); w.push(p.finally(() => { log.push("three" + i); })); }
  go(plain("x")); log.push("went");
  await Promise.all(w);
  p.extra = 1; log.push(await p, Object.keys(p).join()); for (let i = 0; i < 12; i++) p["k" + i] = i; log.push(Object.keys(p).length, await p);
}
async function changed() {
  const then = Promise.prototype.then; let n = 0;
  Promise.prototype.then = function (f, g) { n++; return then.call(this, f, g); };
  const t = tick("c", 6);
  log.push(await plain(1), await nested(2), await wait(3));
  await t; log.push("calls" + n); Promise.prototype.then = then;
  class Mine extends Promise {}
  const m = Mine.resolve(5); log.push(await m, m.then(() => 1) instanceof Mine, await nested(m));
  Object.defineProperty(Promise, Symbol.species, { get() { log.push("species"); return Mine; }, configurable: true });
  const q = Promise.resolve(1).then((x) => x + 1); log.push(q instanceof Mine, await q);
  Object.prototype.then = function (f) { log.push("any then"); f("caught"); };
  log.push(await new Box(1), await { x: 1 }); delete Object.prototype.then;
  Box.prototype.then = function (f) { f("box"); };
  log.push(await new Box(1)); delete Box.prototype.then; log.push((await new Box(3)).v);
  Object.defineProperty(Promise.prototype, "constructor", { get() { log.push("constructor"); return Promise; }, configurable: true });
  log.push(await plain(7));
}
for (let i = 0; i < 3; i++) await all();
await changed();
await all();
console.log(log.length, log.join(" "));
