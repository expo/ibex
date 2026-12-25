# A half-close after a pipelined upload drops the last request

**Status:** Open
**Systems:** ibex-standalone
**Author:** Charlie Cheever
**Date:** 2026-12-25

A `node:http` server never answers the last request when a client pipelines an
upload, sends a request without a body after it, and then half-closes the
connection. The handler for that request either doesn't run or gets
`ECONNRESET`. Node answers every request.

Replies out of 15 runs each, with a handler that calls `req.resume()` and
`res.end()`. P is a POST with a 2-byte body, G is a GET:

| Pipeline | Node 26 | Ibex |
|---|---|---|
| P G, then half-close | 2 of 2 | 1 of 2 |
| P G G, then half-close | 3 of 3 | 2 of 3 |
| G P G, then half-close | 3 of 3 | 2 of 3 |
| P P, then half-close | 2 of 2 | 2 of 2 |
| G G G, then half-close | 3 of 3 | 3 of 3 |
| P G G, connection left open | 3 of 3 | 3 of 3 |

The result was the same in every run, and on a build from before #268. The
cause isn't known yet. `HttpConnection::defer_upload_eof` and `received`
handle a half-close that arrives during an upload, so start there.

To reproduce it, write this in one `socket.end()` call:

```
POST /p HTTP/1.1
Host: localhost
Content-Length: 2

hiGET /1 HTTP/1.1
Host: localhost

```
