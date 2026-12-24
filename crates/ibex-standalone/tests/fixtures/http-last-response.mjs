// The loop stays alive until every response is out, even when the server no longer holds it, and then exits.
// @ref LLP 0019.003#4-scheduling — the network thread counts finished responses without waking the loop
import assert from 'node:assert';
import http from 'node:http';

const body = 'x'.repeat(100000), total = 12;
let served = 0, closed = 0, finished = 0, received = 0;
const server = http.createServer((req, res) => {
  served++;
  res.on('close', () => closed++).on('finish', () => finished++);
  if (served === total) { server.close(); server.unref(); }
  // Alternate whole, streamed and late responses.
  if (served % 3 === 0) { res.write(body.slice(1)); setImmediate(() => res.end('x')); }
  else if (served % 3 === 1) setImmediate(() => res.end(body));
  else res.end(body);
});
server.listen(0, '127.0.0.1', () => {
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  const next = () => http.get({ port: server.address().port, host: '127.0.0.1', agent }, res => {
    let size = 0;
    res.on('data', d => { size += d.length; }).on('end', () => {
      assert.strictEqual(size, body.length);
      if (++received < total) next(); else agent.destroy();
    });
  });
  next();
});
process.on('exit', code => {
  assert.deepStrictEqual([code, served, closed, finished, received], [0, total, total, total, total]);
  console.log('ok');
});
