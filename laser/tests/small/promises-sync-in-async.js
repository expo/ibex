// for await over iterators that aren't async: what is closed, and when. Left out: `next`, `done` and `value` that throw. Node closes the iterator then, which JavaScript doesn't ask for.
const log = []; const L = (...x) => log.push(x.join(" "));
const it = (name, next, more = {}) => ({ [Symbol.iterator]() { return { next, return(v) { L(name, "return", arguments.length, v); return {}; }, ...more }; } });
const bad = { then(a, b) { b("rejected"); } }; const getter = (k, rest) => Object.defineProperty({ ...rest }, k, { get() { throw k + " throws"; } });
const throwing = Promise.resolve(1); Object.defineProperty(throwing, "constructor", { get() { throw "constructor throws"; } });
const run = async (name, x) => { try { let n = 0; for await (const y of x) { L(name, "got", y); if (++n > 1) break; } L(name, "over"); } catch (e) { L(name, "caught", e?.message ?? e); } };
async function main() {
  await run("rejected", it("rejected", () => ({ value: bad, done: false })));
  await run("rejected at end", it("rejected at end", () => ({ value: bad, done: true })));
  await run("constructor", it("constructor", () => ({ value: throwing, done: false })));
  await run("constructor at end", it("constructor at end", () => ({ value: throwing, done: true })));
  await run("break", it("break", () => ({ value: Promise.resolve(3), done: false })));
  await run("return is no object", it("return is no object", () => ({ value: 1, done: false }), { return() { return 7; } }));
  await run("return throws", it("return throws", () => ({ value: bad, done: false }), { return() { throw "from return"; } }));
  await run("no return", it("no return", () => ({ value: 1, done: false }), { return: undefined }));
  try { for await (const y of it("", () => ({ value: 1, done: false }), { return: 5 })) break; } catch (e) { L("return is wrong", e.constructor.name); }
  async function* over(x) { return yield* x; }
  const go = async (name, x, ...steps) => { const g = over(x); for (const [k, v] of steps) try { const r = await g[k](v); L(name, k, r.value, r.done); } catch (e) { L(name, k, "threw", e?.message ?? e); } };
  const one = (more) => it("y", (v) => ({ value: v, done: false }), more);
  await go("no throw", one(), ["next", 1], ["throw", "e"], ["next", 2]);
  await go("throw", one({ throw(v) { L("throw", v); return { value: Promise.reject("in throw"), done: false }; } }), ["next", 1], ["throw", "e"], ["next", 2]);
  await go("throw 2", one({ throw(v) { return { value: Promise.resolve("fine " + v), done: true }; } }), ["next", 1], ["throw", "e"], ["next", 2]);
  await go("return", one({ return(v) { L("return", arguments.length, v); return { value: Promise.reject("in return"), done: false }; } }), ["next", 1], ["return", "e"], ["next", 2]);
  await go("no throw no return", one({ return: undefined }), ["next", 1], ["throw", "e"], ["next", 2]);
  console.log(log.join("\n"));
}
main();
