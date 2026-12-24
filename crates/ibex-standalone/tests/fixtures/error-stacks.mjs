// A stack is saved as positions and looked up on first read. It must describe
// the moment of capture, however late that read is.
// @ref LLP 0019.003#3-built-in-identity-and-discovery — save positions, not text
import assert from 'node:assert';
import vm from 'node:vm';

const names = e => e.stack.split('\n').slice(1).map(l => /at (?:async )?(new )?([\w.]+) \(/.exec(l)?.slice(1).filter(Boolean).join('').split('.').at(-1));
const line = e => +/:(\d+):\d+\)?$/m.exec(e.stack)[1];
const here = () => { const e = new Error('here'); return e; };
function deep(n) { return n ? deep(n - 1) : new Error('deep'); }

class Base extends Error { constructor(m) { super(m); this.inner = new Error('inner'); } }
class Derived extends Base {}
function makeDerived() { return new Derived('d'); }
const derived = makeDerived();
assert.strictEqual(names(derived)[0], 'makeDerived');
assert.deepStrictEqual(names(derived.inner).slice(0, 3), ['new Base', 'new Derived', 'makeDerived']);

// The limit counts printed frames, and is read at capture.
for (const [limit, frames] of [[0, 0], [1, 1], [3, 3], [10, 10], [25, 25]]) {
  Error.stackTraceLimit = limit;
  const e = deep(40);
  Error.stackTraceLimit = 10;
  assert.strictEqual(e.stack.split('\n').length - 1, frames);
}
Error.stackTraceLimit = 'none';
assert.strictEqual(new Error('x').stack, undefined);
Error.stackTraceLimit = 10;

// Unread stacks survive collections. The header still reflects the first read.
const saved = Array.from({ length: 300 }, (_, i) => deep(i % 5));
let junk;
for (let i = 0; i < 20000; i++) junk = [i, { i }];
for (const [i, e] of saved.entries()) {
  assert.deepStrictEqual(names(e).slice(0, i % 5 + 1), Array(i % 5 + 1).fill('deep'));
  assert.strictEqual(line(e), line(saved[0]));
}

// A wrapper can hide itself and everything above it.
function hidden() { const o = {}; Error.captureStackTrace(o, hidden); return o; }
function caller() { return hidden(); }
assert.strictEqual(names(caller())[0], 'caller');

// Formatters run on the first read, once, with structured frames.
let calls = 0;
const early = deep(2);
Error.prepareStackTrace = (e, sites) => { calls++; return sites.map(s => [s.getFunctionName(), s.isConstructor(), s.getLineNumber() > 0]); };
assert.deepStrictEqual(here().stack[0], ['here', false, true]);
function Made() { this.e = new Error('made'); }
assert.deepStrictEqual(new Made().e.stack[0], ['Made', true, true]);
assert.strictEqual(calls, 2);
assert.strictEqual(early === undefined, false);
Error.prepareStackTrace = undefined;

const assigned = new Error('a');
assigned.stack = 'mine';
assert.strictEqual(assigned.stack, 'mine');

// Async helpers never appear, and script contexts keep their own names.
async function leaf() { await null; return new Error('leaf'); }
assert.strictEqual(names(await leaf())[0], 'leaf');
assert(!/<async|<mod_/.test((await leaf()).stack));
const context = vm.createContext({ make: here });
const inner = vm.runInContext('(function inside() { return new Error("in"); })()', context, { filename: 'ctx.js' });
assert.match(inner.stack, /at inside \(ctx\.js:1:\d+\)/);
assert.strictEqual(names(vm.runInContext('(function inside() { return make(); })()', context))[0], 'here');
assert.strictEqual(names(here())[0], 'here');

// Errors from the engine carry names and positions too.
function engine() { return null.x; }
assert.throws(engine, e => names(e)[0] === 'engine' && /:\d+:\d+\)/.test(e.stack));
console.log('ok');
