# Trailers that arrive after the reply never reach the request

**Status:** Closed
**Resolution:** Ibex ends the upload itself once Hyper reads past the trailers. Only an upload whose head came in the same read as the end of another upload still waits.
**Systems:** standalone, node:http
**Author:** Charlie Cheever
**Date:** 2026-12-26

If a handler replies before a chunked upload is complete, and the upload ends with trailers,
the request never emits `end`. `server.close()` waits until the keep-alive timeout closes the
socket, about six seconds later. If the application paused the request, `close` had not come
after 15 seconds either. Without trailers, all of this works.

```js
const http = require("node:http"), net = require("node:net");
const server = http.createServer((req, res) => {
  req.on("data", () => {}).on("end", () => console.log("end", req.trailers));
  req.once("data", () => res.end("ok"));
}).listen(0, "127.0.0.1", () => {
  const client = net.connect(server.address().port, "127.0.0.1");
  client.write("POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\n");
  client.once("data", () => {
    client.write("0\r\nX-Sum: 1\r\n\r\n");
    setTimeout(() => server.close(() => console.log("closed")), 100);
  });
});
```

Node 26 prints `end { 'x-sum': '1' }` and `closed` at once. Ibex prints only `closed`, after six
seconds. The bug is older than #284: in v0.1.4 the request does not end either.

**Cause:** Hyper's `Dispatcher::poll_read` (1.13.0, `src/proto/h1/dispatch.rs`) keeps the body
sender after it sends the trailers, and drops it on the next pass through its loop. If the reply
is already finished, that pass starts reading the next request head instead. The receiver gives
out trailers only once the sender is gone, so `body.frame()` in `Input::next`
(`http_server_ops/upload.rs`) waits until another request arrives or the connection closes.
`respond` yields once so that Hyper can deliver a last frame, which covers only one frame that
is already there.

**This also makes a test fail at random.** `paused_upload_leaves_the_connection_idle` sends twelve
chunks and a trailer, and replies after the first. If the network thread falls behind, the reply
finishes first. The test then stops with `Error: aborted` or runs into its limit. On 2026-12-26
that failed CI for #310 (Windows), #311 and #312 (both linux-arm64), which do not touch this code.
Locally, 37 of 6,000 runs of its first step hung with 90 processes on two cores.

**Possible fixes:**
- Hyper drops the sender as soon as it has sent the trailers, as it does at the end of a body
  without trailers. That is the smallest fix, but it has to go upstream or into a patched copy.
- Ibex finishes the upload itself when Hyper has decoded the trailers. `TrailerCapture` sees their
  bytes, but only Hyper validates them today.
