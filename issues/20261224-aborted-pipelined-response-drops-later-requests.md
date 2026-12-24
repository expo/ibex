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

The unchanged test sometimes fails with status 2 on the Windows stub job. It
did so at 66445833 and c2f42d72, and passed in the other runs of 23 and 24
December. The cause there is not known. A slow machine is unlikely: 6,000 runs
under load on an arm64 Mac all passed, and the slowest took 131 ms against a
guard of 3,000 ms. Print `seen` when the guard fires before changing its limit.
