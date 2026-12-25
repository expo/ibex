import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { Readable, Transform } from "node:stream";
const log = []; const tick = () => new Promise(r => setImmediate(r));
// Every mix of queue length, limit, end and reader gives the same reads, events and return values.
for (const hwm of [1, 3, 16]) for (const n of [1, 2, 4, 20]) for (const end of [false, true]) for (const mode of ["readable", "data", "none", "paused"]) {
  let reads = 0; const seen = []; const r = new Readable({ objectMode: true, highWaterMark: hwm, read() { reads++; } });
  for (const e of ["readable", "end", "close", "pause", "resume"]) if (e !== "readable" || mode === "readable") r.on(e, () => seen.push(e[0] + r.readableLength));
  if (mode === "data" || mode === "paused") r.on("data", x => { seen.push(x.i); if (mode === "paused" && x.i === 1) { r.pause(); setImmediate(() => r.resume()); } });
  await tick(); const pushed = []; for (let i = 0; i < n; i++) pushed.push(r.push({ i }) ? 1 : 0); if (end) r.push(null);
  await tick(); if (mode === "readable" || mode === "none") { let x; while ((x = r.read()) !== null) { seen.push(x.i); if (x.i === 1) { r.unshift({ i: 50 }); if (!end) r.push({ i: 60 }); } if (x.i === 50) seen.push("n" + r.readableLength); } }
  await tick(); await tick(); log.push([hwm, n, +end, mode, reads, pushed.join(""), seen.join(" "), r.readableLength, r.readableEnded].join(","));
}
// Iterator: results in order, a rejected value, an early return and concurrent next() calls.
const src = n => new Transform({ objectMode: true, highWaterMark: 4, transform(c, e, cb) { for (let i = 0; i < n; i++) this.push(c + i); cb(); } });
{ const t = src(30); t.end("a"); const got = []; for await (const x of t) got.push(x); log.push(got.join()); }
{ const t = src(30); t.end("b"); const it = t[Symbol.asyncIterator](); const all = await Promise.all(Array.from({ length: 33 }, () => it.next())); log.push(all.map(x => x.value + "" + x.done).join()); }
{ const t = src(9); t.write("c"); for await (const x of t.iterator({ destroyOnReturn: false })) if (x === "c4") break; log.push(t.destroyed + " " + t.readableLength + " " + t.read()); }
{ const r = new Readable({ objectMode: true, read() { } }); r.push(Promise.resolve(1)); r.push(Promise.reject(new Error("no"))); r.push(3); const out = []; try { for await (const x of r) out.push(x); } catch (e) { out.push(e.message); } log.push(out.join() + r.destroyed); }
// Shifting plain, holey, number and mixed arrays around the limits of the fast path.
for (const n of [63, 64, 65, 1022, 1023, 1024, 1025]) for (const [k, mk] of Object.entries({ text: () => Array.from({ length: n }, (_, i) => "v" + i), number: () => Array.from({ length: n }, (_, i) => i + 0.5), holey: () => { const a = Array.from({ length: n }, (_, i) => "v" + i); delete a[n >> 1]; return a; }, object: () => Array.from({ length: n }, (_, i) => ({ i })) })) {
  const a = mk(); let h = 0; const first = a.shift(); for (let i = 0; i < n + 5; i++) { a.push(mk()[i % n]); const x = a.shift(); h = (h * 31 + JSON.stringify(x ?? null).length + (typeof x === "object" ? x.i : 0)) | 0; }
  let holes = 0; for (let i = 0; i < a.length; i++) if (!(i in a)) holes++; log.push([n, k, JSON.stringify(first), h, a.length, holes, JSON.stringify(a.at(-1))].join());
}
if (process.argv.includes("--print")) console.log(log.join("\n"));
// Printed by Node 26.15 for the same lines.
assert.equal(log.length,128);
assert.equal(createHash("sha256").update(log.join("\n")).digest("hex"),"12c1e1f789f7f8af855a974dbd821948fc9b7667273b6f88c68959fbb4109cd4");
console.log("ok");
