const log = [];

async function tick(tag) {
  log.push(tag + ":0");
  await Promise.resolve();
  log.push(tag + ":1");
  await Promise.resolve(42);
  log.push(tag + ":2");
}

async function awaitCatch(p) {
  try {
    const v = await Promise.resolve(p);
    return "OK:" + v;
  } catch (e) {
    return "ERR:" + e;
  }
}

async function testValues() {
  const vals = [];
  vals.push(await Promise.resolve());
  vals.push(await Promise.resolve(42));
  vals.push(await Promise.resolve("hi"));
  vals.push(await Promise.resolve(true));
  vals.push(await Promise.resolve(null));
  vals.push(await Promise.resolve(undefined));
  const obj = { a: 1 };
  vals.push((await Promise.resolve(obj)).a);
  const resP = Promise.resolve("already");
  vals.push(await Promise.resolve(resP));
  let resolvePend;
  const pendP = new Promise(r => { resolvePend = r; });
  Promise.resolve().then(() => resolvePend("pending"));
  vals.push(await Promise.resolve(pendP));
  vals.push(await awaitCatch(Promise.reject("boom")));
  const thenable = { then(r) { log.push("thenable"); r("tb"); } };
  vals.push(await Promise.resolve(thenable));
  class SubP extends Promise {}
  const sp = new SubP(r => r("sub"));
  vals.push(await Promise.resolve(sp));
  let ctorGets2 = 0;
  const ownC2 = Promise.resolve("ownC2");
  Object.defineProperty(ownC2, "constructor", { get() { ctorGets2++; return Promise; }, configurable: true });
  vals.push(await Promise.resolve(ownC2) + ":" + ctorGets2);
  log.push("VALS:" + vals.join(","));
}

async function* genLoop(n) {
  for (let i = 0; i < n; i++) {
    await Promise.resolve();
    yield i;
  }
}

async function shadowTest() {
  const Promise = { resolve(x) { log.push("shadow:" + x); return x + 1; } };
  const r = await Promise.resolve(10);
  log.push("shadowRes:" + r);
}

async function callOne() {
  return await Promise.resolve("ok");
}

async function main() {
  await Promise.all([tick("A"), tick("B")]);
  await testValues();

  const gs = [];
  for await (const x of genLoop(4)) gs.push(x);
  log.push("GEN:" + gs.join(","));

  await shadowTest();

  for (let i = 0; i < 20; i++) await callOne();
  log.push("BEFORE_MUT:" + await callOne());

  const origResolve = Promise.resolve;
  Promise.resolve = function(x) { log.push("CUSTOM_RESOLVE:" + x); return origResolve.call(this, "custom:" + x); };
  log.push("MUT_RESOLVE:" + await callOne());
  Promise.resolve = origResolve;
  log.push("RESTORED_RESOLVE:" + await callOne());

  const origThen = Promise.prototype.then;
  let thenCalls = 0;
  Promise.prototype.then = function(a, b) { thenCalls++; return origThen.call(this, a, b); };
  await callOne();
  Promise.prototype.then = origThen;
  log.push("MUT_THEN:" + (thenCalls > 0));

  const origPromise = globalThis.Promise;
  globalThis.Promise = { resolve(x) { log.push("CUSTOM_GLOBAL:" + x); return origResolve.call(origPromise, "g:" + x); } };
  log.push("MUT_GLOBAL:" + await callOne());
  globalThis.Promise = origPromise;
  log.push("RESTORED_GLOBAL:" + await callOne());

  delete Promise.resolve;
  let delErr = "NONE";
  try { await callOne(); } catch (e) { delErr = e.name; }
  log.push("DEL_ERR:" + delErr);
  Promise.resolve = origResolve;

  console.log(log.join("\n"));
}
main();
