// What a program can change about promises, one after the other, and back again: the quick ways have to notice each time.
const log = []; const L = (...x) => log.push(x.join(" ")); const T = (v) => v === undefined ? "undefined" : JSON.stringify(v); const use = (k, p) => then.call(p, (v) => L(k, "ok", T(v)), (e) => L(k, "no", e?.message ?? T(e)));
const PP = Promise.prototype, then = PP.then, ctor = PP.constructor, resolve = Promise.resolve, species = Object.getOwnPropertyDescriptor(Promise, Symbol.species);
class P extends Promise { static made = 0; constructor(f) { super(f); P.made++; } }
class Point { constructor(x) { this.x = x; } } class Thenable extends Point { then(a) { L("Thenable"); a(this.x); } }
const values = () => [1, "t", null, undefined, { a: 1 }, [1, 2], new Point(3), new Thenable(4), new Uint8Array(2), new Map([[1, 2]]), () => 5, Object.create(null), Promise.resolve(6), P.resolve(7), new Date(0), /x/];
async function everything(k) {
  let n = 0;
  const each = (what, p) => then.call(p, (v) => L(what, n, T(v)), (e) => L(what, n, "no", e?.message ?? T(e)));
  for (const f of [
    () => { for (const v of values()) each("await", (async () => { const r = await v; return typeof r === "function" ? "function" : r; })()); }, () => { each("all", Promise.all(values())); each("race", Promise.race(values())); each("any", Promise.any(values())); each("settled", Promise.allSettled(values())); each("none", Promise.any([])); each("nothing", Promise.all([])); },
    () => { each("then", Promise.resolve(1).then((v) => ({ v })).then((v) => Promise.resolve(v))); each("catch", Promise.reject(2).catch((e) => new Point(e))); each("finally", Promise.resolve(3).finally(() => Promise.resolve(4))); each("finally no", Promise.reject(3).finally(() => 4)); each("no function", Promise.resolve(5).finally(6)); },
    () => { each("P", P.all([1, P.resolve(2)])); each("P then", P.resolve(1).then((x) => x)); each("P finally", P.resolve(1).finally(() => 0)); each("P from", Promise.resolve(P.resolve(8))); L("made", P.made, P.resolve(1).then() instanceof P, Promise.resolve(P.resolve(1)) instanceof P); },
    () => { each("return", (async () => Promise.resolve(9))()); each("return P", (async () => P.resolve(9))()); each("generator", (async () => { const l = []; for await (const x of (async function* () { yield 1; yield Promise.resolve(2); yield new Point(3); return 4; })()) l.push(x); return l; })()); each("list", (async () => { const l = []; for await (const x of [1, Promise.resolve(2), new Point(3), new Thenable(4)]) l.push(x); return l; })()); },
  ]) { try { f(); } catch (e) { L("threw", e?.message ?? e); } for (n = 0; n < 30; n++) await null; n = 0; }
  console.log(k + "\n  " + log.splice(0).join("\n  "));
}
let calls = 0; const counting = function (a, b) { calls++; return then.call(this, a, b); }; const count = () => { L("calls", calls); calls = 0; };
(async () => {
  await everything("as it was");
  PP.then = counting; await everything("then"); count(); PP.then = then; await everything("then is back"); count();
  Object.defineProperty(PP, "then", { configurable: true, get() { calls++; return then; } }); await everything("then is a getter"); count(); Object.defineProperty(PP, "then", { configurable: true, writable: true, enumerable: false, value: then });
  PP.constructor = P; await everything("constructor is P"); PP.constructor = undefined; await everything("constructor is undefined"); PP.constructor = ctor;
  Object.defineProperty(PP, "constructor", { configurable: true, get() { calls++; return ctor; } }); await everything("constructor is a getter"); count(); Object.defineProperty(PP, "constructor", { configurable: true, writable: true, enumerable: false, value: ctor });
  Object.defineProperty(Promise, Symbol.species, { configurable: true, get() { calls++; return P; } }); await everything("species is P"); count(); Object.defineProperty(Promise, Symbol.species, { configurable: true, value: undefined }); await everything("species is undefined"); Object.defineProperty(Promise, Symbol.species, species);
  Promise.resolve = function (x) { calls++; return resolve.call(this, x); }; await everything("resolve"); count(); Promise.resolve = resolve;
  Point.prototype.then = function (a) { calls++; a("point " + this.x); }; await everything("then of Point"); count(); delete Point.prototype.then;
  Array.prototype.then = function (a) { calls++; a(this.length); }; await everything("then of lists"); count(); delete Array.prototype.then;
  Object.prototype.then = undefined; await everything("then of everything is undefined"); delete Object.prototype.then;
  Number.prototype.then = function (a) { a("number"); }; await everything("then of numbers"); delete Number.prototype.then;
  const own = Promise.resolve(1); own.then = function (a, b) { L("its own then"); return then.call(this, a, b); }; use("own", (async () => await own)()); use("own all", Promise.all([own])); use("own resolve", Promise.resolve(own)); use("own return", (async () => own)()); use("own finally", own.finally(() => 1)); await everything("a promise with its own then");
  const other = Promise.resolve(1); other.name = "x"; use("name", (async () => await other)()); Object.setPrototypeOf(other, P.prototype); use("P now", (async () => await other)()); use("P now all", Promise.all([other])); const list = [1]; list.then = (a) => a("list"); use("list", (async () => await list)()); use("list all", Promise.all([list])); const m = new Map(); m.then = (a) => a("map"); use("map", (async () => await m)()); const bytes = new Uint8Array(1); bytes.then = (a) => a("bytes"); use("bytes", (async () => await bytes)()); const f = () => 1; f.then = (a) => a("function"); use("function", (async () => await f)());
  const p = new Proxy({}, { get(t, k) { L("asks", String(k)); return undefined; } }); use("proxy", (async () => { await p; })()); class Q extends Array {} Q.prototype.then = function (a) { a("Q"); }; use("Q", (async () => await new Q(3))()); const o = { a: 1, b: 2 }; use("o", (async () => await o)()); await 0; o.then = (a) => a("o"); use("o then", (async () => await o)()); delete o.then; use("o again", (async () => await o)()); await everything("things with something of their own");
})();
