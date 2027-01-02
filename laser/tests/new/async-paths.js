// Paths of promises and async generators that have a short way (from the Neon research, 2026-12-26).
// Comprehensive async / Promise / AsyncGenerator edge-case probe (compare against Node)
const out = [];
const log = (x) => out.push(String(x));

// 1. Basic async function, sync return vs await non-thenable vs await promise
async function f1(x) { return x + 1; }
async function f2(x) { const a = await x; return a * 2; }
async function f3() {
  const p = f1(41);
  log("f1:" + (await p));
  log("f2_prim:" + (await f2(10)));
  log("f2_prom:" + (await f2(Promise.resolve(15))));
}

// 2. Promise.resolve edge cases: primitive, object without then, object WITH then, throwing then getter,
//    own Promise instance, Promise with mutated constructor, Promise subclass
async function f4() {
  log("pr_undef:" + (await Promise.resolve()));
  log("pr_num:" + (await Promise.resolve(7)));
  log("pr_obj:" + (await Promise.resolve({ a: 3 })).a);
  const p0 = Promise.resolve(9);
  log("pr_same:" + (Promise.resolve(p0) === p0));
  const p1 = Promise.resolve(11);
  p1.constructor = function Fake() {};
  log("pr_mut_ctor:" + (Promise.resolve(p1) === p1) + ":" + (await Promise.resolve(p1)));
  let thenCalls = 0;
  const thenable = { then(res) { thenCalls++; res(22); } };
  log("pr_thenable:" + (await Promise.resolve(thenable)) + ":" + thenCalls);
  const badThenable = { get then() { throw new Error("boom-then"); } };
  try { await Promise.resolve(badThenable); log("pr_bad:no"); } catch (e) { log("pr_bad:" + e.message); }
  class SubPromise extends Promise {}
  const sp = SubPromise.resolve(33);
  log("pr_sub:" + (sp instanceof SubPromise) + ":" + (await sp));
  const p2 = Promise.resolve(44);
  log("pr_sub_of_base:" + (SubPromise.resolve(p2) instanceof SubPromise) + ":" + (await SubPromise.resolve(p2)));
}

// 3. Async function that throws before first await vs after first await
async function f5() {
  async function throwSync() { throw new Error("sync-err"); }
  async function throwAfter() { await Promise.resolve(); throw new Error("after-err"); }
  async function catchAwait() {
    try { await Promise.reject(new Error("rej-err")); } catch (e) { return "caught:" + e.message; }
  }
  try { await throwSync(); } catch (e) { log("ts:" + e.message); }
  try { await throwAfter(); } catch (e) { log("ta:" + e.message); }
  log("ca:" + (await catchAwait()));
}

// 4. Async generator: multiple yields, await inside, return(), throw(), for-await with break/throw,
//    concurrent next() calls queued, custom then on Object.prototype temporarily!
async function f6() {
  async function* ag(n) {
    try {
      for (let i = 0; i < n; i++) {
        await Promise.resolve();
        yield i * 10;
      }
      return 999;
    } finally {
      log("ag_finally");
    }
  }
  const g1 = ag(3);
  const r = [];
  for await (const x of g1) r.push(x);
  log("ag_for:" + r.join(","));

  const g2 = ag(5);
  const r2 = [];
  for await (const x of g2) { r2.push(x); if (x === 10) break; }
  log("ag_break:" + r2.join(","));

  const g3 = ag(3);
  const pA = g3.next();
  const pB = g3.next();
  const pC = g3.next();
  const pD = g3.next();
  const all = await Promise.all([pA, pB, pC, pD]);
  log("ag_queued:" + all.map(x => x.value + "/" + x.done).join(","));

  // Check result object mutability & descriptor
  const g4 = ag(1);
  const res = await g4.next();
  const descV = Object.getOwnPropertyDescriptor(res, "value");
  const descD = Object.getOwnPropertyDescriptor(res, "done");
  log("res_keys:" + Object.keys(res).join(",") + ":" + descV.writable + descV.enumerable + descV.configurable + ":" + descD.writable + descD.enumerable + descD.configurable);
  res.extra = 42;
  log("res_mut:" + res.extra);
  await g4.return(77);
}

// 5. Microtask ordering: await Promise.resolve() vs return Promise.resolve() vs Promise.then
async function f7() {
  const order = [];
  async function a() {
    order.push("a1");
    await Promise.resolve();
    order.push("a2");
    return Promise.resolve("val");
  }
  const p = a();
  p.then(v => order.push("p:" + v));
  Promise.resolve().then(() => order.push("t1")).then(() => order.push("t2")).then(() => order.push("t3")).then(() => order.push("t4"));
  await p;
  await Promise.resolve();
  await Promise.resolve();
  log("order:" + order.join(","));
}

// 6. Object.prototype.then mutation (must disable no_then fast path!)
async function f8() {
  const obj = { v: 5 };
  let seen = 0;
  Object.defineProperty(Object.prototype, "then", {
    configurable: true,
    value(resolve) { seen++; resolve(this.v + 100); }
  });
  try {
    async function retObj() { return obj; }
    const x = await retObj();
    log("proto_then_ret:" + x + ":" + seen);
    const y = await obj;
    log("proto_then_await:" + y + ":" + seen);
    async function* agObj() { yield 1; }
    // Note: agen_answer calls promise_resolve(p, result_obj(v, done)), which MUST trigger Object.prototype.then on result_obj!
    const g = agObj();
    // Temporarily delete to avoid infinite loop in result_obj? Wait: result_obj has no .v, so this.v + 100 is NaN, resolving to NaN!
    const z = await g.next();
    log("proto_then_agen:" + z + ":" + seen);
  } finally {
    delete Object.prototype.then;
  }
  // After deletion, fast path must work cleanly again
  async function retPlain() { return { v: 9 }; }
  log("proto_then_after:" + (await retPlain()).v);
}

