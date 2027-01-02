// What throws in the middle of a call, a `super`, a key, or an iterator, compiled and not, and the values around it that are still needed.
const log = (...a) => console.log(...a.map((x) => typeof x === 'string' ? x : x === undefined ? 'undefined' : JSON.stringify(x)));
const tried = (f, ...a) => { try { return f(...a); } catch (e) { return e instanceof Error ? e.name : { threw: e }; } };
// parents that throw, in every place where a parent is called
class P { constructor(x) { if (x > 2) throw { from: x }; this.x = x; } }
class Q extends P { constructor(x) { const kept = ['kept', x]; try { super(x); } catch (e) { kept.push(e); super(1); } this.kept = kept; } }
class R extends P { constructor(x) { super(x); this.r = 1; } } class S extends R { s = this.r + 1; }
for (let i = 0; i < 5; i++) log(tried(() => new Q(i)), tried(() => new R(i)), tried(() => new S(i)));
// `super` in classes without a parent, in objects, and where the parent is gone
class A { m() { return typeof super.toString + typeof super.none; } static s() { return typeof super.bind + super.name; } has() { return super.hasOwnProperty('x'); } static t() { return tried(() => super.none()); } put() { super.x = 5; return this.x; } }
log(new A().m(), A.s(), new A().has(), A.t(), new A().put(), new A().m.call(null), tried(new A().has, 1));
// keys that are made by the program: once each, in order, and what they throw
const order = []; const key = (k, bad) => ({ toString() { order.push(k); if (bad) throw 'key ' + k; return k; } });
const pr = new Proxy({ a: 1 }, { get(t, k) { order.push('get ' + String(k)); if (k === 'bad') throw 'get'; return t[k]; }, set(t, k, v) { order.push('set ' + String(k)); if (k === 'bad') throw 'set'; t[k] = v; return k !== 'no'; } });
const read = (o, k) => o[k], write = (o, k, v) => { o[k] = v; return v; }, readA = (o) => o.a, writeA = (o, v) => { o.a = v; }, len = (o) => o.length, silent = (o, k, v) => { o[k] = v; };
const plain = { a: 2, get g() { order.push('g'); return this.a; }, set g(v) { order.push('s'); this.a = v; }, get bad() { throw 'getter'; }, set bad(v) { throw 'setter'; } }; for (let i = 0; i < 50; i++) { read(plain, 'a'); write(plain, 'a', i); readA(plain); writeA(plain, 2); len([1]); silent(plain, 'a', 1); }
for (const o of [plain, pr, new Proxy(pr, {}), Object.create(pr), [1, 2], 'text', 5]) for (const k of ['a', 'g', 'bad', key('a'), key('k', 1), Symbol.iterator, 0, 1.5, 'no']) { const r = [tried(read, o, k), tried(write, o, k, 3), tried(silent, o, k, 4)]; log(r.map((x) => typeof x === 'function' ? 'function' : x), order.join()); order.length = 0; }
log(tried(len, pr), tried(readA, pr), tried(writeA, pr, 6), pr.a, tried(len, null), tried(readA), order); for (const bad of [null, undefined]) log(tried(read, bad, key('x')), tried(write, bad, key('y'), 1), order.splice(0));
// `yield*` and `for await` over what can't be gone over, or throws at each step
const steps = (at) => { const s = (n, x) => { order.push(n); if (n === at) throw n; return x; }; return { get [Symbol.iterator]() { return s('get', () => s('open', { get next() { return s('next', (x) => s('call', { get done() { return s('done', false); }, get value() { return s('value', x); } })); }, get return() { return s('return', () => s('close', {})); }, get throw() { return s('throw', undefined); } })); } }; };
function* over(x) { const kept = [1, 2]; try { return yield* x; } catch (e) { yield [kept, e instanceof Error ? e.name : e]; } }
for (const at of ['get', 'open', 'next', 'call', 'done', 'value', 'return', 'close', 'throw', 'none']) { const r = []; for (const end of ['return', 'throw']) { const g = over(steps(at)); const at1 = (f) => r.push(tried(() => { const x = f(); return [x.done, x.value]; })); at1(() => g.next('n1')); at1(() => g.next('n2')); at1(() => g[end]('e')); at1(() => g.next()); } log(at, r, order.splice(0).join()); }
for (const x of [null, undefined, 5, {}, { [Symbol.iterator]: null }, { [Symbol.iterator]: 5 }, { [Symbol.iterator]: () => 5 }, { [Symbol.iterator]: () => ({}) }, { [Symbol.iterator]: () => ({ next: 5 }) }, { [Symbol.iterator]: () => ({ next: () => 5 }) }]) log(tried(() => [...over(x)]));
// a generator with more registers than are kept for the next one, and many that end
function* wide(a) { let b = a + 1, c = b + 1, d = c + 1, e = d + 1, f = e + 1, g = f + 1, h = g + 1, i = h + 1, j = i + 1, k = j + 1, l = k + 1, m = l + 1, n = m + 1, o = n + 1, p = o + 1, q = p + 1; yield a; const r = [b, c, d, e, f, g, h, i, j, k, l, m, n, o, p, q], s = q + 1, t = s + 1, u = t + 1, v = u + 1, w = v + 1, x = w + 1, y = x + 1, z = y + 1; yield r; let aa = z + 1, bb = aa + 1, cc = bb + 1, dd = cc + 1; yield aa + bb + cc + dd; return b + c + d + e + f + g + h + i + j + k + l + m + n + o + p + q + s + t + u + v + w + x + y + z; }
let sum = 0; for (let i = 0; i < 200; i++) { const g = wide(i); g.next(); if (i % 3) g.next(); if (i % 7 === 0) g.return(); for (const x of g) sum += typeof x === 'number' ? x : x.length; } log(sum, [...wide(1)]);
(async () => {
  for (const x of [null, undefined, 5, {}, { [Symbol.asyncIterator]: 5 }, { [Symbol.asyncIterator]: () => 5 }, { [Symbol.asyncIterator]: () => ({}) }, { [Symbol.asyncIterator]: () => ({ next: () => 5 }) }, { [Symbol.iterator]: () => ({ next: () => 5 }) }, { [Symbol.iterator]: () => ({ next: () => ({ get value() { throw 'value'; } }) }) }, { [Symbol.asyncIterator]: () => ({ next: () => Promise.reject('rejects') }) }, [Promise.reject('in a list')]]) {
    const r = []; try { for await (const y of x) r.push(y); } catch (e) { r.push(e instanceof Error ? e.name : e); } async function* g() { yield* x; } try { for await (const y of g()) r.push(y); } catch (e) { r.push(e instanceof Error ? e.name : e); } log('await', r);
  }
  const wideAsync = async (a) => { let b = a + 1, c = b + 1, d = c + 1; await null; const e = [b, c, d]; await e; return [a, b, c, d, e]; }; log(await Promise.all([1, 2, 3].map(wideAsync)));
  const a = async (x) => { if (x) throw new TypeError('t'); await x; throw 'later'; }; log(await Promise.allSettled([a(0), a(1)]).then((l) => l.map((x) => x.reason.name || x.reason)));
})();
