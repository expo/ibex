// Asynchronous functions that call each other directly, with arguments of known kinds, captured variables and errors.
const log = [];
class P { constructor(x, y) { this.x = x; this.y = y; } async sum(k) { await null; return this.x + this.y + k; } async add(o) { const a = await this.sum(0), b = await o.sum(1); return new P(a, b); } }
async function fib(n) { return n < 2 ? n : (await fib(n - 1)) + (await fib(n - 2)); }
async function first(l, i = 0) { if (i >= l.length) return -1; if (l[i] > 2) return i; return first(l, i + 1); }
async function never(x) { throw new RangeError("never " + x); }
async function bad(x) { return x.a.b; }
async function sum(...l) { let s = 0; for (const x of l) s += await x; return s; }
async function named({ a, b = 2 }, [c] = [3]) { await 0; return a + b + c; }
async function nothing() {}
function chain(stack, ctx) {
  let at = -1;
  async function next(i) { if (i <= at) throw new Error("twice"); at = i; const f = stack[i]; if (!f) return ctx.join(); ctx.push(i); return await f(ctx, () => next(i + 1)); }
  return next(0);
}
async function counter() { let n = 0; const up = async (k) => { n += k; await null; return n; }; const l = [up(1), up(2), up(3)]; log.push(n); return (await Promise.all(l)).join(); }
async function all(k) {
  log.push(await fib(9 + k), await first([1, 2, 3 + k]), await first([1.5, 2]), await sum(1, k, Promise.resolve(4)), await named({ a: k }), await named({ a: 1.5, b: "x" }, ["y"]));
  const p = await new P(1, k).add(new P(2.5, 3)); log.push(p.x, p.y, p instanceof P, await nothing());
  for (const f of [never, bad]) { try { await f(k); } catch (e) { log.push(e.constructor.name, e.message.slice(0, 20)); } }
  log.push(await never(1).catch((e) => e.message), await bad({ a: { b: k } }), never(2).catch(() => 0) instanceof Promise);
  log.push(await chain([async (c, n) => { c.push("a"); const r = await n(); return "<" + r + ">"; }, (c, n) => n(), async (c, n) => { await null; return n(); }], []));
  log.push(await chain([async (c, n) => { await n(); return n(); }], []).catch((e) => e.message));
  log.push(await counter());
}
for (let i = 0; i < 4; i++) await all(i);
const kept = []; for (let i = 0; i < 300; i++) kept.push(new P(i, 1).sum(i)); let junk = []; for (let i = 0; i < 20000; i++) { junk.push({ i, s: "s" + i }); if (junk.length > 500) junk = []; }
log.push((await Promise.all(kept)).reduce((a, b) => a + b, 0));
console.log(log.join(" "));
