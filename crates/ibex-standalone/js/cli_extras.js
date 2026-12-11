// Feature-gated Tier 1/opt-in modules: `node:zlib` (over flate2) and `node:crypto` (pure Rust).
// Compiled into stub ONLY when `zlib` or `crypto` feature is enabled (`LLP 0019`).

export function init(host, handle) {
  const { Buffer, modules } = handle._ctx;
  const { Transform } = modules["node:stream"];

  // Pass TypedArray/ArrayBuffer views zero-copy straight to Rust `with_bytes` (`LLP 0031` Slice 1A).
  function toHostBytes(input, enc) {
    if (typeof input === "string") {
      if (!enc || enc === "utf8" || enc === "utf-8") return input;
      return Buffer.from(input, enc);
    }
    if (ArrayBuffer.isView(input) || input instanceof ArrayBuffer) return input;
    return Buffer.from(input);
  }

  // --- node:zlib (when Rust zlib ops are linked) ---
  if (typeof host.zlibOp === "function") {
    function runZlib(kind, input) {
      const raw = host.zlibOp(kind, toHostBytes(input));
      return new Buffer(raw.buffer, raw.byteOffset, raw.byteLength);
    }
    function cbWrap(syncFn) {
      return (input, optsOrCb, maybeCb) => {
        const cb = typeof optsOrCb === "function" ? optsOrCb : maybeCb;
        Promise.resolve().then(() => {
          try { cb(null, syncFn(input)); } catch (e) { cb(e); }
        });
      };
    }
    const gzipSync = (buf) => runZlib(0, buf);
    const gunzipSync = (buf) => runZlib(1, buf);
    const deflateSync = (buf) => runZlib(2, buf);
    const inflateSync = (buf) => runZlib(3, buf);
    const deflateRawSync = (buf) => runZlib(4, buf);
    const inflateRawSync = (buf) => runZlib(5, buf);
    function makeZlibStream(kind) {
      const chunks = [];
      const tr = new Transform();
      tr.write = function (chunk, enc, cb) {
        chunks.push(typeof chunk === "string" ? Buffer.from(chunk, typeof enc === "string" ? enc : "utf8") : Buffer.from(chunk));
        const fn = typeof enc === "function" ? enc : cb;
        if (typeof fn === "function") fn();
        return true;
      };
      tr.end = function (chunk, enc, cb) {
        if (chunk !== undefined && typeof chunk !== "function") tr.write(chunk, enc);
        try {
          const out = runZlib(kind, Buffer.concat(chunks));
          if (out.length > 0) tr.emit("data", out);
          tr._ended = true;
          tr.emit("end");
          tr.emit("finish");
          tr.emit("close");
        } catch (e) {
          tr.emit("error", e);
        }
        const fn = typeof chunk === "function" ? chunk : typeof enc === "function" ? enc : cb;
        if (typeof fn === "function") fn();
        return tr;
      };
      return tr;
    }

    const zlibMod = {
      gzipSync, gunzipSync, deflateSync, inflateSync, deflateRawSync, inflateRawSync,
      gzip: cbWrap(gzipSync),
      gunzip: cbWrap(gunzipSync),
      deflate: cbWrap(deflateSync),
      inflate: cbWrap(inflateSync),
      deflateRaw: cbWrap(deflateRawSync),
      inflateRaw: cbWrap(inflateRawSync),
      createGzip: () => makeZlibStream(0),
      createGunzip: () => makeZlibStream(1),
      createDeflate: () => makeZlibStream(2),
      createInflate: () => makeZlibStream(3),
      createDeflateRaw: () => makeZlibStream(4),
      createInflateRaw: () => makeZlibStream(5),
    };
    modules["node:zlib"] = Object.assign({}, zlibMod, { default: zlibMod });
  }

  // --- node:crypto (when Rust crypto ops are linked) ---
  if (typeof host.cryptoRandomBytes === "function") {
    function randomBytes(size, cb) {
      const n = size | 0;
      if (n < 0) throw new RangeError("size must be >= 0");
      const raw = host.cryptoRandomBytes(n);
      const buf = new Buffer(raw.buffer, raw.byteOffset, raw.byteLength);
      if (typeof cb === "function") { Promise.resolve().then(() => cb(null, buf)); return undefined; }
      return buf;
    }

    function randomUUID() { return host.cryptoRandomUUID(); }

    function randomInt(min, max) {
      let lo = 0, hi = min;
      if (max !== undefined) { lo = min; hi = max; }
      if (!Number.isSafeInteger(lo) || !Number.isSafeInteger(hi) || hi <= lo) {
        throw new RangeError("randomInt: invalid range");
      }
      const span = hi - lo;
      const b = randomBytes(6);
      const val = b[0] * 0x10000000000 + b[1] * 0x100000000 + b[2] * 0x1000000 + b[3] * 0x10000 + b[4] * 0x100 + b[5];
      return lo + (val % span);
    }

    function timingSafeEqual(a, b) {
      if (!(ArrayBuffer.isView(a) || a instanceof ArrayBuffer) || !(ArrayBuffer.isView(b) || b instanceof ArrayBuffer)) {
        const ba = Buffer.from(a);
        const bb = Buffer.from(b);
        if (ba.byteLength !== bb.byteLength) throw new RangeError("Input buffers must have the same byte length");
        return host.cryptoTimingSafeEqual(ba, bb);
      }
      if (a.byteLength !== b.byteLength) throw new RangeError("Input buffers must have the same byte length");
      return host.cryptoTimingSafeEqual(a, b);
    }

    // Streaming zero-copy Rust Hash & Hmac handles (`LLP 0031` Slice 1A):
    // - Immutable JS strings defer Rust handle creation until a second update (0 handle overhead for
    //   one-shot string hashing).
    // - Mutable byte views (`Uint8Array`, `ArrayBuffer`, `DataView`) are consumed IMMEDIATELY into an
    //   incremental Rust `StreamingHash`/`StreamingHmac` handle on `update()` / `new Hmac()` so
    //   mutating or reusing the caller's buffer afterward NEVER corrupts the digest!
    class Hash {
      constructor(alg) {
        this._alg = String(alg).toLowerCase();
        this._id = 0;
        this._first = null;
        this._hasFirst = false;
        this._done = false;
      }
      update(data, enc) {
        if (this._done) throw new Error("Digest already called");
        const chunk = toHostBytes(data, enc);
        if (this._id !== 0) {
          host.cryptoHashUpdate(this._id, chunk);
        } else if (!this._hasFirst && typeof chunk === "string") {
          // Strings are immutable in JS: safe to hold for zero-handle one-shot digest().
          this._first = chunk;
          this._hasFirst = true;
        } else {
          const id = host.cryptoHashInit(this._alg);
          try {
            if (this._hasFirst) {
              host.cryptoHashUpdate(id, this._first);
            }
            host.cryptoHashUpdate(id, chunk);
          } catch (e) {
            try { host.cryptoHashDigest(id); } catch (_) {}
            throw e;
          }
          this._id = id;
          this._first = null;
          this._hasFirst = false;
        }
        return this;
      }
      digest(enc) {
        if (this._done) throw new Error("Digest already called");
        this._done = true;
        let raw;
        if (this._id !== 0) {
          const id = this._id;
          this._id = 0;
          raw = host.cryptoHashDigest(id);
        } else {
          const first = this._hasFirst ? this._first : "";
          this._first = null;
          this._hasFirst = false;
          raw = host.cryptoHash(this._alg, first);
        }
        const buf = new Buffer(raw.buffer, raw.byteOffset, raw.byteLength);
        return enc ? buf.toString(enc) : buf;
      }
    }

    class Hmac {
      constructor(alg, key) {
        this._alg = String(alg).toLowerCase();
        const k = toHostBytes(key);
        this._done = false;
        this._first = null;
        this._hasFirst = false;
        if (typeof k === "string") {
          // Immutable string key: defer Rust handle init unless mutable data or 2+ updates arrive.
          this._key = k;
          this._id = 0;
        } else {
          // Mutable key view: consume key into Rust immediately so later caller mutation cannot affect HMAC.
          this._key = null;
          this._id = host.cryptoHmacInit(this._alg, k);
        }
      }
      update(data, enc) {
        if (this._done) throw new Error("Digest already called");
        const chunk = toHostBytes(data, enc);
        if (this._id !== 0) {
          host.cryptoHmacUpdate(this._id, chunk);
        } else if (!this._hasFirst && typeof chunk === "string") {
          this._first = chunk;
          this._hasFirst = true;
        } else {
          const id = host.cryptoHmacInit(this._alg, this._key);
          try {
            if (this._hasFirst) {
              host.cryptoHmacUpdate(id, this._first);
            }
            host.cryptoHmacUpdate(id, chunk);
          } catch (e) {
            try { host.cryptoHmacDigest(id); } catch (_) {}
            throw e;
          }
          this._id = id;
          this._key = null;
          this._first = null;
          this._hasFirst = false;
        }
        return this;
      }
      digest(enc) {
        if (this._done) throw new Error("Digest already called");
        this._done = true;
        let raw;
        if (this._id !== 0) {
          const id = this._id;
          this._id = 0;
          raw = host.cryptoHmacDigest(id);
        } else {
          const first = this._hasFirst ? this._first : "";
          const key = this._key;
          this._first = null;
          this._hasFirst = false;
          this._key = null;
          raw = host.cryptoHmac(this._alg, key, first);
        }
        const buf = new Buffer(raw.buffer, raw.byteOffset, raw.byteLength);
        return enc ? buf.toString(enc) : buf;
      }
    }

    function createHash(alg) { return new Hash(alg); }
    function createHmac(alg, key) { return new Hmac(alg, key); }

    function pbkdf2Sync(password, salt, iterations, keylen, digest) {
      const raw = host.cryptoPbkdf2(toHostBytes(password), toHostBytes(salt), Number(iterations), Number(keylen), String(digest).toLowerCase());
      return new Buffer(raw.buffer, raw.byteOffset, raw.byteLength);
    }
    function pbkdf2(password, salt, iterations, keylen, digest, cb) {
      Promise.resolve().then(() => {
        try { cb(null, pbkdf2Sync(password, salt, iterations, keylen, digest)); } catch (e) { cb(e); }
      });
    }

    function hkdfSync(digest, ikm, salt, info, keylen) {
      const raw = host.cryptoHkdf(String(digest).toLowerCase(), toHostBytes(ikm), toHostBytes(salt), toHostBytes(info), Number(keylen));
      return raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.byteLength);
    }

    const cryptoMod = {
      randomBytes, randomUUID, randomInt, timingSafeEqual,
      createHash, createHmac, pbkdf2Sync, pbkdf2, hkdfSync,
      webcrypto: globalThis.crypto,
      getHashes: () => ["sha1", "sha256", "sha384", "sha512"],
    };
    modules["node:crypto"] = Object.assign({}, cryptoMod, { default: cryptoMod });
  }
}
