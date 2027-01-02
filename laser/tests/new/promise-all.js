// Promise.all, and the functions that a promise is settled with: order, second calls, foreign promises, rejections
const out = []; const log = (...a) => out.push(a.map((x) => typeof x === "string" ? x : JSON.stringify(x)).join(" "));
const later = (v, n) => new Promise((r) => { let i = n; const f = () => i-- ? Promise.resolve().then(f) : r(v); f(); });
const thenable = (v) => ({ then(r) { log("then", v); r(v); r("again"); } });
async function main() {
  log(await Promise.all([]), await Promise.all([1, "a", null, undefined, { x: 1 }, later("l", 3), thenable("t")]));
  log(await Promise.all(new Set([later(1, 5), later(2, 1), 3])), await Promise.all("héy"));
  const same = later("same", 2); log(await Promise.all([same, same, same, Promise.resolve(same)]));
  for (const l of [[later(1, 4), Promise.reject(new Error("first")), Promise.reject(new Error("second"))], [thenable(1), { then() { throw new Error("thrown"); } }], [{ get then() { throw new Error("got"); } }]]) await Promise.all(l).then(() => log("no"), (e) => log("rejected", e.message));
  const big = Array.from({ length: 3000 }, (_, i) => i % 3 ? i : later(i, i % 7)); log((await Promise.all(big)).every((x, i) => x === i), (await Promise.all(big)).length);
  // the order in which things happen
  const a = Promise.all([1, 2]).then(() => log("all")), b = Promise.resolve().then(() => log("one")).then(() => log("two")).then(() => log("three")); await a; await b;
  const p = Promise.resolve(5); p.then(() => log("p1")); const q = Promise.all([p]); p.then(() => log("p2")); q.then((v) => log("q", v)); await q; log("after");
  // the first call counts, also with a promise that is not settled yet
  let yes, no; const w = new Promise((r, j) => { yes = r; no = j; r(later("slow", 4)); r("quick"); j(new Error("no")); }); log(await w); yes(1); no(2); log(await w);
  const x = new Promise((r, j) => { j(new Error("x")); r(1); throw new Error("y"); }); log(await x.catch((e) => e.message));
  const y = new Promise((r) => { r(thenable("deep")); throw new Error("late"); }); log(await y);
  const z = Promise.withResolvers(); z.resolve(thenable("w")); z.reject(new Error("n")); log(await z.promise);
  try { await new Promise(() => { throw new Error("made"); }); } catch (e) { log(e.message); }
  // classes of the program, and changed built-ins
  class P extends Promise { static made = 0; constructor(f) { super(f); P.made++; } then(...a) { log("P.then"); return super.then(...a); } }
  log(await P.all([1, P.resolve(2), later(3, 1)]), P.made > 3, P.all([]) instanceof P, (await Promise.all([P.resolve(9), 1])));
  log(await Promise.race([later("s", 9), later("f", 1)]), (await Promise.allSettled([1, Promise.reject(2), later(3, 2)])), await Promise.any([Promise.reject(1), later("any", 2)]));
  const own = Promise.resolve("own"); own.then = function (f) { log("own then"); return Promise.prototype.then.call(this, f); }; log(await Promise.all([own]));
  const was = Promise.resolve; let n = 0; Promise.resolve = function (v) { n++; return was.call(this, v); }; log(await Promise.all([1, 2]), n); Promise.resolve = was;
  const then = Promise.prototype.then; let m = 0; Promise.prototype.then = function (...a) { m++; return then.apply(this, a); }; const r = await Promise.all([1, later(2, 1)]); Promise.prototype.then = then; log(r, m > 1);
  let l = []; const it = { *[Symbol.iterator]() { try { yield 1; yield later(2, 1); } finally { l.push("closed"); } } }; log(await Promise.all(it), l);
}
await main(); console.log(out.join("\n"));
