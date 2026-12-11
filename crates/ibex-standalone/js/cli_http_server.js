// Local Web-standard HTTP/1.1 server (`globalThis.Ibex.serve`, `LLP 0019.002`).
//
// Compiled and loaded ONLY under `#[cfg(feature = "net")]` (0 bytes in cli/crypto stubs).
// Uses non-blocking `try_send` + `HostPromise` backpressure on streaming `Response.body` so
// in-process `fetch()` <-> `Ibex.serve` streaming never deadlocks the single-threaded VM.
//
// @ref LLP 0019.002#3-public-api-globalthisibexserveoptions — Ibex.serve Web-standard API
// @ref LLP 0019.002#43-outbound-streaming-backpressure-deadlock-free-non-blocking — non-blocking streaming pump

export function init(host, requestMakeServerFn, responseTakeForServerFn) {
  const AbortControllerCtor = globalThis.AbortController;
  const DOMExceptionCtor = globalThis.DOMException;
  const PromiseResolve = Promise.resolve.bind(Promise);
  const servers = new Map();       // serverId -> serverState
  const activeReqs = new Map();    // reqId -> { server, ac, reader, closed }
  const makeRequest = typeof requestMakeServerFn === "function"
    ? (m, u, h, b, s) => requestMakeServerFn(m, u, h, b, s, true)
    : (m, u, h, b, s) => host.httpSrvMakeRequest(m, u, h, b, s);
  const takeResponse = typeof responseTakeForServerFn === "function"
    ? responseTakeForServerFn
    : (r) => host.httpSrvTakeResponse(r);

  function normalizeStringList(arr, optName) {
    if (arr === undefined || arr === null) return null;
    if (!Array.isArray(arr)) {
      throw new TypeError(`Ibex.serve: ${optName} must be an array of strings`);
    }
    const out = [];
    for (let i = 0; i < arr.length; i++) {
      out.push(String(arr[i]));
    }
    return out;
  }

  function finishReq(reqId, state) {
    if (state.finished) return;
    state.finished = true;
    activeReqs.delete(reqId);
    if (state.server.pending > 0) state.server.pending--;
  }

  // @ref LLP 0031#slice-1c--delete-ibexserve-double-allocation-round-trip--trim-response-ffi-b1 — sync buffered Response fast path with zero Promise allocations
  function dispatchResponseSyncOrAsync(reqId, state, respVal) {
    const info = takeResponse(respVal);
    if (state.closed) {
      if (info.stream) {
        return Promise.resolve(info.stream.cancel("client disconnected"))
          .catch(() => {})
          .then(() => finishReq(reqId, state));
      }
      finishReq(reqId, state);
      return null;
    }

    // Fast path: buffered or null-body Response in one host op (zero stream/Promise allocation).
    if (info.stream === null) {
      host.httpSrvRespondFull(reqId, info.status, info.statusText, info.headers, info.rawBytes);
      finishReq(reqId, state);
      return null;
    }

    return pumpStreamingResponse(reqId, state, info);
  }

  async function pumpStreamingResponse(reqId, state, info) {
    // Streaming path: flush headers immediately, then pump chunks with async backpressure.
    const opened = host.httpSrvRespHead(reqId, info.status, info.statusText, info.headers);
    if (!opened) {
      try { await info.stream.cancel("client disconnected"); } catch (_) {}
      finishReq(reqId, state);
      return;
    }

    const reader = info.stream.getReader();
    state.reader = reader;
    try {
      while (!state.closed) {
        const step = await reader.read();
        if (step.done) {
          if (!state.closed) host.httpSrvRespEnd(reqId);
          break;
        }
        const chunk = step.value;
        if (chunk === undefined || chunk === null) continue;
        let bytes;
        if (chunk instanceof Uint8Array) {
          bytes = chunk;
        } else if (ArrayBuffer.isView(chunk)) {
          bytes = new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
        } else if (chunk instanceof ArrayBuffer) {
          bytes = new Uint8Array(chunk);
        } else if (typeof chunk === "string") {
          bytes = new TextEncoder().encode(chunk);
        } else {
          throw new TypeError("Response ReadableStream chunk must be Uint8Array, ArrayBufferView, ArrayBuffer, or string");
        }
        if (bytes.byteLength === 0) continue;
        const ack = host.httpSrvRespChunk(reqId, bytes);
        if (ack === false) {
          try { await reader.cancel("client disconnected"); } catch (_) {}
          break;
        }
        if (ack !== true) {
          const ok = await ack;
          if (!ok) {
            try { await reader.cancel("client disconnected"); } catch (_) {}
            break;
          }
        }
      }
    } catch (e) {
      if (!state.closed) {
        host.httpSrvRespAbort(reqId);
      }
      try { await reader.cancel(e); } catch (_) {}
      throw e;
    } finally {
      try { reader.releaseLock(); } catch (_) {}
      state.reader = null;
      finishReq(reqId, state);
    }
  }

  function handleHandlerError(reqId, state, srv, err) {
    if (state.closed || state.finished) {
      finishReq(reqId, state);
      return;
    }
    if (typeof srv.errorFn === "function") {
      try {
        const errRes = srv.errorFn(err);
        if (errRes !== null && (typeof errRes === "object" || typeof errRes === "function")) {
          const thenFn = errRes.then;
          if (typeof thenFn === "function") {
            // Assimilate arbitrary/nested thenables via standard Promise resolution.
            PromiseResolve(errRes).then(
              (r) => {
                try {
                  const p = dispatchResponseSyncOrAsync(reqId, state, r);
                  if (p) p.catch((e2) => sendFallback500(reqId, state, e2));
                } catch (e2) {
                  sendFallback500(reqId, state, e2);
                }
              },
              (e2) => sendFallback500(reqId, state, e2),
            );
            return;
          }
        }
        const p = dispatchResponseSyncOrAsync(reqId, state, errRes);
        if (p) p.catch((e2) => sendFallback500(reqId, state, e2));
        return;
      } catch (err2) {
        sendFallback500(reqId, state, err2);
        return;
      }
    }
    sendFallback500(reqId, state, err);
  }

  function sendFallback500(reqId, state, err) {
    if (state.closed || state.finished) return;
    try {
      const msg = err && err.stack ? String(err.stack) : String(err);
      host.stderrWrite("Ibex.serve handler error: " + msg + "\n");
    } catch (_) {}
    try {
      host.httpSrvRespondFull(
        reqId,
        500,
        "Internal Server Error",
        [["content-type", "text/plain;charset=UTF-8"]],
        "Internal Server Error",
      );
    } catch (_) {}
    finishReq(reqId, state);
  }

  function onHttpRequest(serverId, reqId, method, url, headerPairs, bodyOrNull) {
    const srv = servers.get(serverId);
    if (!srv) {
      host.httpSrvRespAbort(reqId);
      return;
    }
    const state = { server: srv, ac: null, reader: null, closed: false, finished: false };
    // Lazily allocate AbortController ONLY if the handler reads `req.signal` (preserving exact
    // disconnect semantics if `onHttpClientClosed` fires before `req.signal` is accessed!).
    const signalFactory = () => {
      if (state.ac === null) {
        state.ac = new AbortControllerCtor();
        if (state.closed) {
          try { state.ac.abort(new DOMExceptionCtor("Client disconnected", "AbortError")); } catch (_) {}
        }
      }
      return state.ac.signal;
    };
    const req = makeRequest(method, url, headerPairs, bodyOrNull, signalFactory);
    activeReqs.set(reqId, state);
    srv.pending++;

    try {
      const resp = srv.fetchFn(req, srv.api);
      if (resp !== null && (typeof resp === "object" || typeof resp === "function")) {
        const thenFn = resp.then;
        if (typeof thenFn === "function") {
          // Assimilate arbitrary/nested thenables via standard Promise resolution.
          PromiseResolve(resp).then(
            (resolved) => {
              try {
                const p = dispatchResponseSyncOrAsync(reqId, state, resolved);
                if (p) p.catch((e) => handleHandlerError(reqId, state, srv, e));
              } catch (e) {
                handleHandlerError(reqId, state, srv, e);
              }
            },
            (err) => handleHandlerError(reqId, state, srv, err),
          );
          return;
        }
      }
      const p = dispatchResponseSyncOrAsync(reqId, state, resp);
      if (p) p.catch((e) => handleHandlerError(reqId, state, srv, e));
    } catch (err) {
      handleHandlerError(reqId, state, srv, err);
    }
  }

  function onHttpClientClosed(reqId) {
    const state = activeReqs.get(reqId);
    if (!state || state.closed) return;
    state.closed = true;
    if (state.ac !== null) {
      try { state.ac.abort(new DOMExceptionCtor("Client disconnected", "AbortError")); } catch (_) {}
    }
    if (state.reader) {
      try { state.reader.cancel("client disconnected"); } catch (_) {}
    }
  }

  function serve(options) {
    if (!options || typeof options !== "object") {
      throw new TypeError("Ibex.serve(options) requires an options object");
    }
    if (typeof options.fetch !== "function") {
      throw new TypeError("Ibex.serve: options.fetch must be a function");
    }
    if (options.error !== undefined && typeof options.error !== "function") {
      throw new TypeError("Ibex.serve: options.error must be a function");
    }
    const hostname = options.hostname !== undefined ? String(options.hostname) : "127.0.0.1";
    const port = options.port !== undefined ? Number(options.port) : 0;
    if (!Number.isInteger(port) || port < 0 || port > 65535) {
      throw new RangeError(`Ibex.serve: invalid port ${options.port}`);
    }
    const idleTimeout = options.idleTimeout !== undefined ? Number(options.idleTimeout) : 30;
    if (!Number.isFinite(idleTimeout) || idleTimeout < 0 || idleTimeout > 300) {
      throw new RangeError(`Ibex.serve: idleTimeout must be between 0 and 300 seconds`);
    }
    const maxBody = options.maxRequestBodyBytes !== undefined
      ? Number(options.maxRequestBodyBytes)
      : 4 * 1024 * 1024;
    if (!Number.isFinite(maxBody) || maxBody < 0 || maxBody > 64 * 1024 * 1024) {
      throw new RangeError("Ibex.serve: maxRequestBodyBytes must be between 0 and 67108864");
    }
    const maxConns = options.maxConnections !== undefined ? Number(options.maxConnections) : 64;
    if (!Number.isInteger(maxConns) || maxConns < 1 || maxConns > 1024) {
      throw new RangeError("Ibex.serve: maxConnections must be an integer between 1 and 1024");
    }
    const allowedHosts = normalizeStringList(options.allowedHosts, "allowedHosts");
    const allowedOrigins = normalizeStringList(options.allowedOrigins, "allowedOrigins");

    const bound = host.httpSrvListen(
      hostname,
      port,
      idleTimeout,
      Math.floor(maxBody),
      maxConns,
      allowedHosts,
      allowedOrigins,
    );
    const serverId = bound.id;
    const boundHost = bound.hostname;
    const boundPort = bound.port;
    const urlHost = boundHost.includes(":") ? `[${boundHost}]` : boundHost;
    const url = `http://${urlHost}:${boundPort}/`;

    const srvState = {
      id: serverId,
      fetchFn: options.fetch,
      errorFn: options.error,
      pending: 0,
      stopped: false,
      stopPromise: null,
      api: null,
    };

    const api = {
      get port() { return boundPort; },
      get hostname() { return boundHost; },
      get url() { return url; },
      get pendingRequests() { return srvState.pending; },
      stop(closeActiveConnections = false) {
        if (srvState.stopPromise) return srvState.stopPromise;
        srvState.stopped = true;
        srvState.stopPromise = Promise.resolve(host.httpSrvStop(serverId, !!closeActiveConnections)).then(() => {
          servers.delete(serverId);
        });
        return srvState.stopPromise;
      },
      ref() { host.httpSrvSetRef(serverId, true); },
      unref() { host.httpSrvSetRef(serverId, false); },
      [Symbol.asyncDispose]() { return api.stop(false); },
    };
    srvState.api = api;
    servers.set(serverId, srvState);
    return api;
  }

  const ibexNs = Object.freeze({ serve });
  globalThis.Ibex = ibexNs;

  return {
    onHttpRequest,
    onHttpClientClosed,
  };
}
