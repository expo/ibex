// Calls into a built-in and back out through a callback, in every way they can end.
// @ref LLP 0019.003#3-built-in-identity-and-discovery — a suspended caller keeps its module's tables
import assert from 'node:assert';
import { EventEmitter } from 'node:events';
import path from 'node:path';
import { Transform } from 'node:stream';
import util from 'node:util';

const e = new EventEmitter();
let sum = 0;
e.on('throw', v => { if (v % 3 === 0) throw new Error('t' + v); sum += v; });
for (let i = 0; i < 300; i++) {
  try { e.emit('throw', i); } catch (err) { sum += err.message.length; }
}
assert.equal(sum, 30362);

// Unoptimised builds that collect at every allocation allow about 100 levels.
let depth = 0;
e.on('nested', n => { depth++; if (n) e.emit('nested', n - 1); });
e.emit('nested', 50);
assert.equal(depth, 51);
depth = 0;
e.on('endless', () => { depth++; e.emit('endless'); });
assert.throws(() => e.emit('endless'), RangeError);
assert(depth > 50);

// The caller's strings and templates move while the listener allocates.
sum = 0;
e.on('collect', n => {
  const cells = [];
  for (let i = 0; i < 200; i++) cells.push({ i, s: 'x' + i + n });
  sum += cells[199].s.length + path.join('a', 'b' + n).length;
});
for (let i = 0; i < 30; i++) {
  e.emit('collect', i);
  assert.deepEqual({ a: [i, 'after'] }, { a: [i, 'after'] });
}
assert.equal(sum, 310);

sum = 0;
e.on('async', async v => { await null; sum += v; path.basename('/x/' + v); await null; sum++; });
for (let i = 0; i < 100; i++) e.emit('async', i);
await new Promise(resolve => setTimeout(resolve, 5));
assert.equal(sum, 5050);

function* emits() { for (let i = 1; i < 5; i++) yield e.emit('nested', i); }
assert.deepEqual([...emits()], [true, true, true, true]);
assert.equal(util.inspect({ a: { [util.inspect.custom]() { return path.posix.join('q', 'r'); } } }), '{ a: q/r }');

const t = new Transform({
  transform(chunk, _, done) {
    try { e.emit('throw', 3); } catch (err) { done(null, err.message + chunk); }
  },
});
let out = '';
t.on('data', chunk => { out += chunk; });
for (let i = 0; i < 20; i++) t.write('k');
t.end();
await new Promise(resolve => t.on('end', resolve));
assert.equal(out, 't3k'.repeat(20));
console.log('ok');
