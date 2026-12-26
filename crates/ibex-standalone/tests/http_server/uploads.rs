//! @ref LLP 0019.003#5-http-server — the connection and the request after
//! the whole body has arrived.
use super::check_http_client;

// @ref LLP 0019.003#5-http-server — a paused reader does not keep the
// connection busy once the whole body has arrived.
#[test]
fn paused_upload_leaves_the_connection_idle() {
    check_http_client(
        "paused_upload.cjs",
        r#"const assert = require('node:assert/strict');
const {once} = require('node:events');
const http = require('node:http');
const net = require('node:net');
const {PassThrough,Readable,compose,destroy} = require('node:stream');
setTimeout(()=>process.exit(2),20000);
const wait = ms => new Promise(done=>setTimeout(done,ms));
// The handler reads one byte and pauses. The other eleven are there too.
const run = async (action, options) => {
  const log = [];
  const server = http.createServer({highWaterMark:1,...options},(req,res)=>{
    let bytes = 0;
    req.on('data',chunk=>{
      bytes += chunk.length;
      if (bytes===1) req.pause(),server.emit('paused',req,res);
    });
    req.on('end',()=>log.push('end '+bytes+' '+req.trailers['x-sum']));
    req.on('aborted',()=>log.push('aborted')).on('error',()=>{});
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const client = net.connect({port:server.address().port,host:'127.0.0.1',allowHalfOpen:true});
  client.on('error',()=>{});
  client.write('POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n'+
    '1\r\nx\r\n'.repeat(12)+'0\r\nX-Sum: 1\r\n\r\n');
  const [req,res] = await once(server,'paused');
  const reply = async () => {
    res.end('ok');
    assert.match(String((await once(client,'data'))[0]),/^HTTP\/1.1 200/);
  };
  await action({server,client,req,reply,log});
  if (!req.destroyed) {
    assert.deepEqual(log,[]);
    req.resume();
    await once(req,'end');
    assert.deepEqual(log,['end 12 1']);
  }
  client.destroy();
  server.close();
};
(async()=>{
  // The connection is idle, although the application has not read the body.
  await run(async({server,client,reply})=>{
    await reply();
    server.close();
    await Promise.all([once(server,'close'),once(client,'end')]);
  });
  await run(async({req,client,reply})=>{
    await reply();
    client.end();
    await once(req.socket,'close');
  });
  // The whole body arrived in time.
  await run(async({reply})=>{
    await wait(800);
    await reply();
  },{requestTimeout:500,headersTimeout:500,connectionsCheckingInterval:20});
  // A request with unread data still takes its socket with it.
  await run(async({req,client,reply,log})=>{
    await reply();
    while (!req.complete) await wait(1);
    assert.equal(req.socket.isPaused(),false);
    req.destroy();
    await once(client,'end');
    assert.deepEqual(log,['aborted']);
  });
  // The stream helpers leave the socket open for the reply.
  const helpers = [destroy,req=>Readable.toWeb(req).cancel(),
    req=>destroy(Readable.wrap(req).on('error',()=>{})),
    req=>compose(req,new PassThrough()).on('error',()=>{}).destroy()];
  for (const end of helpers) await run(async({req,reply})=>{
    while (!req.complete) await wait(1);
    await end(req);
    await reply();
    assert.equal(req.destroyed,true);
  });
  // A request keeps its socket if it has ended, or if only a wrapper is cancelled.
  const server = http.createServer(async(req,res)=>{
    if (req.url==='/wrap') {
      await Readable.toWeb(new Readable().wrap(req)).cancel();
    } else {
      const composed = compose(req,new PassThrough()).on('error',()=>{}).resume();
      if (req.url==='/destroy') req.on('end',()=>composed.destroy());
      await new Promise(done=>composed.on('close',done));
    }
    res.end(String(req.socket===res.socket));
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  for (const path of ['/','/destroy','/wrap']) for (const init of [{},{method:'POST',body:'x'}]) {
    const reply = await fetch('http://127.0.0.1:'+server.address().port+path,init);
    assert.equal(await reply.text(),'true');
  }
  console.log('ok');
  process.exit();
})();"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — Hyper keeps trailers that arrive after
// the reply until the next request. The upload has to end without one.
#[test]
fn trailers_after_the_reply_end_the_upload() {
    check_http_client(
        "late_trailers.cjs",
        r#"const assert = require('node:assert/strict');
const {once} = require('node:events');
const http = require('node:http');
const net = require('node:net');
const wait = ms => new Promise(done=>setTimeout(done,ms));
const run = async (parts, expected) => {
  const server = http.createServer((req,res)=>{
    let body = '';
    req.on('data',chunk=>{ body += chunk; if (body==='x') res.end('ok'); });
    req.on('end',()=>server.emit('ended',[body,req.rawTrailers])).on('error',()=>{});
    req.on('aborted',()=>server.emit('ended','aborted'));
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const client = net.connect(server.address().port,'127.0.0.1');
  client.on('error',()=>{});
  client.write('POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\n');
  await once(client,'data');
  const ended = once(server,'ended');
  for (const part of parts) { client.write(part); await wait(1); }
  assert.deepEqual((await ended)[0],expected);
  // The connection is idle, so this does not wait for its timeout.
  server.close();
  await once(server,'close');
};
(async()=>{
  setTimeout(()=>process.exit(2),4000);
  const end = '0\r\nX-Sum: 1\r\nx-sum: 2\r\n\r\n', fields = ['X-Sum','1','x-sum','2'];
  await run([end],['x',fields]);
  await run([...'2\r\nyz\r\n'+end],['xyz',fields]);
  // Data that looks like the end is not the end.
  const data = '0\r\nA: 1\r\n\r\n';
  await run(['b\r\n'+data+'\r\n',end],['x'+data,fields]);
  await run(['0\r\nA b: 1\r\n\r\n'],'aborted');
  console.log('ok');
  process.exit();
})();"#,
        "ok\n",
    );
}
