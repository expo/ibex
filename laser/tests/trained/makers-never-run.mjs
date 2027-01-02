const WORK = [
  ['machine', 'plain', 0, 500], ...['object', 'list', 'text', 'regex', 'big', 'call', 'else'].map(k => ['machine', k, 0, 300]),
  ...['number', 'half', 'nan', 'zero', 'text', 'large', 'gone', 'more'].map(k => ['machine', 'state-' + k, 0, 300]),
  ['mixed', 'plain object state-number state-text list state-gone text state-zero', 0, 800],
  ['build', 'early', 0, 5], ['build', 'escaped', 0, 1], ['build', 'early', -300, 3], ['build', 'instead', 0, 6], ['build', 'instead', 3, 300], ['build', 'either', 0, 300], ['build', 'under', 0, 4], ['build', 'under', -300, 2],
  ['build', 'watched', 0, 300], ['build', 'later', 0, 300],
  ...['add', 'count', 'text', 'both', 'deep', 'none', 'caught', 'thrown', 'n', 'count', 'both', 'deep'].map(k => ['use', k, 0, 40]), ['use', 'n', 1, 2], ['use', 'both', 0, 40], ['use', 'change', 1, 2], ['use', 'count', 0, 300], ['use', 'deep', 0, 9], ['use', 'change', 2, 3], ['use', 'both', 0, 300], ['use', 'big', 0, 3], ['use', 'count', 0, 0],
  ...['plain', 'loc', 'range', 'again', 'hidden', 'fixed'].map(k => ['fill', k, 0, 300]),
];
// Constructors and functions that the training run never came to. What the compiler takes from their code is a guess, and most of it is wrong here.
const out = [];
const say = (...a) => out.push(a.map(x => typeof x === 'bigint' ? x + 'n' : Object.is(x, -0) ? '-0' : x === undefined ? 'undefined' : typeof x === 'function' ? 'function' : typeof x === 'string' ? x : JSON.stringify(x)).join(' '));
const tried = f => { try { return f() } catch (e) { return e.constructor.name + ': ' + e.message } };

// Fields that start with one value and get others.
function State(p) { this.p = p; this.start = 0; this.name = ''; this.open = false; this.next = null; this.list = []; this.last = undefined; this.half = 0.5 }
State.prototype.reset = function (a, b, c, d) { this.start = a; this.name = b; this.open = c; this.next = d; this.last = this.start; return this };
State.prototype.move = function (n) { this.start += n; return this.start };
State.prototype.sum = function () { let s = 0; for (let i = 0; i < 50; i++) s += this.start; return s };
function Machine() { this.state = null; this.pos = 0; this.value = undefined; this.type = 'none' }
Machine.prototype.finish = function (type, value) { this.type = type; this.value = value; this.pos++ };
Machine.prototype.plain = function (i) { this.finish('num', i) };
Machine.prototype.other = function (k) {
  if (k === 'object') return this.finish('object', { a: 1, b: 'two' });
  if (k === 'list') return this.finish('list', [1, 'two', null]);
  if (k === 'text') return this.finish('text', 'long ' + k);
  if (k === 'regex') return this.finish('regex', /a(b)c/g);
  if (k === 'big') return this.finish('big', 12345678901234567890n);
  if (k === 'call') return this.finish('call', () => 7);
  return this.finish(k, null);
};
Machine.prototype.work = function (k, i) {
  if (k === 'plain') { this.plain(i); return typeof this.value === 'number' ? this.value * 2 : -1 }
  if (k.startsWith('state')) return this.inState(k, i);
  const r = this.other(k);
  return [r === undefined, this.type, typeof this.value, this.value === null ? 'null' : Array.isArray(this.value) ? this.value.length : this.value.source || this.value.b || (typeof this.value === 'function' ? this.value() : String(this.value).slice(0, 12))].join();
};
Machine.prototype.inState = function (k, i) {
  const s = this.state || (this.state = new State(this));
  switch (k) {
    case 'state-number': s.reset(i * 3, 'n' + i, true, null); break;
    case 'state-half': s.reset(i + 0.25, 'é' + i, 0, s); break;
    case 'state-nan': s.reset(NaN, '', 'open', { deep: i }); break;
    case 'state-zero': s.reset(-0, 'zero', null, 5); break;
    case 'state-text': s.reset('7', 7, undefined, 'x'); break;
    case 'state-large': s.reset(2 ** 53, 'ŝ', NaN, [i]); break;
    case 'state-gone': delete s.next; break;
    case 'state-more': s.more = i; s.reset(1, 'a', false, s.more); break;
  }
  const n = s.move(1);
  return [Object.is(s.last, -0) ? '-0' : String(s.last), String(n), String(s.sum()).slice(0, 14), String(s.name), String(s.open), s.next === s ? 'self' : JSON.stringify(s.next), 'next' in s, Object.keys(s).join('/')].join();
};

