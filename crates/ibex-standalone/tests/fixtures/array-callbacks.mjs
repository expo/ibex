// The built-in callback loop must match a walk through a proxy, which always takes the slow path.
import assert from "node:assert/strict";
import vm from "node:vm";
const arrays = {
  packed: n => Array.from({length: n}, (_, i) => i), doubles: n => Array.from({length: n}, (_, i) => i + 0.5),
  objects: n => Array.from({length: n}, (_, i) => ({i})), filled: n => { const a = new Array(n); for (let i = 0; i < n; i++) a[i] = i; return a; },
  holes: n => { const a = new Array(n); for (let i = 0; i < n; i += 3) a[i] = i; return a; },
};
const changes = {
  none: () => {}, shrink: (i, a) => { if (i === 70) a.length = 90; }, grow: (i, a) => { if (i === 3) a.push(1); },
  remove: (i, a) => { if (i === 5) delete a[40]; }, collect: i => { if (i % 50 === 0) Array.from({length: 200}, () => ({})); },
};
const key = v => typeof v === "object" && v ? v.i : v;
const calls = {
  forEach: (a, see) => a.forEach(see), map: (a, see) => a.map((v, i) => { see(v, i); return key(v) * 1.5; }), filter: (a, see) => a.filter((v, i) => { see(v, i); return i % 3; }),
  reduce: (a, see) => a.reduce((t, v, i) => { see(v, i); return t + i; }, 0), reduceBare: (a, see) => a.length ? a.reduce((t, v, i) => { see(v, i); return i; }) : 0,
  some: (a, see) => a.some((v, i) => { see(v, i); return i === 600; }), every: (a, see) => a.every((v, i) => { see(v, i); return i !== 600; }),
  find: (a, see) => a.find((v, i) => { see(v, i); return i === 600; }), findIndex: (a, see) => a.findIndex((v, i) => { see(v, i); return i === 600; }),
  findLast: (a, see) => a.findLast((v, i) => { see(v, i); return i === 2; }), miss: (a, see) => a.find((v, i) => { see(v, i); return false; }),
};
for (const [kind, make] of Object.entries(arrays)) for (const n of [0, 1, 63, 64, 65, 256, 257, 1023, 1025, 2100]) {
  for (const [change, act] of Object.entries(changes)) for (const [name, call] of Object.entries(calls)) {
    const run = wrap => {
      const a = make(n), seen = [];
      const result = call(wrap(a), (v, i) => { seen.push(i, key(v)); act(i, a); });
      return [result, seen, a.length];
    };
    assert.deepEqual(run(a => a), run(a => new Proxy(a, {})), `${kind} ${n} ${change} ${name}`);
  }
}
{ const a = arrays.packed(500); assert.throws(() => a.forEach(i => { if (i === 300) throw new RangeError("stop"); }), /stop/); }
// A time limit still stops the loop, both in a callback that loops and in one that does not.
for (const body of ["for (let i = 0; i < 1000; i++);", ""]) {
  const big = new Array(100_000).fill(0), started = performance.now();
  assert.throws(() => vm.runInNewContext(`for (;;) big.forEach(() => { ${body} })`, {big}, {timeout: 50}), {code: "ERR_SCRIPT_EXECUTION_TIMEOUT"});
  assert(performance.now() - started < 5000);
}
console.log("ok");
