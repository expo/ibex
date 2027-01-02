// What a build with -DLOSSES counts. tools/training.py makes the notes of this program without LOSE and then runs it with LOSE=1: then each place here gets values that the notes know nothing
// of. Without LOSE it is a plain program, and prints the same as Node.
const other = process.env.LOSE === '1';
const say = (...x) => console.log(x.map((y) => typeof y === 'bigint' ? y + 'n' : Object.is(y, -0) ? '-0' : typeof y === 'object' && y ? JSON.stringify(y, (k, v) => typeof v === 'bigint' ? v + 'n' : v) : String(y)).join(' '));

// ---- each kind of value, put into a property, an element, a Map, a global and out of an operation
class Point { constructor(x, y) { this.x = x; this.y = y } sum() { return this.x + this.y } }
class Line { constructor(a) { this.from = a } }
class Circle { constructor(a) { this.round = a } }
const kinds = [
  () => 1, () => -7, () => 2.5, () => NaN, () => -0, () => 1e300, () => Infinity, () => -Infinity, () => 5e-324, () => 4294967296,
  () => 'text', () => 'über', () => 12345678901234567890n, () => true, () => false, () => null, () => undefined,
  () => ({ a: 1 }), () => ({ b: 2, c: 3 }), () => [1, 2], () => ['x'], () => new Map([[1, 2]]), () => new Set([3]), () => new Point(1, 2), () => new Line(3), () => new Circle(4),
  () => (x) => x + 1, () => Point, () => new Uint8Array(3), () => new Error('e'), () => Object.freeze({ a: 5 }), () => Object.freeze([1, 2, 3]), () => Symbol.iterator, () => /x/g, () => new Date(0), () => JSON.parse('{"z":1}'),
];
const many = other ? kinds.length : 1;
// What comes out of here only the notes know: there it was always a number, and nobody can tell from the source that it may be anything.
const hold = JSON.parse('{"v":1}'), key = other ? 'v' : 'w';
const through = (x) => { hold[key] = x; return hold.v };
const show = (v) => typeof v === 'function' ? 'function' : typeof v === 'symbol' ? 'symbol' : typeof v === 'object' && v ? Object.prototype.toString.call(v) : typeof v === 'bigint' ? v + 'n' : Object.is(v, -0) ? '-0' : String(v);

// ---- properties, each put where it is seen what it goes into, and before anything else here, while compiled code still runs: a function that got something else goes on in the interpreter
class Held { constructor() { this.int = 1; this.num = 1.5; this.str = 'a'; this.obj = null; this.$any = 1; this.big = 1n; this.yes = true } }
const kept = [];
function put0() { const o = new Held(); kept.push(o); o.int = hold.v; return o }
function put1() { const o = new Held(); kept.push(o); o.num = hold.v; return o }
function put2() { const o = new Held(); kept.push(o); o.$any = hold.v; return o }
function put3() { const r = { int: 1, num: 2.5, str: 'b' }; kept.push(r); r.int = hold.v; return r }
function put4() { const r = { int: 1, num: 2.5, str: 'b' }; kept.push(r); r.num = hold.v; return r }
function put5() { const r = { int: 1, _under: 2.5, str: 'b' }; kept.push(r); r._under = hold.v; return r }
function put6() { const r = [1, 2, 3]; kept.push(r); r[1] = hold.v; return r }
function put7() { const r = new Map([[1, 2]]); kept.push(r); r.set(hold.v, 1); return r }
function put8() { const r = new Map([[1, 2]]); kept.push(r); r.set(1, hold.v); return r }
function put9() { const r = { one: 1, two: 2 }; kept.push(r); r.one = hold.v; return r }
for (const k of other ? [1, 0, 9, 2, 5, 1, 4, 3, 7, 6, 8, 12, 15, 16, 13, 14, 10, 11, 23, 24, 25, 17, 18, 19, 20, 21, 22, 26, 27, 30, 31, 28, 29, 32, 33, 34, 35] : [0, 0, 0]) {
  hold[key] = kinds[k]();
  put0(); put1(); put2(); put3(); put4(); put5(); put6(); put7(); put8();
  if (k > 9 && k < 17) put9();                                    // no number at all
}
let held = ''; for (const o of kept) held += Array.isArray(o) ? o.map(show).join(',') : o instanceof Map ? [...o].map((e) => e.map(show).join(',')).join(' ') : show(o.int) + show(o.num) + show(o.$any) + show(o._under) + show(o.one);
say(held);
hold.v = 1;

