// The VM answers these calls from a variable of the function, or from the clock,
// without entering the shim. Other receivers and changed values must not notice.
import assert from "node:assert";
import os from "node:os";
import path from "node:path";
import {performance as clock} from "node:perf_hooks";
import {Worker, isMainThread, parentPort} from "node:worker_threads";

if (!isMainThread) {
  parentPort.on("message",() => parentPort.postMessage(process.cwd()));
} else {
  const cwd = () => process.cwd(), start = cwd(), {root} = path.parse(start);
  const worker = new Worker(new URL(import.meta.url));
  const ask = () => new Promise(resolve => { worker.once("message",resolve); worker.postMessage(0); });
  for (let i = 0; i < 20; i++) assert.strictEqual(cwd(),start);
  assert.strictEqual(await ask(),start);
  process.chdir(root);
  for (let i = 0; i < 20; i++) assert.strictEqual(cwd(),root);
  assert.strictEqual(await ask(),root);
  assert.throws(() => process.chdir("/no/such/directory"),{code:"ENOENT"});
  assert.strictEqual(cwd(),root);
  process.chdir(start);
  assert.strictEqual(cwd(),start);
  assert.strictEqual(process.cwd.call(null,1,2),start);
  await worker.terminate();

  for (const name of ["platform","arch"]) {
    for (let i = 0; i < 20; i++) assert.strictEqual(os[name](),process[name]);
    assert.strictEqual(`${os[name]}`,process[name]);
    assert.strictEqual(os[name].name,name);
  }

  const now = () => performance.now();
  let last = now();
  for (let i = 0; i < 1000; i++) {
    const next = now();
    assert.ok(typeof next === "number" && next >= last);
    last = next;
  }
  assert.strictEqual(clock,performance);
  const {now:method} = Performance.prototype;
  for (const other of [null,1,"text",{},[],new EventTarget(),Performance.prototype,new Uint8Array(1),() => 1])
    for (let i = 0; i < 3; i++) assert.throws(() => method.call(other),TypeError);
  assert.ok(method.call(performance,1,2) >= last);
  assert.strictEqual(method.name,"now");
  assert.strictEqual(method.length,0);
  assert.deepStrictEqual(Reflect.ownKeys(performance).filter(key => typeof key === "string" && key.includes("@")),[]);
  console.log("ok");
}
