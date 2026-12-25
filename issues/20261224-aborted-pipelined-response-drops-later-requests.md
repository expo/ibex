# An aborted pipelined response drops later requests

**Status:** Open
**Systems:** ibex-standalone
**Author:** Charlie Cheever
**Date:** 2026-12-24

When a `node:http` handler destroys the response to a pipelined request, Ibex
runs the handler for the next request only if that request has already arrived.
Node runs it in both cases when the handler destroys the response at once. The
client receives the same bytes in both runtimes.

Ibex starts a pipelined request after the previous response ends, so
`res.destroy()` closes the connection. Node starts requests as they arrive. The
response has no socket yet, so destroying it leaves the connection open.

To reproduce it, change the client in
`response::abort_in_a_pipeline_keeps_the_buffered_requests` to send the last
request 30 ms after the first two. Node prints `ok`. Ibex handles `/first` and
`/abort`, then waits until the guard timer exits with status 2.

The unchanged test also failed at times on the Windows stub job. The three
requests arrived in one read, but the network thread sent them to the VM one by
one, and `/abort` could close the connection before `/last` was sent. On a Dell
XPS 17 limited to one core about half of the runs failed, on two cores 20% and
on four cores 1%. Consecutive requests without a body are now delivered as one
event.

A request with a body still ends such a group, so the loss also happens within
one write. The handler destroys the response to `/x`, and all requests arrive
together:

| Requests | Node 26.15 handles | Ibex handles |
|---|---|---|
| `GET /1, GET /x, GET /2, GET /3` | all | all |
| `GET /1, POST /x, GET /2, GET /3` | all | `/1 /x` |
| `GET /1, GET /x, POST /2, GET /3` | all | `/1 /x` |
| `GET /1, GET /x, GET /2, POST /3, GET /4` | all | `/1 /x /2` |

If `/x` is the first request, its response has the socket. Node then closes the
connection and handles nothing after it. Ibex still handles the rest of the
group, for example all of `GET /x, GET /2, GET /3`.
