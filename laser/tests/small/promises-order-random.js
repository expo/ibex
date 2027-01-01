// Hundreds of async functions, generators, chains and thenables made by chance, but the same each time. What counts is the order of all that they do.
let seed = 1; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
let log = [], sum = 0, count = 0, ids = 0; const show = false;
const L = (...x) => { const s = x.join(" "); for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0; count++; if (show) console.log(s); log.push(s); if (log.length === 200) { console.log("  " + count, sum, log.slice(-3).join(" | ")); log = []; } };
const name = (v) => typeof v === "object" && v !== null ? "then" in v ? "one with then" : Array.isArray(v) ? "[" + v.map(name) + "]" : v instanceof Error ? v.constructor.name + (v.errors ? name(v.errors) : "") : "{" + Object.keys(v).map((k) => k + ":" + name(v[k])) + "}" : typeof v === "function" ? "fn" : String(v);
let later = queueMicrotask, open = 0;
const use = (id, p) => p.then((v) => L(id, "ok", name(v)), (e) => L(id, "no", name(e)));
// Something that can be waited for. d: how deep it may still go.
const make = (d) => { const id = ++ids; const f = d <= 0 ? plain[rnd(plain.length)] : all[rnd(all.length)]; return f(id, d - 1); };
const plain = [(id) => id, () => undefined, (id) => "t" + id, (id) => ({ id }), (id) => [id], (id) => Promise.resolve(id), (id) => new Promise((yes) => yes(id)), (id) => new Promise((yes) => later(() => { L(id, "later"); yes(id); })), (id) => new Promise((_, no) => later(() => no(id)))];
class Mine extends Promise { then(a, b) { L("then of Mine"); return super.then(a, b); } }
const all = [...plain,
  async (id, d) => { L(id, "begins"); try { const v = await make(d); L(id, "got", name(v)); return make(d); } catch (e) { L(id, "caught", name(e)); throw e; } finally { L(id, "ends"); if (rnd(4) === 0) await null; } },
  async (id, d) => { let s = 0; for (let i = rnd(4); i >= 0; i--) { s += (await i) + (await undefined, 1); L(id, "turn", s); } if (rnd(3) === 0) throw s; return s; },
  async (id, d) => { L(id, "throws"); throw id; },
  async (id, d) => make(d), async (id, d) => await make(d),
  (id, d) => ({ then(yes, no) { L(id, "then"); yes(make(d)); no(1); yes(2); } }),
  (id, d) => ({ then(yes, no) { L(id, "then no"); no(id); throw 1; } }),
  (id, d) => ({ then(yes, no) { L(id, "then throws"); throw id; } }),
  (id, d) => ({ then(yes, no) { L(id, "then late"); later(() => { yes(make(d)); yes(1); }); } }),
  (id, d) => ({ get then() { L(id, "get then"); if (rnd(3) === 0) throw id; return rnd(2) ? 5 : (yes) => yes(id); } }),
  (id, d) => Promise.resolve(make(d)).then((v) => { L(id, "a", name(v)); return make(d); }).then((v) => { L(id, "b", name(v)); if (rnd(4) === 0) throw v; return v; }),
  (id, d) => Promise.resolve(make(d)).catch((e) => { L(id, "catch", name(e)); return make(d); }),
  (id, d) => Promise.resolve(make(d)).finally(() => { L(id, "finally"); return make(d); }),
  (id, d) => Promise.all(some(d)), (id, d) => Promise.allSettled(some(d)), (id, d) => Promise.any(some(d)), (id, d) => Promise.race(some(d, 1)),
  (id, d) => Promise.all((function* () { for (let i = rnd(4); i >= 0; i--) { L(id, "asks", i); yield make(d); } })()),
  (id, d) => new Promise((yes, no) => { L(id, "executor"); if (rnd(4) === 0) throw id; yes(make(d)); no(3); }),
  (id, d) => Mine.resolve(make(d)), (id, d) => new Mine((yes) => yes(make(d))).then((v) => v), (id, d) => Mine.all(some(d)),
  (id, d) => { const { promise, resolve, reject } = Promise.withResolvers(); use(id + " twice", promise); later(() => rnd(3) ? resolve(make(d)) : reject(id)); return promise; },
  async (id, d) => { let n = 0; try { for await (const v of gen(id, d)) { L(id, "each", name(v)); if (++n > 2) break; } } catch (e) { L(id, "each caught", name(e)); } return n; },
  async (id, d) => { let n = 0; try { for await (const v of lazy(id, d)) { L(id, "each of", name(v)); if (++n > 2) break; } } catch (e) { L(id, "each of caught", name(e)); } return n; },
  (id, d) => { const g = gen(id, d), k = rnd(3); use(id + ".1", g.next(1)); use(id + ".2", rnd(2) ? g.next(2) : g.throw(id)); if (k) use(id + ".3", k > 1 ? g.next(3) : g.return(rnd(2) ? calm(make(d)) : id)); return g.next(4); },
  async (id, d) => { let n = 0; try { for await (const v of through(id, d)) L(id, "through", name(v), ++n); } catch (e) { L(id, "through no", name(e)); } return n; },
  (id, d) => { const g = through(id, d); for (let i = 0; i < 4; i++) use(id + "." + i, i === 2 ? g.throw(id) : g.next(i)); return g.next(); },
  (id, d) => { const g = gen(id, d); return rnd(2) ? g.return(calm(make(d))) : g.throw(id); },
];
const calm = (p) => { if (p instanceof Promise) p.catch(() => {}); return p; };         // it can take a while until a generator gets to this
const some = (d, least = 0) => Array.from({ length: least + rnd(4) }, () => make(d));
async function* gen(id, d) { try { for (let i = rnd(4); i >= 0; i--) { const got = yield make(d); L(id, "sent", name(got)); if (rnd(3) === 0) await make(d); } return make(d); } finally { L(id, "gen ends"); if (rnd(3) === 0) await 0; } }
// Always up to its end: when `return` goes through a `yield*`, this engine always waited once less than it should. That lies outside of this piece, see NOTES.md.
async function* through(id, d) { try { yield* gen(id + "'", d - 1); L(id, "between"); yield* lazy(id + "*", d - 1); } catch (e) { L(id, "through caught", name(e)); } return make(d); }
function* lazy(id, d) { try { for (let i = rnd(3); i >= 0; i--) { L(id, "gives", i); yield make(d); } } finally { L(id, "lazy ends"); } }
// Each kind of `later` for itself: which of a timer and an immediate is first isn't sure in Node.
const ways = [["jobs", queueMicrotask], ["ticks", (f) => process.nextTick(f)], ["timers", (f) => setTimeout(f, 0)], ["immediates", (f) => setImmediate(f)], ["ticks and jobs", (f) => rnd(2) ? process.nextTick(f) : queueMicrotask(f)], ["ticks and timers", (f) => rnd(2) ? process.nextTick(f) : setTimeout(f, 0)]];
async function round(s) {
  const [what, f] = ways[s % ways.length]; seed = s * 7919 + 1; later = (g) => { open++; f(() => { open--; g(); }); }; const before = count, l = [];
  for (let i = 0; i < 12; i++) { const id = ++ids, x = make(3); l.push(rnd(2) ? use(id, Promise.resolve(x)) : (async () => { try { L(id, "at last", name(await x)); } catch (e) { L(id, "at last no", name(e)); } })()); }
  for (const p of l) await p;
  while (open) await new Promise((yes) => f(yes));                      // nothing of this round may get into the next one
  console.log(s, what, count - before, sum);
}
async function main() { for (let s = 0; s < 60; s++) await round(s); }
main().then(() => console.log("all", count, sum));
