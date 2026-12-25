//! @ref LLP 0019.003#47-node-and-web-streams — fetch keeps connections open
//! and reuses them for later requests.
use super::check_http_client;

#[test]
fn a_lost_connection_repeats_only_safe_requests() {
    check_http_client(
        "fetch_repeat.mjs",
        r#"import assert from "node:assert/strict";
import {createServer} from "node:http";
const sockets = [];
let seen = [];
const server = createServer((req,res)=>{
  if (!sockets.includes(req.socket)) sockets.push(req.socket);
  seen.push(sockets.length);
  req.resume().on("end",()=>{
    if (req.url==="/lost") return req.socket.destroy();
    if (req.url==="/brief") res.setHeader("keep-alive","timeout=2");
    if (req.url==="/late") res.setHeader("keep-alive","timeout=3;max=9");
    res.end("x");
  });
});
server.listen(0,"127.0.0.1",async()=>{
  const base = "http://127.0.0.1:"+server.address().port;
  const send = async(method,path)=>{
    const body = method==="POST" || method==="PUT" ? "x" : undefined;
    await fetch(base+path,{method,body}).then(res=>res.text());
  };
  // The server closes a reused connection after the request has arrived.
  // Node repeats none of these, but it is safe to repeat the first two.
  for (const [method,times] of [["GET",2],["HEAD",2],["POST",1],["PUT",1],["DELETE",1]]) {
    await send("POST","/");
    await send("POST","/");
    assert.equal(seen[0],seen[1]);
    seen = [];
    await assert.rejects(send(method,"/lost"),TypeError);
    assert.equal(seen.length,times,method);
    seen = [];
  }
  // The server says that it closes an idle connection soon.
  for (const method of ["GET","GET","POST"]) await send(method,"/brief");
  assert.deepEqual(seen.map(n=>n-seen[0]),[0,0,1]);
  // The server is idle while the body waits for us.
  seen = [];
  const late = await fetch(base+"/late");
  await new Promise(done=>setTimeout(done,1200));
  await late.text();
  for (let i=0;i<2;i++) await send("POST","/late");
  assert.deepEqual(seen.map(n=>n-seen[0]),[0,1,1]);
  console.log("ok");
  process.exit();
});
"#,
        "ok\n",
    );
}
