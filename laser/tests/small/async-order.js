// In which order asynchronous functions, promises and things with a `then` go on, and what becomes of errors at every place.
const log = [], tick = async (name, n) => { for (let i = 0; i < n; i++) { log.push(name + i); await null; } log.push(name + "."); }, say = x => log.push(String(x));
const usual = Promise.resolve(1), later = new Promise(r => setTimeout(() => r("later"), 2)), thenable = { then(ok) { say("then called"); ok("from then"); } };
const bad = { get then() { say("then asked"); throw new RangeError("no then"); } }, never = { then() { throw new TypeError("then throws"); } }, notone = { then: 5, x: 6 };
class Mine extends Promise { static get [Symbol.species]() { return Promise } } const mine = new Mine(r => r("mine"));
const values = [["number", 1], ["text", "te" + "xt"], ["nothing", undefined], ["usual", usual], ["later", later], ["thenable", thenable], ["bad", bad], ["throws", never], ["not one", notone], ["mine", mine], ["list", [1, 2]], ["rejected", null]];
const make = (k, v) => k === "rejected" ? Promise.reject(new Error("rejected")) : v, show = v => typeof v === "object" && v !== null ? JSON.stringify(v) : String(v);
async function atonce(k, v) { return make(k, v); }
async function waits(k, v) { return show(await make(k, v)); }
async function resolves(k, v) { return show(await Promise.resolve(make(k, v))); }
async function waitsfirst(k, v) { await null; return make(k, v); }
async function catches(k, v) { try { const x = await make(k, v); say("got " + show(x)); return x; } catch (e) { say("caught " + e.message); throw e; } finally { say("finally " + k); await null; } }
async function throws(k, v) { if (k !== "") throw new Error("at once " + k); await v; }
async function nested(k, v) { const a = atonce(k, v), b = waits(k, v); b.catch(() => {}); return [show(await a), await b].join(); }
async function* gen(k, v) { yield make(k, v); const x = yield* [1, make(k, v)]; return make(k, v); }
async function all(k, v) { const l = []; try { for await (const x of gen(k, v)) l.push(show(x)); } catch (e) { l.push(e.message); } return l.join("|"); }
for (const f of [atonce, waits, resolves, waitsfirst, catches, throws, nested, all]) for (const [k, v] of values) {
  log.length = 0; const t = tick("t", 9);
  const p = f(k, v); say("returned " + (p instanceof Promise) + (p === v)); await p.then(x => say("ok " + show(x)), e => say("no " + e.constructor.name + " " + e.message)); await t;
  console.log(f.name, k + ":", log.join(" "));
}
// Reaches its end without waiting, many times, so that the memory of one is used for the next.
const quick = async (a, b) => a + b, slow = async (a, b) => { const c = [a]; await b; return c[0] + b; }; let sum = 0, text = "";
for (let i = 0; i < 3000; i++) { sum += await quick(i, 1); const l = [slow(i, 2), quick(i, 3), slow("x" + i, "y" + i)]; for (const x of l) { const y = await x; if (typeof y === "number") sum += y; else if (i % 500 === 0) text += y; } }
console.log(sum, text);
const deep = async n => n === 0 ? 0 : 1 + await deep(n - 1); console.log(await deep(400)); const thrown = async n => { if (n === 0) throw new Error("deep"); return await thrown(n - 1); }; console.log(await thrown(200).catch(e => e.message));
