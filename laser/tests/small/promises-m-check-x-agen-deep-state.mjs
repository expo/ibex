// When an async generator's `next()` hits stack overflow (`deep()`) inside `gen_run`,
// `x/s/promises.lsr:623-627` (`stream`) forgets to set `g.state = IS_OVER` (`GEN_DONE`), unlike `was/vm/lib_promise.c:289`.
// After the `next()` promise rejects with RangeError, the generator remains in WAITS and yields `2` on the next call instead of `{ value: undefined, done: true }`!
async function* g() {
  yield 1;
  yield 2;
}

async function main() {
  let lo = 10, hi = 10;
  function probe(k) { return k > 0 ? probe(k - 1) : 1; }
  while (true) { try { probe(hi); lo = hi; hi *= 2; } catch { break; } }
  while (lo + 1 < hi) { const mid = (lo + hi) >> 1; try { probe(mid); lo = mid; } catch { hi = mid; } }

  async function testV(depth, pad) {
    const it = g();
    await it.next();
    const callNext = it.next.bind(it, ...new Array(pad));
    let r1;
    function rec(k) {
      if (k > 0) return rec(k - 1);
      r1 = callNext();
    }
    try { rec(depth); } catch { return "sync"; }
    const s1 = await r1.then(v => "ok:" + v.value + ":" + v.done, e => "rej:" + e.name);
    if (!s1.startsWith("rej:")) return s1;
    const s2 = await it.next().then(v => "next:" + v.value + ":" + v.done, e => "next-rej:" + e.name);
    return s1 + " " + s2;
  }

  let a = 0, b = lo;
  while (a + 1 < b) {
    const mid = (a + b) >> 1;
    if ((await testV(mid, 0)) === "sync") b = mid; else a = mid;
  }

  let bad = null;
  for (let d = a; d >= Math.max(0, a - 4) && !bad; d--) {
    for (let pad = 0; pad < 24 && !bad; pad++) {
      const r = await testV(d, pad);
      if (r.startsWith("rej:") && !r.includes("next:undefined:true")) bad = r;
    }
  }
  console.log("bad:", bad);
}
main();
