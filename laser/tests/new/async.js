// Promises, async functions, async generators, and the order in which it all happens.
const log = (...a) => console.log(...a);
const sleep = (ms, v) => new Promise(r => setTimeout(() => r(v), ms));
async function one() { log("one start"); const x = await 5; log("one", x); return x + 1 }
async function two() { try { await Promise.reject(new Error("no")) } catch (e) { log("caught", e.message) } finally { log("finally") } return "two" }
log("sync 1"); const p1 = one(); log("sync 2");
p1.then(v => log("then", v)); two().then(log);
Promise.resolve(1).then(v => { log("micro", v); return Promise.resolve(2) }).then(v => log("micro", v));
queueMicrotask(() => log("queued")); setTimeout(() => log("timeout 0"), 0); process.nextTick(() => log("tick"));
log(await Promise.all([1, sleep(5, "slept"), Promise.resolve("p")]));
log(await Promise.race([sleep(20, "slow"), sleep(1, "fast")]));
log(await Promise.allSettled([Promise.reject(1), 2]));
log(await Promise.any([Promise.reject(1), sleep(1, "any")]));
try { await Promise.any([Promise.reject(1)]) } catch (e) { log(e.constructor.name, e.errors, e.message) }
async function* gen(n) { try { for (let i = 0; i < n; i++) { await null; yield i } } finally { log("gen closed") } }
for await (const x of gen(3)) log("gen", x);
for await (const x of gen(5)) { if (x == 1) break; log("gen", x) }
for await (const x of [1, Promise.resolve(2), sleep(1, 3)]) log("list", x);
async function* over() { const r = yield* gen(2); log("r", r); yield* [Promise.resolve("a"), "b"]; return "end" }
const o = over(); log(await o.next(), await o.next(), await o.next(), await o.next(), await o.next(), await o.next());
const several = gen(3); log(await Promise.all([several.next(), several.next(), several.next(), several.next()]));
class Q { #items = []; async push(x) { await null; this.#items.push(x); return this.#items.length } async *[Symbol.asyncIterator]() { for (const i of this.#items) yield i } get size() { return this.#items.length } }
const q = new Q(); await q.push(1); log(await q.push("b"), q.size); for await (const i of q) log("q", i);
const arrow = async x => { const y = await x; return y * 2 }; log(await arrow(sleep(1, 21)));
const thenable = { then(ok) { ok("from thenable") } }; log(await thenable, await Promise.resolve(thenable));
let order = []; await Promise.all([(async () => { for (let i = 0; i < 3; i++) { order.push("a" + i); await null } })(), (async () => { for (let i = 0; i < 3; i++) { order.push("b" + i); await null } })()]); log(order.join(" "));
log(Object.prototype.toString.call(Promise.resolve()), Promise.resolve(p1) === p1, p1 instanceof Promise);
const d = Promise.withResolvers(); setTimeout(d.resolve, 1, "resolved later"); log(await d.promise);
try { await (async () => { throw new TypeError("async throw") })() } catch (e) { log(e.name, e.message) }
log(await Promise.resolve(3).finally(() => log("fin")), await Promise.reject(4).catch(x => x + 1));
let n = 0; const iv = setInterval(() => { n++; if (n == 3) { clearInterval(iv); log("interval done") } }, 1); while (n < 3) await sleep(1); await sleep(5); log(n);
async function ret() { try { return await sleep(1, "x") } finally { log("before ret") } } log(await ret());
async function params(a = (() => { throw new Error("in params") })()) {} await params().catch(e => log(e.message));
log("last");