const points = []; for (let i = 0; i < 40; i++) points.push(new Point(i, i + 1));
for (let i = 0; i < many; i++) { const p = points[i]; p.x = through(kinds[i]()); points[i].y = i }
let text = ''; for (const p of points) text += show(p.x) + ',' + show(p.y) + ';';
say(text);

// A place for one value alone, so that each stands in a line of its own.
const one = { first: 1, second: 1, third: 1, fourth: 1, fifth: 1, sixth: 1, seventh: 1, $eighth: 1, _9: 1 };
const names = ['first', 'second', 'third', 'fourth', 'fifth', 'sixth', 'seventh', '$eighth', '_9'];
one.first = through(other ? 12345678901234567890n : 2); one.second = through(other ? NaN : 3); one.third = through(other ? -0 : 4); one.fourth = through(other ? 2.5 : 5); one.fifth = through(other ? 1e21 : 6); one.sixth = through(other ? null : 7);
one.seventh = through(other ? 'a text' : 8); one.$eighth = through(other ? false : 9); one._9 = through(other ? new Point(1, 2) : 10);
say(names.map((n) => show(one[n])).join(' '));
for (let i = 0; i < 5; i++) { one.first = through(i - 2.5); one.second = through(1e10 * i); one.fourth = through(i % 2 ? 2 : -3e9); one.$eighth = through(i % 2 > 0) }
say(show(one.first), show(one.second));

// An object that has lost its form isn't asked again, so each value gets a new one. Groups of values, each with an object, a list, a Map and a Set that come from a place of their own.
const group = (...at) => other ? at.map((i) => kinds[i]) : [() => 1, () => 2];
function into(made, put, values) { let all = ''; for (const v of values) { const o = made(); put(o, through(v())); all += show(o) + ' ' } return all }
const puts = [(o, x) => { o.v = x }, (o, x) => { o[0] = x }, (o, x) => { o.set(x, 1) }, (o, x) => { o.set(1, x) }, (o, x) => { o.add(x) }];
say(into(() => ({ v: 1, w: 2 }), puts[0], group(0, 1, 9)), into(() => ({ v: 1, w: 2 }), puts[0], group(1, 2, 5)), into(() => ({ v: 1, w: 2 }), puts[0], group(3, 5, 1)));
say(into(() => ({ v: 1, w: 2 }), puts[0], group(4)), into(() => ({ v: 1, w: 2 }), puts[0], group(6, 7, 8)), into(() => ({ v: 1, w: 2 }), puts[0], group(12)), into(() => ({ v: 1, w: 2 }), puts[0], group(13, 15)));
say(into(() => ({ v: 1, w: 2 }), puts[0], group(14, 16)), into(() => ({ v: 1, w: 2 }), puts[0], group(10, 11)), into(() => ({ v: 1, w: 2 }), puts[0], group(17, 18, 19, 23, 24, 25, 26, 27)), into(() => ({ v: 1, w: 2 }), puts[0], group(17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 30, 31)));
say(into(() => ({ v: 1, w: 2 }), puts[0], group(30, 31)), into(() => ({ v: 1, w: 2 }), puts[0], group(23, 23, 24, 23)), into(() => ({ v: 1, w: 2 }), puts[0], group(32)), into(() => new Line(1), (o, x) => { o.from = x }, group(0, 2, 12, 23, 33)));
say(into(() => [1, 2], puts[1], group(0, 1, 9)), into(() => [1, 2], puts[1], group(2, 3, 4)), into(() => [1, 2], puts[1], group(12)), into(() => [1, 2], puts[1], group(15, 10, 23, 24)), into(() => [1, 2], puts[1], group(17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 30, 31)));
say(into(() => new Map([[1, 2]]), puts[2], group(1, 2, 3)), into(() => new Map([[1, 2]]), puts[2], group(12, 10)), into(() => new Map([[1, 2]]), puts[3], group(1, 2, 3)), into(() => new Map([[1, 2]]), puts[3], group(12, 23, 14)), into(() => new Set([1]), puts[4], group(8, 24, 23)));