// Constructors that do not simply make their object.
const seen = [];
function Early(a) { seen.push(this); this.a = a; if (a > 2) throw new RangeError('at ' + a); this.b = this.c; this.c = a + 1 }
function Instead(k) { this.k = k; if (k === 1) return { k: 'other', x: 1 }; if (k === 2) return [k]; if (k === 3) return 5; if (k === 4) return function () { return k } }
function Either(a) { if (!(this instanceof Either)) return new Either(a); this.a = a }
function Under(a) { Early.call(this, a); this.d = [a] }
Under.prototype = Object.create(Early.prototype, { constructor: { value: Under, writable: true, configurable: true } });
Under.prototype.all = function () { return Object.keys(this).join() + ':' + this.a + this.c + this.d };
function Watched(a) { this.set = 1; this.start = a; this.end = 0 }
Watched.prototype.size = function () { return this.end - this.start };
function Later(a) { this.a = a; this.b = 0 }
function build(k, i) {
  switch (k) {
    case 'early': return tried(() => { const e = new Early(i); return [e.a, String(e.b), e.c, 'b' in e, e instanceof Early].join() });
    case 'escaped': return seen.map(x => Object.keys(x).join('') + ('b' in x)).join();
    case 'instead': { const x = new Instead(i); return [typeof x, Array.isArray(x), x instanceof Instead, typeof x === 'function' ? x() : JSON.stringify(x)].join() }
    case 'either': return [Either(i).a, new Either(i).a, Either(i) instanceof Either].join();
    case 'under': return tried(() => { const u = new Under(i); return [u.all(), u instanceof Early, u.constructor === Under].join() });
    case 'watched': return (x => [x.start, x.size(), JSON.stringify(x)].join())(new Watched(i));
    case 'watch': { let kept = 0; Object.defineProperty(Watched.prototype, 'start', { get() { return 'kept ' + kept }, set(x) { kept = x + 100 }, configurable: true }); return 'watching' }
    case 'later': return (x => [typeof x.how, x.how ? x.how() : '-', x.b, Object.getPrototypeOf(x) === Later.prototype].join())(new Later(i));
    case 'how': Later.prototype.how = function () { this.b = 'how ' + this.a; return this.a * 2 }; return 'added';
    case 'swap': Later.prototype = { how() { return 'swapped' }, b: 9 }; return 'swapped';
    default: return i & 1;
  }
}

// Functions that say what they give, but give something else in the end.
const box = { n: 1, count() { return this.n }, text() { return 'n' + this.n }, both(k) { return k ? this.count() : this.text() }, deep(k) { return k > 0 ? this.deep(k - 1) : this.count() }, none() { this.n++ }, caught(k) { try { return this.count() } finally { if (k) return 'finally' } }, thrown() { throw new TypeError('thrown') } };
function use(k, i) {
  if (k === 'add') return i + 1;
  if (k === 'count') return box.count() + 1;
  if (k === 'text') return box.text() + 1;
  if (k === 'both') return box.both(i & 1) + 1;
  if (k === 'deep') return box.deep(i) + 1;
  if (k === 'none') return String(box.none()) + box.n;
  if (k === 'caught') return box.caught(i & 1) + 1;
  if (k === 'thrown') return tried(() => box.thrown() + 1);
  if (k === 'change') { box.count = i & 1 ? () => 'changed' : () => ({ valueOf: () => 40 }); return 0 }
  if (k === 'big') { box.count = () => 5n; return tried(() => box.count() + 1) + '|' + (box.count() + 1n) }
  if (k === 'n') { box.n = i & 1 ? 'text' : 1.5; return 0 }
  return 0;
}

// Properties that only unseen code gives to objects: they have a place, but until then nothing may show that.
function node(type) { return { type, start: 0 } }
class Node2 { constructor(type) { this.type = type; this.end = 0 } }
function fill(n, k, i) {
  if (k === 'plain') { n.start = i; return n }
  if (k === 'loc') { n.loc = { line: i }; n.range = [i, i + 1]; return n }
  if (k === 'range') { n.range = [i]; n.loc = null; return n }
  if (k === 'again') { n.loc = 1; delete n.loc; n.range = 2; n.loc = 3; return n }
  if (k === 'hidden') { Object.defineProperty(n, 'loc', { value: 'hidden', enumerable: false }); return n }
  if (k === 'fixed') { Object.freeze(n); try { n.loc = 1 } catch (e) { n = { error: e.constructor.name, ...n } } return n }
  return n;
}
const looks = n => [Object.keys(n).join('/'), 'loc' in n, n.hasOwnProperty('range'), String(n.loc && n.loc.line), JSON.stringify(n), Object.entries({ ...n }).length].join();

for (const [what, k, from, to] of WORK) {
  if (what === 'machine') { const m = new Machine(); for (let i = from; i < to; i++) { const r = m.work(k, i); if (i > to - 4) say(what, k, i, r, m.pos) } }
  if (what === 'mixed') { const m = new Machine(); for (let i = from; i < to; i++) { const l = k.split(' '), r = m.work(l[i % l.length], i); if (i > to - 2 * l.length) say(what, l[i % l.length], i, r) } }
  if (what === 'build') for (let i = from; i < to; i++) { const r = build(k, i); if (i > to - 6) say(what, k, i, r) }
  if (what === 'use') for (let i = from; i < to; i++) { const r = use(k, i); if (i > to - 4) say(what, k, i, r) }
  if (what === 'fill') for (let i = from; i < to; i++) { const a = looks(fill(node('t'), k, i)), b = looks(fill(new Node2('u'), k, i)); if (i > to - 3) say(what, k, i, a, b) }
}
console.log(out.join('\n'));
