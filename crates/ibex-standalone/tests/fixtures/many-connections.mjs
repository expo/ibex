// Servers hold as many connections as Node's, until the application sets a limit.
// @ref LLP 0019.003#5-http-server — no default limit, and maxConnections counts delivered sockets
import assert from 'node:assert';
import http from 'node:http';
import net from 'node:net';
import { once } from 'node:events';

const ask = 'GET / HTTP/1.1\r\nHost: localhost\r\n\r\n';
const makers = {
  // Idle clients must outlast a slow run.
  http: () => http.createServer({ keepAliveTimeout: 0 }, (req, res) => res.end('ok')),
  net: () => net.createServer(c => c.on('error', () => {}).on('data', () => c.write('HTTP/1.1 200 OK\r\n\r\n'))),
};
const errors = [];
async function open(port, count) {
  const live = [];
  for (let left = count; left > 0; left -= 50) {
    await Promise.all(Array.from({ length: Math.min(left, 50) }, () => new Promise(done => {
      const c = net.connect(port, '127.0.0.1', () => c.write(ask));
      c.once('data', () => { live.push(c); done(); }).on('error', e => errors.push(e.code)).on('close', done);
    })));
  }
  return live;
}
const count = server => new Promise((ok, no) => server.getConnections((e, n) => e ? no(e) : ok(n)));
const settled = async (server, n) => { while (await count(server) !== n) await new Promise(r => setTimeout(r, 5)); };

for (const [kind, make] of Object.entries(makers)) {
  // Past the 64 that Ibex.serve allows, and for net past 1,024 sockets waiting to be accepted.
  // Collecting at every allocation makes each connection slow.
  const total = process.env.IBEX_GC_STRESS === '1' ? 70 : kind === 'net' ? 1100 : 300;
  const server = make().listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address();
  let live = await open(port, total);
  assert.strictEqual(live.length, total, `${kind}: ${live.length} of ${total} connected ${errors}`);
  assert.strictEqual(await count(server), total, kind);
  live.forEach(c => c.destroy());
  await settled(server, 0);

  const drops = [];
  server.on('drop', d => drops.push(d));
  server.maxConnections = 10;
  live = await open(port, 30);
  assert.deepStrictEqual([live.length, drops.length, await count(server)], [10, 20, 10], kind);
  const { localPort, remotePort, ...drop } = drops[0];
  assert.strictEqual(localPort, port);
  assert.ok(remotePort > 0);
  assert.deepStrictEqual(drop, { localAddress: '127.0.0.1', localFamily: 'IPv4',
    remoteAddress: '127.0.0.1', remoteFamily: 'IPv4' });

  // A closed connection makes room for another.
  live.splice(0, 4).forEach(c => c.destroy());
  await settled(server, 6);
  live.push(...await open(port, 9));
  assert.deepStrictEqual([live.length, drops.length], [10, 25], kind);
  live.forEach(c => c.destroy());
  await settled(server, 0);

  server.maxConnections = 0;
  assert.strictEqual((await open(port, 3)).length, 0, kind);
  server.maxConnections = null;
  live = await open(port, 3);
  assert.strictEqual(live.length, 3, kind);
  live.forEach(c => c.destroy());
  server.close();
  await once(server, 'close');
}
console.log('ok');