// ---- elements, with more kinds than a line has room for
const list = []; for (let i = 0; i < 60; i++) list.push(i);
for (let i = 0; i < many; i++) list[i] = through(kinds[i]());
say(list.map(show).join(' '));
const grid = [[1, 2], [3, 4]]; if (other) { grid[0] = [1.5, 'x']; grid[1][0] = { deep: 1 } }
say(grid.map((r) => r.map(show).join(',')).join(' '));

// ---- Maps and Sets: keys and what they have
const map = new Map(), set = new Set();
for (let i = 0; i < 20; i++) { map.set(i, i * 2); set.add(i) }
for (let i = 0; i < many; i++) { map.set(through(kinds[i]()), i); map.set(i, through(kinds[i]())); set.add(through(kinds[i]())) }
say(map.size, set.size, [...map.keys()].map(show).join(' '), [...map.values()].map(show).join(' '), [...set].map(show).join(' '));

// ---- variables of the program, and what functions take along
let count = 0, last = 1, obj = { n: 1 }, maybe = null;
function step(i) { count += other && i === 3 ? 0.5 : 1; last = through(other ? kinds[i % kinds.length]() : i); if (i > 5) maybe = other ? [i] : { n: i }; return last }
let all = ''; for (let i = 0; i < 40; i++) all += show(step(i)) + ' ';
say(count, show(last), show(maybe), all);
function counter() { let n = 0; return { up: (x) => { n = x; return n }, now: () => n } }
const c = counter(); for (let i = 0; i < 12; i++) c.up(through(other ? kinds[i * 3 % kinds.length]() : i));
say(show(c.now()));

// ---- what operations give
const pick = (o, k) => o[k];
let got = ''; const from = other ? { a: 1, b: 'x', c: 2.5, d: null, e: 7n, f: [1] } : { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 };
for (let i = 0; i < 30; i++) got += show(pick(from, 'abcdef'[i % 6]));
say(got);
const parsed = JSON.parse(other ? '{"a":[1,"x",null,{"q":1}],"b":{"n":1.5}}' : '{"a":[1,2,3,4],"b":{"n":1}}');
let sum = 0; for (const x of parsed.a) sum += typeof x === 'number' ? x : 100; sum += parsed.b.n;
say(sum);

// ---- objects lose their form: a property goes, one comes, they are frozen
const forms = []; for (let i = 0; i < 30; i++) forms.push({ id: i, tag: 't' + i });
if (other) { for (let i = 0; i < 10; i++) delete forms[i].tag; for (let i = 10; i < 20; i++) forms[i]['new' + i] = i; for (let i = 20; i < 25; i++) Object.freeze(forms[i]); Object.defineProperty(forms[26], 'id', { get() { return 26 } }); Object.setPrototypeOf(forms[27], { up: 1 }) }
let sums = 0; for (const f of forms) sums += f.id + (f.tag ? f.tag.length : 0) + Object.keys(f).length;
say(sums);
if (other) { const p = new Point(1, 2); delete p.x; say(show(p.sum())); const q = new Point(3, 4); q.extra = 1; q.x = 'text'; say(show(q.sum())); q['not a word'] = 1; points[0].x = q; points[1].x = Object.freeze(new Line(1)) }
say(show(points[0].x), show(points[1].x));
