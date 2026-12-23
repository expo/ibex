// Ordinary data and everything else print the same whichever formatter runs.
// @ref LLP 0019.003#3-built-in-identity-and-discovery — `getters` asks for the walk
import assert from 'node:assert';
import util from 'node:util';

const custom = util.inspect.custom;
class Point { constructor() { this.x = 1; this.y = { z: 2 }; } }
class Hooked extends Date { [custom]() { return 'HOOKED'; } }
const cycle = { n: 1 };
cycle.self = { cycle };
const holes = [1, , 3], extra = Object.assign([1], { x: 2 }), sparse = new Map([[1, 1], [2, 2]]);
sparse.delete(1);
const own = new Date(3);
own[custom] = () => 'OWN';
const deep = { a: { b: { c: { d: {} } } }, when: { is: { it: new Date(0) } } };
const values = [
  {}, [], { a: {} }, { a: [1, -0, NaN, 1e21, null, undefined, true] }, [[], [[]], [[[[]]]]], deep,
  { m: new Map([[1, { a: 'b' }]]), s: new Set([[1]]), e: new Map() }, { sparse }, { holes }, { extra },
  { p: new Point() }, cycle, [new Hooked(1)], { own }, { when: new Date(NaN) },
  { q: "it's", o: {} }, { q: 'a\nb', o: {} }, { q: 'tab\t\\', o: {} }, { q: 'é😀', o: {} },
  { 'a-b': {}, 2: 'two', 1: 'one', $ok_1: {} }, { b: 1, 1: 2 }, { [Symbol('s')]: 1, o: {} }, { ['__proto__']: 1, o: {} },
  { n: Object.create(null) }, { f() {}, o: {} }, { r: /x/g, b: 1n, y: Symbol('y') }, { t: new Uint8Array(2) },
  { a: 'x'.repeat(28), b: { c: 'y'.repeat(29) } }, { a: 'x'.repeat(28), b: { c: 'y'.repeat(30) } },
  { a: 'x'.repeat(28), b: { c: 'y'.repeat(31) } }, Array.from({ length: 40 }, (_, i) => ({ i })),
  Object.fromEntries(Array.from({ length: 40 }, (_, i) => ['k' + i, []])),
];
const options = [
  {}, { depth: 0 }, { depth: 1 }, { depth: null }, { breakLength: 30 }, { breakLength: Infinity }, { compact: true },
  { maxArrayLength: 1 }, { maxStringLength: 2 }, { numericSeparator: true }, { customInspect: false }, { colors: true },
];
for (const value of values) for (const option of options)
  assert.strictEqual(util.inspect(value, option), util.inspect(value, { ...option, getters: true }));

assert.strictEqual(util.inspect({ a: { b: [1, 'x'] }, m: new Map([[1, 2]]) }), "{ a: { b: [ 1, 'x' ] }, m: Map(1) { 1 => 2 } }");
assert.strictEqual(util.inspect(deep.a.b.c), '{ d: {} }');
assert.strictEqual(util.inspect([new Hooked(1), own]), '[ HOOKED, OWN ]');
assert.strictEqual(util.inspect({ w: { it: new Date(0) } }, { depth: 0 }), '{ w: [Object] }');

assert.strictEqual(util.inspect({ b: 1, 2: 3, 1: 4 }), "{ '1': 4, '2': 3, b: 1 }");

// util.format reads each argument once and keeps unmatched text.
for (const [args, expected] of [
  [['%s:%d %j', 'a', 42, { x: 1 }], 'a:42 {"x":1}'], [['%s', [1, [2]]], '[ 1, [Array] ]'], [['%d %i %f', -0, '42px', '1.5'], '-0 42 1.5'],
  [['%s %s', 'a'], 'a %s'], [['100%', 'b'], '100% b'], [['%x %% %c|', 1, 'css'], '%x % | css'], [['%s', -0], '-0'],
  [['%s %d', 12n, 5n], '12n 5n'], [['%d', Symbol('q')], 'NaN'], [['', 'a'], ' a'], [['%s%'], '%s%'], [[1, 'b'], '1 b'],
]) assert.strictEqual(util.format(...args), expected);

// Descriptors keep their key order, attributes and identity.
const accessor = { get a() { return 1; }, set a(_) {} };
const data = Object.getOwnPropertyDescriptor(Object.freeze({ v: 1.5 }), 'v');
assert.deepStrictEqual(Object.entries(data), [['value', 1.5], ['writable', false], ['enumerable', true], ['configurable', false]]);
const pair = Object.getOwnPropertyDescriptor(accessor, 'a');
assert.deepStrictEqual(Object.keys(pair), ['get', 'set', 'enumerable', 'configurable']);
assert(pair.get() === 1 && Object.getPrototypeOf(pair) === Object.prototype);
data.value = 2; data.extra = 3; delete data.writable;
assert.deepStrictEqual(Object.getOwnPropertyDescriptor({ v: data }, 'v').value, { value: 2, enumerable: true, configurable: false, extra: 3 });
console.log('ok');