// 7. Re-entrancy / deep async chain + GC stress (triggers gen_done reuse across many sizes)
async function f9() {
  async function step(k) {
    if (k <= 0) return 0;
    const a = await Promise.resolve(k);
    const b = await step(k - 1);
    return a + b;
  }
  let sum = 0;
  for (let i = 0; i < 40; i++) sum += await step(12);
  log("deep:" + sum);
}

// 8. Promise.prototype.then mutation must disable is_usual fast path
async function f10() {
  const origThen = Promise.prototype.then;
  let custom = 0;
  Promise.prototype.then = function(a, b) { custom++; return origThen.call(this, a, b); };
  try {
    async function inner() { return 55; }
    const r = await inner();
    log("mut_then:" + r + ":" + (custom > 0));
  } finally {
    Promise.prototype.then = origThen;
  }
}

await f3();
await f4();
await f5();
await f6();
await f7();
await f8();
await f9();
await f10();
for (const l of out) console.log(l);

// 9. Custom own .then on a Promise instance & Promise.resolve with mutated constructor getter
const pOwn = Promise.resolve(123);
let ownCalled = 0;
pOwn.then = function(res) { ownCalled++; res(456); };
const vOwn = await pOwn;
console.log("own_then:" + vOwn + ":" + ownCalled);

// 10. Promise.resolve called with non-object self throws
try { Promise.resolve.call(42, 1); console.log("bad_self:no"); } catch (e) { console.log("bad_self:" + (e instanceof TypeError)); }

// 11. Promise.resolve(x) when Object.prototype.then is installed
let pt2 = 0;
Object.defineProperty(Object.prototype, "then", { configurable: true, value(res) { pt2++; res(777); } });
try {
  const v = await Promise.resolve({ a: 1 });
  console.log("pr_proto_then:" + v + ":" + pt2);
} finally {
  delete Object.prototype.then;
}

// 12. Async generator with direct return (no yield), sync throw
async function* agEmpty() { return 88; }
const e1 = await agEmpty().next();
console.log("ag_empty:" + e1.value + ":" + e1.done);

// 13. Promise.resolve with Promise.prototype.constructor mutated
const origCtor = Promise.prototype.constructor;
const pMutProto = Promise.resolve(12);
Promise.prototype.constructor = function() {};
try {
  const r = Promise.resolve(pMutProto);
  console.log("mut_proto_ctor:" + (r === pMutProto) + ":" + (await r));
} finally {
  Promise.prototype.constructor = origCtor;
}

// 14. Microtask ordering: return await p vs return p (ECMAScript AsyncFunctionAwait vs Resolve)
{
  const ord = [];
  async function retDirect(p) { ord.push("rd0"); return p; }
  async function retAwait(p) { ord.push("ra0"); return await p; }
  const p = Promise.resolve("ok");
  retDirect(p).then(v => ord.push("rd1:" + v));
  retAwait(p).then(v => ord.push("ra1:" + v));
  Promise.resolve().then(() => ord.push("m1")).then(() => ord.push("m2")).then(() => ord.push("m3")).then(() => ord.push("m4"));
  await Promise.resolve(); await Promise.resolve(); await Promise.resolve(); await Promise.resolve(); await Promise.resolve();
  console.log("ord14:" + ord.join(","));
}

// 15. Async generator with overridden next on instance & on prototype
{
  async function* ag15() { yield 1; yield 2; }
  const g = ag15();
  let calls = 0;
  const orig = g.next.bind(g);
  g.next = function() { calls++; return orig(); };
  const xs = [];
  for await (const v of g) xs.push(v);
  console.log("ag15:" + xs.join(",") + ":" + calls);
}

// 16. Async generator throwing inside, caught by for-await try/catch
{
  async function* ag16() { yield 5; throw new Error("ag-boom"); }
  const xs = [];
  try {
    for await (const v of ag16()) xs.push(v);
  } catch (e) {
    xs.push("err:" + e.message);
  }
  console.log("ag16:" + xs.join(","));
}

// 17. Async generator with yield of a Promise (must await yielded promise!)
{
  async function* ag17() { yield Promise.resolve(101); yield Promise.reject(new Error("yrej")); }
  const g = ag17();
  const r1 = await g.next();
  let r2 = "none";
  try { await g.next(); } catch (e) { r2 = e.message; }
  console.log("ag17:" + r1.value + ":" + r1.done + ":" + r2);
}

// 18. Pending promise adopted by async function return vs await
{
  let res;
  const pending = new Promise(r => { res = r; });
  async function f() { return pending; }
  async function g() { return await pending; }
  const ord = [];
  const pf = f(); const pg = g();
  pf.then(v => ord.push("f:" + v));
  pg.then(v => ord.push("g:" + v));
  res(77);
  await Promise.all([pf, pg]);
  await Promise.resolve(); await Promise.resolve();
  console.log("pend18:" + ord.join(","));
}

// 19. Sync iterator consumed by for-await (sync_go path)
{
  const arr = [Promise.resolve("a"), "b", Promise.resolve("c")];
  const out = [];
  for await (const x of arr) out.push(x);
  console.log("sync19:" + out.join(","));
}

// 20. Promise.resolve() with 0 args vs undefined, and checked with custom Promise.prototype.then!
{
  const orig = Promise.prototype.then;
  let hits = 0;
  Promise.prototype.then = function(a, b) { hits++; return orig.call(this, a, b); };
  try {
    const p = Promise.resolve();
    const x = await p;
    console.log("pr20:" + x + ":" + (hits > 0));
  } finally {
    Promise.prototype.then = orig;
  }
}
