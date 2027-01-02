// What asks an async generator while it gives an answer, and all else that can be asked of one before, during and after.
const log = []; const L = (...x) => log.push(x.join(" ")); const use = (k, p) => p.then((r) => L(k, "ok", r && typeof r === "object" ? JSON.stringify(r) : r), (e) => L(k, "no", e?.message ?? e)); const end = async (k) => { for (let i = 0; i < 30; i++) await 0; console.log(k + ": " + log.splice(0).join(", ")); };
const patched = async (f) => { let on = true; Object.defineProperty(Object.prototype, "then", { configurable: true, get() { if (on && "done" in this && "value" in this) { on = false; f(this); } return undefined; } }); };
(async () => {
  for (const how of ["yield", "end", "throw", "return"]) {
    let g; g = (async function* () { L("a"); if (how === "yield") { yield 1; L("b"); yield 2; L("c"); } if (how === "throw") { yield 1; throw 3; } if (how === "return") { yield 1; return 5; } })();
    let asked = 0; patched((r) => { L("then of", r.value, r.done); if (asked++ < 1) { use("inside", g.next()); use("inside 2", how === "return" ? g.return(7) : g.next()); L("asked"); } });
    use(1, g.next()); await end(how); use(2, g.next()); use(3, g.next()); await end(how + " 2"); delete Object.prototype.then;
  }
  { let g; g = (async function* () { yield 1; L("goes on"); await 0; L("after a wait"); yield 2; return 3; })(); patched(() => { use("inside", g.next()); L("asked"); }); use(1, g.next()); await end("a wait inside"); use(2, g.next()); use(3, g.next()); await end("and then"); delete Object.prototype.then; }
  const all = async (k, ...steps) => { const g = (async function* () { try { L("got", yield 1); L("got", yield Promise.resolve(2)); } catch (e) { L("caught", e); yield 8; } finally { L("finally"); yield 9; } return 10; })(); steps.forEach(([w, v], i) => use(i + w, g[w](v))); await end(k); };
  const bad = () => ({ get then() { throw "getter"; } }), no = () => { const p = Promise.reject("rejected"); p.catch(() => {}); return p; }; const N = ["next", "n"], T = ["throw", "t"], R = ["return", "r"];
  await all("next", N, N, N, N, N, N); await all("return first", R, N); await all("throw first", T, N); await all("return later", N, R, N, N); await all("throw later", N, T, N, N, N); await all("return a promise", N, ["return", Promise.resolve("p")], N, N);
  await all("return first a promise", ["return", Promise.resolve("p")], N); await all("return first no", ["return", no()], N, R, T, N); await all("return no", N, ["return", no()], N, N, N); await all("return bad", ["return", bad()], N, ["return", bad()], ["return", 3]); await all("over", N, N, N, N, N, ["return", bad()], ["return", no()], T, ["return", Promise.resolve(1)], N);
  const P = Object.getPrototypeOf(async function* () {}).prototype; for (const x of [undefined, {}, P, (function* () {})()]) for (const w of ["next", "return", "throw"]) await P[w].call(x, 1).then(() => L("fine"), (e) => L(e.constructor.name)); await end("wrong");
  const strange = Promise.resolve(1); Object.defineProperty(strange, "constructor", { get() { throw "constructor"; } }); await all("constructor", N, ["return", strange], N, N); await all("constructor first", ["return", strange], N);
  async function* y() { yield strange; } use("y", y().next()); async function* z() { try { yield bad(); } catch (e) { L("in z", e); yield 3; } } const g = z(); use("z", g.next()); use("z", g.next()); await end("strange");
  async function f() { try { await strange; } catch (e) { L("f", e); } try { await bad(); } catch (e) { L("f", e); } return bad(); } use("f", f()); async function h() { return strange; } use("h", h()); await end("functions");
})();
