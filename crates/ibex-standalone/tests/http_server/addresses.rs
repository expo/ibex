//! @ref LLP 0019.003#51-duplex-tcp — use real loopback sockets and
//! deterministic lookups in both source and packaged applications.
use super::check_http_client;

// @ref LLP 0019.003#5-http-server — abort cancels a pending bind or drains an active listener.
#[test]
fn listen_options_and_cancellation() {
    check_http_client(
        "listen_options.mjs",
        r#"
import assert from "node:assert/strict";
import http from "node:http";
import net from "node:net";
import {once, getEventListeners} from "node:events";
const host = "127.0.0.1";
const guard = setTimeout(() => { throw Error("server did not close"); }, 7000);
for (const transport of [net, http]) {
  const server = transport.createServer();
  assert.throws(() => server.listen({port:0, signal:{}}), {code:"ERR_INVALID_ARG_TYPE"});
  for (const before of [true, false]) {
    const ac = new AbortController();
    if (before) ac.abort();
    const closed = once(server, "close");
    server.listen({port:0, host, signal:ac.signal}, () => assert.fail("cancelled listen"));
    assert.equal(server.address(), null);
    ac.abort();
    await closed;
    assert.equal(server.listening, false);
    assert.equal(getEventListeners(ac.signal, "abort").length, 0);
  }
  const old = new AbortController();
  const reusable = transport.createServer();
  reusable.listen({port:0, host, signal:old.signal, backlog:16, ipv6Only:false});
  await once(reusable, "listening");
  await new Promise(resolve => reusable.close(resolve));
  assert.equal(getEventListeners(old.signal, "abort").length, 0);
  await new Promise(resolve => reusable.listen(0, host, 32, resolve));
  old.abort();
  assert.equal(reusable.address().address, host);
  const other = transport.createServer();
  const failed = once(other, "error");
  const port = reusable.address().port;
  other.listen({port, host, backlog:8});
  const [err] = await failed;
  assert.equal(err.code, "EADDRINUSE");
  assert.equal(err.port, port);
  assert.equal(err.address, host);
  await new Promise(resolve => reusable.close(resolve));
}
const controller = new AbortController();
const server = http.createServer((req, res) => {
  res.setHeader("Connection", "close");
  controller.abort();
  assert.equal(server.listening, false);
  setImmediate(() => res.end("drained"));
});
server.listen({host, port:0, signal:controller.signal, backlog:32, application:true});
await once(server, "listening");
const closed = once(server, "close");
const reply = await fetch("http://127.0.0.1:" + server.address().port);
assert.equal(await reply.text(), "drained");
await closed;
assert.equal(getEventListeners(controller.signal, "abort").length, 0);
await new Promise(resolve => server.listen(0, 16, resolve));
await new Promise(resolve => server.close(resolve));
clearTimeout(guard);
console.log("ok");
"#,
        "ok\n",
    );
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
#[test]
fn listen_with_port_reuse() {
    check_http_client(
        "reuse_port.mjs",
        r#"
import assert from "node:assert/strict";
import net from "node:net";
import http from "node:http";
import {once} from "node:events";
const opts = {port:0, host:"127.0.0.1", reusePort:true};
for (const transport of [net, http]) {
  const first = transport.createServer();
  if (process.platform === "darwin") {
    first.listen(opts);
    const [err] = await once(first, "error");
    assert.equal(err.code, "ENOTSUP");
    assert.equal(err.errno, -45);
    assert.equal(err.syscall, "listen");
    assert.equal(err.address, opts.host);
    assert.equal(first.listening, false);
    continue;
  }
  first.listen(opts);
  await once(first, "listening");
  const second = transport.createServer();
  second.listen({...opts, port:first.address().port});
  await once(second, "listening");
  assert.deepEqual(first.address(), second.address());
  await Promise.all([first,second].map(server => new Promise(resolve => server.close(resolve))));
}
console.log("ok");
"#,
        "ok\n",
    );
}

#[test]
fn address_and_rule_round_trip() {
    check_http_client(
        "net_addresses.mjs",
        r#"
import assert from "node:assert/strict";
import {BlockList, SocketAddress} from "node:net";
const v6 = SocketAddress.parse("[::ffff:7f00:1]:8080");
assert.ok(SocketAddress.isSocketAddress(v6));
assert.deepEqual(v6.toJSON(),{address:"::ffff:127.0.0.1",family:"ipv6",port:8080,flowlabel:0});
assert.equal(SocketAddress.parse("192.168.257:1").address,"192.168.1.1");
assert.equal(SocketAddress.parse("localhost:80"),undefined);
const addr = new SocketAddress({address:"2001:db8::3",family:"IPv6",flowlabel:42});
const block = new BlockList();
block.addRange("127.0.0.1","127.0.0.10");
block.addSubnet(addr,126);
assert.ok(block.check(v6));
assert.ok(block.check("2001:db8::","ipv6"));
assert.ok(!block.check("2001:db8::4","ipv6"));
const duplicate = new BlockList();
duplicate.fromJSON(JSON.stringify(block));
assert.ok(duplicate.check(v6));
assert.ok(duplicate.check(addr));
assert.throws(()=>block.addSubnet(addr,129),{code:"ERR_OUT_OF_RANGE"});
assert.throws(()=>new SocketAddress({port:65536}),{code:"ERR_SOCKET_BAD_PORT"});
const copy = structuredClone({addr,block,other:block});
assert.ok(BlockList.isBlockList(copy.block));
assert.equal(copy.other,copy.block);
assert.notEqual(copy.block,block);
assert.deepEqual(copy.addr.toJSON(),addr.toJSON());
copy.block.addAddress("10.0.0.2");
assert.ok(block.check("10.0.0.2"));
console.log("ok");
"#,
        "ok\n",
    );
}

#[test]
fn http_data_listener_observes_the_original_request_once() {
    check_http_client(
        "observe.mjs",
        r#"
import assert from "node:assert/strict";
import http from "node:http";
import net from "node:net";

const wire = "POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 5\r\n\r\nhello";
let observed = "", body = "";
const server = http.createServer((req,res)=>{
  req.setEncoding("utf8");
  req.on("data",text=>body+=text);
  req.on("end",()=>{
    assert.equal(observed,wire);
    assert.equal(body,"hello");
    res.end("accepted");
  });
});
server.listen(0,"127.0.0.1",()=>{
  server.on("connection",s=>s.on("data",bytes=>{
    assert.ok(Buffer.isBuffer(bytes));
    observed += bytes.toString();
  }));
  const socket = net.connect(server.address().port,"127.0.0.1");
  socket.write(wire);
  let reply = "";
  socket.on("data",b=>reply+=b);
  socket.on("end",()=>{
    assert.ok(reply.endsWith("accepted"));
    server.close(()=>console.log("ok"));
  });
});
"#,
        "ok\n",
    );
}

#[test]
fn retry_preserves_the_request_body() {
    check_http_client(
        "net_handoff.mjs",
        r#"
import assert from "node:assert/strict";
import {createServer,request} from "node:http";
const attempts = [], failures = [];
const server = createServer((req,res) => {
  let text = "";
  req.setEncoding("utf8");
  req.on("data",s=>text+=s);
  req.on("end",()=>res.end("got "+text));
});
server.listen(0,"127.0.0.1",()=>{
  const port = server.address().port;
  const req = request({
    host:"localhost",port,method:"POST",autoSelectFamily:true,agent:false,
    lookup(host,opts,cb) {
      assert.ok(opts.all);
      setImmediate(()=>cb(null,[{address:"::1",family:6},{address:"::1",family:6},{address:"127.0.0.1",family:4}]));
    },
  },res=>{
    let reply = "";
    res.setEncoding("utf8");
    res.on("data",part=>reply+=part);
    res.on("end",()=>{
      assert.equal(reply,"got abc");
      assert.deepEqual(attempts,[["::1",port,6],["127.0.0.1",port,4]]);
      assert.deepEqual(failures,["::1"]);
      assert.deepEqual(req.socket.autoSelectFamilyAttemptedAddresses,["::1:"+port,"127.0.0.1:"+port]);
      server.close(()=>console.log("ok"));
    });
  });
  req.on("socket",s=>{
    s.on("connectionAttempt",(...event)=>attempts.push(event));
    s.on("connectionAttemptFailed",(ip,p,f,err)=>{
      assert.equal(err.address,ip);
      assert.equal(err.port,p);
      failures.push(ip);
    });
  });
  req.write("ab");
  req.end("c");
});
"#,
        "ok\n",
    );
}

#[test]
fn failed_attempts_keep_the_resolved_addresses() {
    check_http_client(
        "net_refuse.mjs",
        r#"
import assert from "node:assert/strict";
import {createServer,connect} from "node:net";
const server = createServer();
server.listen(0,"127.0.0.1",()=>{
  const port = server.address().port;
  server.close(()=>{
    const seen = [];
    const socket = connect({
      port,host:"test.invalid",autoSelectFamily:true,
      lookup(host,opts,cb) {
        process.nextTick(cb,null,[{address:"127.0.0.1",family:4},{address:"::1",family:6}]);
      }
    });
    socket.on("connectionAttemptFailed",(ip,p,f,e)=>seen.push([ip,e.code]));
    socket.on("error",err=>{
      assert.ok(err instanceof AggregateError);
      assert.equal(err.code,"ECONNREFUSED");
      assert.deepEqual(seen.map(x=>x[0]),["127.0.0.1","::1"]);
      assert.deepEqual(err.errors.map(e=>[e.address,e.code]),seen);
      assert.equal(err.errors[0].message,"connect ECONNREFUSED 127.0.0.1:"+port);
    });
    socket.on("close",hadError=>{
      assert.ok(hadError);
      assert.equal(seen.length,2);
      console.log("ok");
    });
  });
});
"#,
        "ok\n",
    );
}

#[test]
fn blocked_lookup_and_server_peer() {
    check_http_client(
        "net_block.mjs",
        r#"
import assert from "node:assert/strict";
import net,{BlockList} from "node:net";
import http from "node:http";
const blocked = new BlockList();
blocked.addSubnet("127.0.0.0",8);
const server = net.createServer({blockList:blocked},()=>assert.fail("disallowed peer"));
server.listen(0,"127.0.0.1",()=>{
  const port = server.address().port;
  const req = http.request({host:"localhost",port,family:4,
    lookup(name,opts,cb) {cb(null,"127.0.0.1",4)},
    createConnection(opts) {return net.connect({...opts,blockList:blocked})},
  });
  req.on("error",err=>{
    assert.equal(err.code,"ERR_IP_BLOCKED");
    net.connect({host:"127.0.0.1",port}).on("close",()=>{
      server.close(()=>console.log("ok"));
    });
  });
  req.end();
});
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#45-worker-threads — worker startup and return traffic
// both carry the same live rules. Workers require the source loader.
#[cfg(feature = "workers")]
#[test]
fn shared_rules_across_workers() {
    use super::{Command, TempDir, ibex_bin};
    let dir = TempDir::new("shared_rules");
    let path = dir.path().join("worker.mjs");
    std::fs::write(
        &path,
        r#"
import assert from "node:assert/strict";
import {Worker} from "node:worker_threads";
import {BlockList,SocketAddress} from "node:net";
const block = new BlockList(), addr = SocketAddress.parse("[::1]:7");
block.addAddress("127.0.0.1");
const worker = new Worker(`
  const {parentPort,workerData:{a,b,addr}}=require("node:worker_threads");
  const assert=require("node:assert/strict");
  assert.equal(a,b);
  assert.ok(a.check("127.0.0.1"));
  a.addAddress(addr);
  parentPort.on("message",other=>{
    assert.ok(other.check("127.0.0.2"));
    b.addSubnet("10.0.0.1",8);
    parentPort.postMessage({addr,a});
    parentPort.close();
  });
  parentPort.postMessage("ready");
`,{eval:true,workerData:{a:block,b:block,addr}});
worker.on("message",msg=>{
  if (msg==="ready") {
    assert.ok(block.check(addr));
    block.addAddress("127.0.0.2");
    worker.postMessage(block);
  } else {
    assert.deepEqual(msg.addr.toJSON(),addr.toJSON());
    assert.ok(block.check("10.255.255.255"));
    msg.a.addAddress("192.168.1.1");
    assert.ok(block.check("192.168.1.1"));
    console.log("ok");
  }
});
"#,
    )
    .unwrap();
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .current_dir(dir.path())
        .env("IBEX_GC_STRESS", "1")
        .arg(path)
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ok\n");
}

#[test]
fn destroy_from_attempt_listener_stops_fallback() {
    check_http_client(
        "net_cancel.mjs",
        r#"
import assert from "node:assert/strict";
import net from "node:net";
const server = net.createServer(()=>assert.fail("socket connected after destroy"));
server.listen(0,"127.0.0.1",()=>{
  const port = server.address().port;
  const socket = new net.Socket();
  const events = [];
  socket.on("connectionAttempt",ip=>events.push(ip));
  socket.on("connectionAttemptFailed",()=>socket.destroy());
  socket.on("close",()=>{
    assert.deepEqual(events,["::1"]);
    server.close(()=>console.log("ok"));
  });
  socket.connect({port,host:"test.invalid",autoSelectFamily:true,
    lookup(name,options,cb) {
      process.nextTick(cb,null,[{address:"::1",family:6},{address:"127.0.0.1",family:4}]);
    }
  });
});
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — preserve a partial response across next-tick destroy.
#[test]
fn partial_response_signals_an_interruption() {
    check_http_client(
        "net_truncate.mjs",
        r#"
import assert from "node:assert/strict";
import http from "node:http";
let count = 0;
const server = http.createServer((req,res)=>{
  res.writeHead(200,{"Content-Length":5,"Connection":"close"});
  res.write("part");
  process.nextTick(()=>res.socket.destroy());
});
server.listen(0,"127.0.0.1",function download() {
  http.get({host:"127.0.0.1",port:server.address().port}, res=>{
    let text = "", reason;
    res.setEncoding("utf8");
    res.on("data",data=>text+=data);
    res.on("error",err=>reason=err.code);
    res.on("close",()=>{
      assert.equal(text,"part");
      assert.equal(res.complete,false);
      assert.equal(res.aborted,true);
      assert.equal(reason,"ECONNRESET");
      if (++count<6) download();
      else server.close(()=>console.log("ok"));
    });
  });
});
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — the peer waits for the response
// before finishing its upload and half-closing the connection.
#[test]
fn server_parser_survives_early_replies_until_upload_end() {
    check_http_client(
        "parser_lifetime.cjs",
        r#"const assert = require('node:assert/strict');
const http = require('node:http');
const net = require('node:net');
const {once} = require('node:events');
const guard = setTimeout(() => { throw Error('stalled connection'); },10000);
const parsers = new WeakMap();
let freed = 0, ended = 0, closed = 0, cleared = 0;
const server = http.createServer((req,res) => {
  const parser = req.socket.parser;
  assert.equal(parser,parsers.get(req.socket));
  assert.equal(parser.incoming,req);
  req.on('aborted',() => assert.fail('complete upload aborted'));
  req.on('end',() => {
    ended++;
    assert.equal(req.complete,true);
    assert.equal(parser.incoming,req);
    assert.equal(req.trailers.ack,req.url === '/fixed' ? undefined : 'ok');
    process.nextTick(() => { assert.equal(parser.incoming,null); cleared++; });
  });
  res.end('accepted');
});
server.on('connection',socket => {
  const parser = socket.parser;
  assert.equal(parser.socket,socket);
  assert.equal(parser.incoming,null);
  parsers.set(socket,parser);
  const free = parser.free;
  parser.free = function() {
    freed++;
    assert.equal(this.socket,null);
    assert.equal(this.incoming,null);
    this.free = free;
    return free.call(this);
  };
  socket.on('close',() => { assert.equal(socket.parser,null); closed++; });
});
server.listen(0,'127.0.0.1',async () => {
  for (const fixed of [true,false]) {
    const peer = net.connect(server.address().port,'127.0.0.1');
    const done = once(peer,'close');
    let reply = '';
    const body = fixed ? 'Content-Length: 11\r\n\r\nhello' :
      'Transfer-Encoding: chunked\r\n\r\nb\r\nhello';
    peer.write('POST /'+(fixed?'fixed':'trailers')+' HTTP/1.1\r\nHost: localhost\r\n'+body);
    peer.setEncoding('latin1');
    peer.on('data',data => { reply += data; });
    await once(peer,'data');
    peer.end(fixed?' world\r\n':' world\r\n0\r\nAck: ok\r\n\r\n');
    await done;
    assert(reply.endsWith('accepted'));
  }
  server.close(() => {
    clearTimeout(guard);
    assert.deepEqual([freed,ended,closed,cleared],[2,2,2,2]);
    console.log('ok');
  });
});
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#45-worker-threads — both standalone hosts can move
// a listening server and a fresh connection without launching a thread.
#[test]
fn tcp_transfer_on_a_local_port() {
    check_http_client(
        "tcp_transfer.mjs",
        r#"
import assert from "node:assert/strict";
import net from "node:net";
import {once} from "node:events";
import {MessageChannel,receiveMessageOnPort} from "node:worker_threads";
const guard = setTimeout(() => { throw Error("transfer stalled"); }, 8000);
const host = "127.0.0.1";
const {port1,port2} = new MessageChannel();
const server = net.createServer({allowHalfOpen:true,pauseOnConnect:true,noDelay:true,
  keepAlive:true,keepAliveInitialDelay:3600,highWaterMark:8192});
const invalid = {code:"ERR_WORKER_HANDLE_NOT_TRANSFERABLE"};
assert.throws(() => port1.postMessage(server,[server]),invalid);
server.listen(0,host);
await once(server,"listening");
const address = server.address(), bytes = new ArrayBuffer(5);
assert.throws(() => structuredClone(server),{name:"DataCloneError"});
assert.throws(() => port1.postMessage({server,bytes,bad(){}},[bytes,server]),{name:"DataCloneError"});
assert.ok(server.listening);
assert.equal(bytes.byteLength,5);
port1.postMessage({server,same:server,bytes},[server,bytes]);
assert.equal(server.address(),null);
assert.equal(server.listening,false);
assert.equal(bytes.byteLength,0);

// Connect before consuming the port message. A dormant inbox owns the listener.
const client = net.connect(address.port,host);
await once(client,"connect");
const {message} = receiveMessageOnPort(port2);
const moved = message.server;
assert.equal(moved,message.same);
assert.equal(message.bytes.byteLength,5);
assert.deepEqual(moved.address(),address);
assert.ok(moved.allowHalfOpen && moved.pauseOnConnect && moved.noDelay && moved.keepAlive);
assert.equal(moved.keepAliveInitialDelay,3);
assert.equal(moved.highWaterMark,8192);
const [peer] = await once(moved,"connection");
assert.ok(peer.isPaused());
const [copy,alias] = structuredClone([peer,peer],{transfer:[peer]});
assert.equal(copy,alias);
assert.ok(copy instanceof net.Socket && copy.allowHalfOpen);
assert.equal(copy.remotePort,client.localPort);
assert.ok(peer.destroyed && !peer.writable);
assert.equal(peer._handle,null);
const writeError = await new Promise(resolve => peer.write("lost",resolve));
assert.equal(writeError.code,"ERR_STREAM_DESTROYED");
const input = once(copy,"data");
client.write("hello");
const [data] = await input;
assert.equal(data.toString(),"hello");
assert.throws(() => port1.postMessage(copy,[copy]),invalid);
const reply = once(client,"data");
copy.end("ok");
assert.equal((await reply)[0].toString(),"ok");
client.end();
await new Promise(resolve => moved.close(resolve));
port1.close();
port2.close();
clearTimeout(guard);
console.log("ok");
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#45-worker-threads — pass a listener in workerData,
// then send an accepted connection through two ports before serving it.
#[cfg(all(feature = "workers", unix))]
#[test]
fn tcp_transfer_to_an_http_worker() {
    use super::{Command, TempDir, ibex_bin};
    let dir = TempDir::new("http_worker");
    let path = dir.path().join("worker.mjs");
    std::fs::write(
        &path,
        r#"
import assert from "node:assert/strict";
import net from "node:net";
import http from "node:http";
import {once} from "node:events";
import {Worker} from "node:worker_threads";
const guard = setTimeout(() => { throw Error("worker transfer stalled"); }, 10000);
const host = "127.0.0.1";
const front = net.createServer({pauseOnConnect:true});
front.listen(0,host);
await once(front,"listening");
const port = front.address().port;
const worker = new Worker(`
  const {parentPort,workerData:front} = require("node:worker_threads");
  const assert = require("node:assert/strict");
  const http = require("node:http");
  const server = http.createServer((req,res) => res.end(req.url));
  assert.ok(front instanceof require("node:net").Server);
  front.once("connection",socket => {
    parentPort.postMessage(socket,[socket]);
    assert.ok(socket.destroyed);
    front.close();
  });
  parentPort.once("message",socket => {
    server.emit("connection",socket);
    parentPort.close();
  });
`,{eval:true,workerData:front,transferList:[front]});
assert.equal(front.listening,false);
const exit = once(worker,"exit");
worker.once("message",socket => {
  assert.ok(socket instanceof net.Socket);
  worker.postMessage(socket,[socket]);
  assert.ok(socket.destroyed);
});
const response = await new Promise((resolve,reject) => {
  http.get({host,port,path:"/moved",agent:false},resolve).on("error",reject);
});
let body = "";
response.on("data",chunk => { body += chunk; });
await once(response,"end");
assert.equal(body,"/moved");
assert.equal((await exit)[0],0);
clearTimeout(guard);
console.log("ok");
"#,
    )
    .unwrap();
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .current_dir(dir.path())
        .env("IBEX_GC_STRESS", "1")
        .arg(path)
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ok\n");
}

// @ref LLP 0019.003#5-http-server — an alarm from an earlier reply
// must never time out a later request while its handler is active.
#[test]
fn keep_alive_deadline_restarts_after_a_slow_second_response() {
    check_http_client(
        "idle_reuse.mjs",
        r#"
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {connect} from 'node:net';
import {once} from 'node:events';
const guard = setTimeout(() => process.exit(2),8000);
let first, count = 0, sent = false;
const server = createServer({keepAliveTimeout:120,keepAliveTimeoutBuffer:0},(req,res) => {
  assert.equal(req.headers['x-pair'],'a, b');
  assert.deepEqual(req.headersDistinct['x-pair'],['a','b']);
  assert.deepEqual(req.rawHeaders.slice(-4),['X-Pair','a','x-pair','b']);
  if (++count === 1) {
    first = req.socket;
    res.end('first');
  } else {
    assert.equal(req.socket,first);
    assert.equal(req.socket.timeout,0);
    assert.equal(req.url,'/slow?x=%2F');
    setTimeout(() => { sent = true; res.end('second'); },250);
  }
});
server.on('timeout',socket => {
  assert(sent);
  assert.equal(socket,first);
  socket.destroy();
});
server.listen(0,'127.0.0.1');
await once(server,'listening');
const socket = connect(server.address().port,'127.0.0.1');
const send = url => socket.write('GET '+url+' HTTP/1.1\r\nHost: localhost\r\nX-Pair: a\r\nx-pair: b\r\n\r\n');
let wire = '', next = false;
socket.on('data',chunk => {
  wire += chunk.toString();
  if (!next && wire.includes('first')) { next = true; send('/slow?x=%2F'); }
});
send('/');
await once(socket,'close');
assert.equal(count,2);
assert(wire.endsWith('second'));
server.close();
clearTimeout(guard);
console.log('ok');
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — end(buffer) owns the bytes even above
// the high water mark. Check the lifecycle on a reused connection.
#[test]
fn complete_reply_snapshots_the_body_and_preserves_tick_order() {
    check_http_client(
        "complete.cjs",
        r#"const http = require('node:http');
const assert = require('node:assert/strict');
const agent = new http.Agent({keepAlive:true,maxSockets:1});
const events = [];
const server = http.createServer({highWaterMark:128},(req,res) => {
  const log = [];
  events.push(log);
  const bytes = Buffer.alloc(4096, 97);
  req.on('resume',()=>log.push('resume'));
  req.on('end',()=>log.push('end'));
  req.on('close',()=>log.push('closed'));
  res.on('drain',()=>log.push('drain'));
  res.on('finish',()=>log.push('finish'));
  res.on('close',()=>log.push('close'));
  process.nextTick(()=>log.push('before'));
  res.end(bytes,()=>log.push('callback'));
  process.nextTick(value=>log.push(value),'after');
  Promise.resolve().then(()=>log.push('promise'));
  assert.equal(res.writableLength,0);
  assert.equal(res.writableNeedDrain,false);
  assert.equal(res.writableEnded,true);
  assert.equal(res.writableFinished,false);
  bytes.fill(98);
});
server.listen(0,'127.0.0.1',async()=>{
  for(let i=0;i<2;i++)await new Promise((ok,fail)=>{
    http.get({host:'127.0.0.1',port:server.address().port,agent},res=>{
      let body = '';
      res.on('data',b=>{body+=b});
      res.on('end',()=>{assert.equal(body,'a'.repeat(4096));ok()});
    }).on('error',fail);
  });
  agent.destroy();
  const order = ['before','callback','finish','after','resume','close','end','closed','promise'];
  assert.deepEqual(events,[order,order]);
  server.close(()=>console.log('ok'));
});
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — Node 26.7 calls through an overridden
// read even at EOF. Unshift during resume can restore buffered data.
#[test]
fn empty_request_polls_keep_read_hooks_and_close_order() {
    check_http_client(
        "empty-lifecycle.cjs",
        r#"const http = require('node:http');
const assert = require('node:assert/strict');
const agent = new http.Agent({keepAlive:true,maxSockets:1});
let socket;
const traces = [];
const server = http.createServer((req,res)=>{
  socket ??= req.socket;
  assert.equal(req.socket,socket);
  const log = [];
  traces.push(log);
  const parser = req.socket.parser;
  const read = req.read;
  req.read = function(size) {
    log.push('read'+(size??''));
    return read.apply(this,arguments);
  };
  req.on('resume',()=>{
    log.push('resume');
    if(req.url==='/unshift'){
      req.unshift(Buffer.from('x'));
      const b=req.read(1);
      log.push('unshift:'+b);
    }
  });
  req.on('end',()=>{
    log.push('end');
    assert.equal(req.signal.aborted,false);
    assert.equal(req.destroyed,false);
    assert.equal(parser.incoming,req);
    process.nextTick(()=>{
      log.push('destroyed:'+req.destroyed+' closed:'+req.closed);
      assert.equal(parser.incoming,null);
      process.nextTick(()=>log.push('closed:'+req.closed));
    });
  });
  req.on('close',()=>{
    log.push('close:'+req.listenerCount('end'));
    assert.equal(req.closed,true);
    assert.equal(req.signal.aborted,false);
  });
  res.on('finish',()=>log.push('finish'));
  res.on('close',()=>log.push('reply'));
  if(req.url==='/custom'){
    req._destroy=(e,cb)=>{log.push('custom');cb(e)};
  }
  if(req.url==='/read')req.resume();
  res.end('ok');
});
server.listen(0,'127.0.0.1',async()=>{
  for(const path of ['/','/unshift','/custom','/read'])await new Promise((ok,fail)=>{
    http.get({host:'127.0.0.1',port:server.address().port,agent,path},res=>{
      res.resume();res.once('end',ok);
    }).on('error',fail);
  });
  agent.destroy();
  const reads = ['finish','read','read0','resume'];
  const tail = ['read','read0','reply','end'];
  const closed = ['destroyed:true closed:false','closed:true','close:2'];
  assert.deepEqual(traces,[
    [...reads,...tail,...closed],
    [...reads,'read1','unshift:x',...tail,...closed],
    [...reads,...tail,'custom','destroyed:true closed:true','close:2','closed:true'],
    ['read0','resume','read','read0','finish','read','end','reply',...closed],
  ]);
  server.close(()=>console.log('ok'));
});
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — an ignored empty request ends without
// events only while neither message is watched.
#[test]
fn ignored_empty_request_ends_quietly_until_watched() {
    check_http_client(
        "quiet_request",
        r#"
import assert from "node:assert/strict";
import http from "node:http";
import {PassThrough} from "node:stream";
import {once} from "node:events";
import {setTimeout as sleep} from "node:timers/promises";
const guard = setTimeout(() => { throw Error("request stalled"); }, 30000);
const watch = (req, log) => {
  for (const name of ["end", "close"]) req.on(name, () => log.push(name));
};
const flags = req => [req.complete, req.readableEnded, req.destroyed, req.closed, req.readable, req.aborted, req.errored];
const done = [true, true, true, true, false, false, null];
const cases = {
  ignored: [(req, res) => res.end("x"), []],
  headers: [(req, res) => { res.setHeader("X-None", []); res.end("x"); }, []],
  before: [(req, res, log) => { watch(req, log); res.end("x"); }, ["end", "close"]],
  after: [(req, res, log) => { res.end("x"); watch(req, log); }, ["end", "close"]],
  finish: [(req, res, log) => { res.on("finish", () => watch(req, log)); res.end("x"); }, ["end", "close"]],
  close: [(req, res, log) => { res.on("close", () => watch(req, log)); res.end("x"); }, ["end", "close"]],
  tick: [(req, res, log) => { res.end("x"); process.nextTick(() => watch(req, log)); }, ["end", "close"]],
  // As in Node, a listener this late still gets the close event.
  late: [(req, res, log) => {
    res.end("x");
    process.nextTick(() => process.nextTick(() => watch(req, log)));
  }, ["close"]],
  // A pipe that starts between the quiet end and close still finishes.
  latePipe: [(req, res, log) => {
    res.end("x");
    process.nextTick(() => process.nextTick(() => {
      req.pipe(new PassThrough()).on("finish", () => log.push("finish")).resume();
    }));
  }, ["finish"]],
  patched: [(req, res, log) => {
    const {emit} = req;
    req.emit = function (name, ...args) {
      if (name === "end" || name === "close") log.push(name);
      return emit.call(this, name, ...args);
    };
    res.end("x");
  }, ["end", "close"]],
  promise: [async (req, res, log) => {
    res.end("x");
    await 0;
    assert.deepEqual(flags(req), done);
    for await (const chunk of req) log.push(chunk);
  }, []],
};
const seen = {};
const server = http.createServer((req, res) => {
  const name = req.url.slice(1), log = [];
  seen[name] = {req, res, log, parser:req.socket.parser};
  cases[name][0](req, res, log);
}).listen(0, "127.0.0.1");
await once(server, "listening");
const agent = new http.Agent({keepAlive:true, maxSockets:1});
for (const name of Object.keys(cases)) {
  const [res] = await once(http.get({port:server.address().port, host:"127.0.0.1", path:"/" + name, agent}), "response");
  let text = "";
  for await (const chunk of res) text += chunk;
  assert.equal(text, "x", name);
  assert.equal(res.headers["x-none"], undefined);
  assert.equal(typeof res.headers.date, "string", name);
  await sleep(20);
  const {req, res:reply, log, parser} = seen[name];
  assert.deepEqual(log, cases[name][1], name);
  assert.deepEqual(flags(req), done, name);
  assert.equal(req.signal.aborted, false);
  assert.ok(reply.writableFinished && reply.closed, name);
  assert.equal(parser.incoming, null, name);
}
// A method replaced on the prototype still runs for an ignored request.
for (const name of ["resume", "read", "emit"]) {
  const proto = http.IncomingMessage.prototype, own = Object.getOwnPropertyDescriptor(proto, name);
  const original = proto[name];
  let calls = 0;
  proto[name] = function (...args) { if (this.url === "/ignored") calls++; return original.apply(this, args); };
  const [res] = await once(http.get({port:server.address().port, host:"127.0.0.1", path:"/ignored", agent}), "response");
  for await (const chunk of res);
  await sleep(20);
  if (own) Object.defineProperty(proto, name, own); else delete proto[name];
  assert.ok(calls > 0, name);
}
agent.destroy();
await new Promise(resolve => server.close(resolve));
clearTimeout(guard);
console.log("ok");
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — framing and fields belong to one reply.
#[test]
fn pooled_response_fields_do_not_leak_across_custom_replies() {
    check_http_client(
        "field-order.cjs",
        r#"'use strict';
const http = require('node:http');
const assert = require('node:assert/strict');
const agent = new http.Agent({keepAlive:true,maxSockets:1});
let socket;
const log = [];
class Reply extends http.ServerResponse {
  constructor(req,options) {
    super(req,options);
    assert(!this.writableFinished && !this.writableEnded && !this.writableNeedDrain);
  }
}
const server = http.createServer({ServerResponse:Reply},(req,res)=>{
  socket ??= req.socket;
  assert.equal(req.socket,socket);
  assert(res instanceof Reply);
  assert(!req.destroyed && !req.closed && !res.destroyed && !res.closed);
  if(req.url==='/one'){
    res.setHeader('X-Letter',['a','b']);
    res.setHeader('Content-Length','2');
    res.setHeader('x-Skip',[]);
    res.sendDate=false;
  } else if(req.url==='/two'){
    res.setHeader('X-Letter','c');
    res.removeHeader('X-Letter');
    res.removeHeader('Content-Length');
  }
  res.end('ok');
});
server.listen(0,'127.0.0.1',async()=>{
  for(const path of ['/one','/two','/three'])await new Promise((resolve,reject)=>{
    http.get({agent,host:'127.0.0.1',port:server.address().port,path},res=>{
      let text='';
      res.on('data',b=>{text+=b});
      res.on('end',()=>{
        const h=res.headers;
        log.push([text,h['x-letter']||'',h['content-length']||'',h['transfer-encoding']||'',!!h.date,'x-skip' in h]);
        resolve();
      });
    }).on('error',reject);
  });
  agent.destroy();
  server.close(()=>console.log(JSON.stringify(log)));
});
"#,
        concat!(
            r#"[["ok","a, b","2","",false,false],["ok","","","chunked",true,false],"#,
            r#"["ok","","2","",true,false]]"#,
            "\n"
        ),
    );
}

// @ref LLP 0019.003#5-http-server — compare both message types with Node 26.7.
#[test]
fn inherited_field_names_keep_distinct_and_raw_views() {
    let view = r#"[[["a",true,true,true],null,["c, d",true,true,true]],"b",["b"],["c","d"]]"#;
    check_http_client(
        "names.cjs",
        r#"'use strict';
const http = require('node:http');
const assert = require('node:assert/strict');
function view(msg) {
  const h = msg.headers;
  assert.equal(Object.getPrototypeOf(h), Object.prototype);
  const properties = ['constructor','__proto__','x-tag'].map(name=>{
    const d = Object.getOwnPropertyDescriptor(h,name);
    return d && [d.value,d.enumerable,d.writable,d.configurable];
  });
  const i = msg.rawHeaders.indexOf('__proto__');
  assert(i>=0);
  return [properties,msg.rawHeaders[i+1],msg.headersDistinct['__proto__'],msg.headersDistinct['x-tag']];
}
function fields(msg) {
  msg.setHeader('Constructor','a');
  msg.setHeader('__proto__','b');
  msg.setHeader('x-tag',['c','d']);
}
let request;
const server = http.createServer((req,res)=>{
  request = view(req);
  fields(res);
  res.end('ok');
});
server.listen(0,'127.0.0.1',()=>{
  const req=http.request({host:'127.0.0.1',port:server.address().port},res=>{
    console.log(JSON.stringify([request,view(res)]));
    res.resume();
    res.on('end',()=>server.close());
  });
  fields(req);
  req.end();
});
"#,
        &format!("[{view},{view}]\n"),
    );
}

// @ref LLP 0019.003#5-http-server — reading ahead of the application is
// bounded. Its deadline ends with the body, not with the response.
#[test]
fn a_paused_request_keeps_its_body_after_the_reply() {
    check_http_client(
        "paused_body.cjs",
        r#"const assert = require('node:assert/strict');
const http = require('node:http');
setTimeout(()=>process.exit(2),20000).unref();
const got = {};
const server = http.createServer((req,res)=>{
  let bytes = 0;
  const count = chunk=>bytes+=chunk.length;
  if (req.url==='/data') req.on('data',count).pause();
  if (req.url==='/resume') req.resume().pause();
  req.on('end',()=>{ got[req.url] = bytes; if (Object.keys(got).length===3) server.close(); });
  // The body of an untouched request is dropped once the reply is sent.
  res.end('ok',()=>setTimeout(()=>{
    if (req.url!=='/data') req.on('data',count);
    req.resume();
  },20));
});
server.listen(0,'127.0.0.1',async()=>{
  for (const path of ['/data','/resume','/untouched'])
    await fetch('http://127.0.0.1:'+server.address().port+path,{method:'POST',body:'x'.repeat(100000)}).then(r=>r.text());
});
server.on('close',()=>{
  assert.deepEqual(got,{'/data':100000,'/resume':100000,'/untouched':0});
  console.log('ok');
});"#,
        "ok\n",
    );
}

#[test]
fn uploads_read_ahead_within_a_bound() {
    check_http_client(
        "read_ahead.mjs",
        r#"
import assert from "node:assert/strict";
import http from "node:http";
import net from "node:net";
import {once} from "node:events";
import {setTimeout as delay} from "node:timers/promises";
const guard = setTimeout(() => { throw Error("upload stalled"); }, 30000);
const size = 8 << 20;
const handler = async (req, res) => {
  const events = [];
  req.on("aborted", () => events.push("aborted"));
  if (req.url === "/large") {
    // Nothing reads yet, so the peer must be held back.
    let early;
    do {
      early = req.socket.bytesRead;
      await delay(100);
      assert(req.socket.bytesRead < 1 << 20, String(req.socket.bytesRead));
    } while (!early || req.socket.bytesRead !== early);
  }
  let n = 0;
  for await (const chunk of req) n += chunk.length;
  // The whole request arrived in time. Its deadline no longer applies.
  if (req.url === "/slow") await delay(1300);
  res.end(JSON.stringify([n, req.complete, events]));
};
async function send(port, path, head, body) {
  const peer = net.connect({port, host:"127.0.0.1"}).setEncoding("utf8");
  let text = "";
  peer.on("data", chunk => { text += chunk; });
  peer.write(`POST ${path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n${head}\r\n\r\n`);
  peer.write(body);
  await once(peer, "end");
  peer.destroy();
  return text;
}
const fixed = n => `Content-Length: ${n}`;
const tiny = "1\r\nx\r\n".repeat(500) + "0\r\n\r\n";
const deadline = {requestTimeout:1000, headersTimeout:1000, connectionsCheckingInterval:20};
const cases = [
  ["/large", fixed(size), Buffer.alloc(size, 97), size, {}],
  ["/slow", fixed(5), Buffer.from("hello"), 5, deadline],
  ["/chunks", "Transfer-Encoding: chunked", Buffer.from(tiny), 500, {}],
];
for (const [path, head, body, n, options] of cases) {
  const server = http.createServer({highWaterMark:1024, ...options}, handler);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const text = await send(server.address().port, path, head, body);
  assert.match(text, /^HTTP\/1.1 200 OK/, path + text);
  assert(text.includes(JSON.stringify([n, true, []])), path + text);
  await new Promise(resolve => server.close(resolve));
}
clearTimeout(guard);
console.log("ok");
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — the frames that are ready share a turn
// of the event loop, up to the stream's high water mark.
#[test]
fn ready_upload_frames_share_a_turn() {
    check_http_client(
        "upload_turns.mjs",
        r#"
import assert from "node:assert/strict";
import http from "node:http";
import net from "node:net";
import {once} from "node:events";
const guard = setTimeout(() => { throw Error("upload stalled"); }, 30000);
const spin = ms => { const end = performance.now() + ms; while (performance.now() < end); };
const count = 100;
const server = http.createServer({highWaterMark:8}, (req, res) => {
  if (req.url === "/idle") {
    // Nothing reads. Taking ready frames stops at the high water mark.
    let settled = 0;
    const check = setInterval(() => {
      assert(req.readableLength <= 8, String(req.readableLength));
      if (req.readableLength < 8 || ++settled < 5) return;
      clearInterval(check);
      let text = "";
      req.setEncoding("latin1").on("data", s => { text += s; });
      req.on("end", () => res.end(text + req.trailers.last));
    }, 20);
    return;
  }
  // Each delivery is slow, so the next frames wait together. Ticks run
  // between deliveries, not between the frames of one delivery.
  let turns = 0, text = "", open = false;
  req.on("data", chunk => {
    text += chunk.toString("latin1");
    if (open) return;
    open = true;
    process.nextTick(() => { open = false; turns++; spin(20); });
  });
  req.on("end", () => {
    assert(turns < count / 2, `${turns} turns`);
    res.end(text + req.trailers.last);
  });
  spin(200);
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const letters = Array.from({length:count}, (_, i) => String.fromCharCode(97 + i % 26));
for (const path of ["/busy", "/idle"]) {
  const peer = net.connect({port:server.address().port, host:"127.0.0.1"}).setEncoding("utf8");
  let text = "";
  peer.on("data", chunk => { text += chunk; });
  peer.write(`POST ${path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n`
    + letters.map(c => `1\r\n${c}\r\n`).join("") + "0\r\nLast: !\r\n\r\n");
  await once(peer, "end");
  peer.destroy();
  assert(text.endsWith("\r\n\r\n" + letters.join("") + "!"), path + text);
}
await new Promise(resolve => server.close(resolve));
clearTimeout(guard);
console.log("ok");
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — many uploads cannot delay timers.
#[test]
fn upload_bursts_are_bounded() {
    check_http_client(
        "upload_bursts.mjs",
        r#"
import assert from "node:assert/strict";
import http from "node:http";
import net from "node:net";
import {once} from "node:events";
const guard = setTimeout(() => { throw Error("upload stalled"); }, 30000);
const spin = ms => { const end = performance.now() + ms; while (performance.now() < end); };
const listen = async handler => {
  const server = http.createServer(handler).listen(0, "127.0.0.1");
  await once(server, "listening");
  return server;
};
const head = "POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n";

// Every frame takes 0.1 ms, so a turn has time for a few of them and one
// more event, whatever the number of clients.
let frames = 0, most = 0, open = true;
const turn = () => { most = Math.max(most, frames); frames = 0; if (open) setImmediate(turn); };
const server = await listen((req, res) => {
  req.on("data", () => { frames++; spin(0.1); }).on("end", () => res.end());
});
turn();
await Promise.all(Array.from({length:16}, async () => {
  const peer = net.connect(server.address().port, "127.0.0.1");
  peer.write(head + "1\r\nx\r\n".repeat(200) + "0\r\n\r\n");
  await once(peer, "data");
  peer.destroy();
}));
open = false;
assert(most <= 80, `${most} frames in one turn`);
await new Promise(resolve => server.close(resolve));

clearTimeout(guard);
console.log("ok");
"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — a reset does not lose the frames that
// were ready. Workers require the source loader.
#[cfg(feature = "workers")]
#[test]
fn ready_upload_frames_survive_a_reset() {
    use super::{Command, TempDir, ibex_bin};
    let dir = TempDir::new("upload_reset");
    let path = dir.path().join("reset.mjs");
    std::fs::write(
        &path,
        r#"
import assert from "node:assert/strict";
import http from "node:http";
import net from "node:net";
import {once} from "node:events";
import {Worker} from "node:worker_threads";
const guard = setTimeout(() => { throw Error("upload stalled"); }, 30000);
const spin = ms => { const end = performance.now() + ms; while (performance.now() < end); };
const listen = async handler => {
  const server = http.createServer(handler).listen(0, "127.0.0.1");
  await once(server, "listening");
  return server;
};
const head = "POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n";

// The body arrives and the connection breaks while the reader waits and
// the VM is busy. The reader still gets what arrived.
const flags = new Int32Array(new SharedArrayBuffer(4));
const received = Promise.withResolvers();
const server = await listen(req => {
  let text = "";
  req.setEncoding("latin1").on("data", s => { text += s; });
  req.on("error", () => {}).on("close", () => received.resolve([text, req.complete]));
  setTimeout(() => {
    Atomics.store(flags, 0, 1);
    Atomics.notify(flags, 0);
    Atomics.wait(flags, 0, 1, 20000);
    spin(100);
  }, 50);
});
const worker = new Worker(`
  const {workerData:{flags, port, head}} = require("node:worker_threads");
  const peer = require("node:net").connect(port, "127.0.0.1", () => {
    peer.write(head, () => {
      Atomics.wait(flags, 0, 0, 20000);
      peer.write("5\\r\\nhello\\r\\n0\\r\\n\\r\\n");
      setTimeout(() => {
        peer.resetAndDestroy();
        setTimeout(() => { Atomics.store(flags, 0, 2); Atomics.notify(flags, 0); }, 100);
      }, 500);
    });
  });
`, {eval:true, workerData:{flags, port:server.address().port, head}});
assert.deepEqual(await received.promise, ["hello", true]);
await worker.terminate();
await new Promise(resolve => server.close(resolve));
clearTimeout(guard);
console.log("ok");
"#,
    )
    .unwrap();
    let out = crate::compat::trusted(Command::new(ibex_bin()))
        .arg(&path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "ok\n");
}

// @ref LLP 0019.003#5-http-server — requests from one read are handled in
// one turn, whatever the timing of the network thread.
#[test]
fn requests_that_arrive_together_share_a_turn() {
    check_http_client(
        "together.cjs",
        r#"const assert = require('node:assert/strict');
const http = require('node:http');
const net = require('node:net');
const paths = Array.from({length:10},(_,i)=>'/'+i);
let ticks = 0;
const seen = [];
const server = http.createServer((req,res)=>{
  // No tick runs between the handlers, so none of them can close the
  // connection before the others have started.
  seen.push([req.url,ticks]);
  process.nextTick(()=>{ticks++;res.end(req.url)});
});
server.listen(0,'127.0.0.1',()=>{
  const socket = net.connect(server.address().port,'127.0.0.1');
  let text = '';
  socket.setEncoding('latin1').on('data',chunk=>{
    text += chunk;
    if (!text.endsWith('/9')) return;
    assert.deepEqual(seen,paths.map(path=>[path,0]));
    assert.deepEqual(text.match(/\/\d$|\/\d(?=HTTP)/g),paths);
    socket.destroy();
    server.close(()=>console.log('ok'));
  });
  socket.write(paths.map(path=>'GET '+path+' HTTP/1.1\r\nHost: localhost\r\n\r\n').join(''));
});"#,
        "ok\n",
    );
}

// @ref LLP 0019.003#5-http-server — an early reply lets the client send
// more requests. They must not overtake the end of the upload.
#[test]
fn upload_ends_before_the_next_request() {
    check_http_client(
        "upload_order.cjs",
        r#"const assert = require('node:assert/strict');
const http = require('node:http');
const net = require('node:net');
setTimeout(()=>process.exit(2),20000);
const spin = ms => { const end = performance.now()+ms; while (performance.now()<end); };
let log, upload;
const server = http.createServer({highWaterMark:1},(req,res)=>{
  if (req.method==='POST') {
    upload = req;
    req.on('end',()=>{
      assert.equal(req.complete,true);
      assert.deepEqual(req.trailers,{'x-sum':'1'});
      log.push('end');
    });
    req.on('close',()=>log.push('close'));
    if (req.url==='/resume') req.resume();
    if (req.url==='/pause') return req.once('data',()=>{req.pause();res.end('ok')});
  } else log.push(req.url);
  res.end('ok');
});
const get = path => 'GET '+path+' HTTP/1.1\r\nHost: localhost\r\n\r\n';
const cases = [
  // Fewer and more frames than the server reads ahead of the application.
  ['/ignore',12,''],['/ignore',100,''],['/resume',12,''],['/resume',100,''],
  // Two frames for the handler. The others fill the read-ahead window.
  ['/pause',66,''],
  // The server does not read ahead for these.
  ['/resume',12,'Expect: 100-continue\r\n'],
  ['/resume',12,'Connection: Upgrade\r\nUpgrade: x\r\n'],
];
const post = (path,frames,head) => 'POST '+path+' HTTP/1.1\r\nHost: localhost\r\n'+head+
  'Transfer-Encoding: chunked\r\n\r\n'+'1\r\nx\r\n'.repeat(frames)+'0\r\nX-Sum: 1\r\n\r\n';
const paused = [];
const run = async () => {
  for (const [path,frames,head] of cases) for (let i=0;i<20;i++) {
    log = [];
    await new Promise((resolve,reject)=>{
      const socket = net.connect(server.address().port,'127.0.0.1');
      let text = '', sent = false;
      socket.on('error',reject);
      socket.on('data',chunk=>{
        text += chunk;
        const replies = text.split('HTTP/1.1 200').length-1;
        if (replies && !sent) {
          sent = true;
          socket.write(get('/next')+get('/last'));
          // The next request waits for the VM before the reader continues.
          if (path==='/pause') spin(5),upload.resume();
        }
        if (replies===3) socket.destroy(),resolve();
      });
      socket.write(post(path,frames,head));
    });
    assert.deepEqual(log,['end','close','/next','/last'],paused.length+path+frames+head);
  }
};
server.listen(0,'127.0.0.1',async()=>{
  await run();
  // Paused uploads take the half of the budget that is for reading ahead.
  // The server charges at least 4 KiB for each of their frames.
  while (paused.length<80) await new Promise((resolve,reject)=>{
    const socket = net.connect(server.address().port,'127.0.0.1');
    paused.push(socket);
    socket.on('error',reject).once('data',resolve);
    socket.write(post('/pause',100,''));
  });
  await run();
  console.log('ok');
  process.exit();
});"#,
        "ok\n",
    );
}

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
    req=>compose(req,new PassThrough()).on('error',()=>{}).destroy()];
  for (const end of helpers) await run(async({req,reply})=>{
    while (!req.complete) await wait(1);
    await end(req);
    await reply();
    assert.equal(req.destroyed,true);
  });
  // A request that was read to its end keeps its socket.
  const server = http.createServer((req,res)=>{
    const composed = compose(req,new PassThrough()).on('error',()=>{}).resume();
    if (req.url==='/destroy') req.on('end',()=>composed.destroy());
    composed.on('close',()=>res.end(String(req.socket===res.socket)));
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  for (const path of ['/','/destroy']) for (const init of [{},{method:'POST',body:'x'}]) {
    const reply = await fetch('http://127.0.0.1:'+server.address().port+path,init);
    assert.equal(await reply.text(),'true');
  }
  console.log('ok');
  process.exit();
})();"#,
        "ok\n",
    );
}
