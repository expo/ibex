// One data listener is called directly. Nothing an application can see may change.
// @ref LLP 0019.003#47-node-and-web-streams — delivery without the emitter's argument list
import assert from 'node:assert';
import { EventEmitter } from 'node:events';
import { PassThrough, Readable, Transform, Writable } from 'node:stream';
import { pipeline } from 'node:stream/promises';

const ended = s => new Promise(resolve => s.on('end', resolve));
const letters = opts => Readable.from(['a', 'b', 'c'], { objectMode: false, ...opts });
const source = (list, opts) => new Readable({ ...opts, read() { this.push(list.length ? list.shift() : null); } });

{ // The receiver, the arguments and a listener's own `call` property.
  const s = source(['a', 'b']), seen = [];
  function listener(...args) { seen.push(this === s, args.length, String(args[0])); }
  listener.call = () => assert.fail('own call property used');
  s.on('data', listener);
  await ended(s);
  assert.deepEqual(seen, [true, 1, 'a', true, 1, 'b']);
}
{ // An application may replace emit, add listeners or remove itself while data flows.
  const s = source(['a', 'b', 'c']), names = [], emit = s.emit, seen = [];
  s.emit = function (name, ...args) { names.push(name); return emit.call(this, name, ...args); };
  s.on('data', () => {});
  await ended(s);
  assert.equal(names.filter(n => n === 'data').length, 3);
  const t = source(['a', 'b', 'c']);
  t.once('data', a => { seen.push('once' + a); t.on('data', b => seen.push('on' + b)); });
  await ended(t);
  assert.deepEqual(seen, ['oncea', 'onb', 'onc']);
}
{ // A rejected async listener reaches the stream only when rejections are captured.
  const s = new Readable({ captureRejections: true, read() {} });
  s.push('a');
  s.on('data', async () => { throw new Error('captured'); });
  const err = await new Promise(resolve => s.on('error', resolve));
  assert.equal(err.message, 'captured');
}
{ // A throwing listener stops the read that delivered the chunk.
  const s = new PassThrough();
  s.on('data', () => { throw new Error('listener'); });
  await new Promise(resolve => setImmediate(resolve));
  assert.throws(() => s.write('x'), /listener/);
}
{ // read() may change the queue it is filling.
  let n = 0;
  const s = new Readable({ read() {
    if (n++ === 0) { this.setEncoding('hex'); this.push('ab'); } else this.push(null);
  } });
  assert.equal(s.read(), '6162');
  const u = new Readable({ read() {} });
  u.push('b'); u.push('c');
  u.unshift('a');
  assert.equal(String(u.read(2)), 'ab');
  assert.equal(String(u.read()), 'c');
  assert.equal(u.read(), null);
  assert.equal(u.read(0), null);
}
{ // A pipe can start at any tick after the end, also just before the close event.
  for (let n = 0; n < 6; n++) for (const connect of [pipeline, (s, d) => ended(s.pipe(d))]) {
    const s = source([]), sink = new PassThrough();
    sink.resume();
    await new Promise((resolve, reject) => {
      const start = left => left ? process.nextTick(start, left - 1) : connect(s, sink).then(resolve, reject);
      s.on('end', () => start(n)).resume();
    });
    assert.ok(sink.readableEnded);
  }
}
{ // Sizes, high water marks and the values push() returns.
  const s = new Readable({ highWaterMark: 4, read() {} });
  assert.deepEqual([s.push('ab'), s.push('cd'), s.push('')], [true, false, false]);
  assert.equal(String(s.read(3)), 'abc');
  assert.equal(s.read(3), null);
  assert.equal(s.readableHighWaterMark, 4);
  assert.equal(s.read(9), null);
  assert.equal(s.readableHighWaterMark, 16);
  assert.equal(String(s.read(NaN)), 'd');
  const o = new Readable({ objectMode: true, read() {} });
  o.push(0); o.push({ a: 1 }); o.push('');
  assert.deepEqual([o.read(), o.read(), o.read(), o.read()], [0, { a: 1 }, '', null]);
  s.push(null);
  s.on('error', () => {});
  assert.equal(s.push('late'), false);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(s.errored.code, 'ERR_STREAM_PUSH_AFTER_EOF');
}
{ // A slow sink still pauses its source, and the state view follows it.
  const chunks = [];
  const sink = new Writable({ highWaterMark: 2, write(c, _, done) { chunks.push(String(c)); setImmediate(done); } });
  const upper = new Transform({ transform(c, _, done) { done(null, String(c).toUpperCase()); } });
  await pipeline(letters(), upper, sink);
  assert.equal(chunks.join(''), 'ABC');
  const state = letters()._readableState;
  assert(state.ended === false && state.length === 0 && Array.isArray(state.pipes));
}
{ // Listeners added through the emitter's prototype behave the same.
  const s = source(['a']);
  let got = '';
  EventEmitter.prototype.on.call(s, 'data', c => { got += c; });
  s.resume();
  await ended(s);
  assert.equal(got, 'a');
}
console.log('ok');
