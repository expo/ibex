// @ref LLP 0019.003#51-duplex-tcp — pipe connections and their event
// subscriptions have separate lifetimes from the queues they connect.
export function init(host, handle) {
  const {Buffer, Stream, Readable, proc, readBuffer} = handle._ctx;

  // @ref LLP 0019.003#47-node-and-web-streams — legacy Stream subclasses
  // emit their own data and may have neither a Readable queue nor resume().
  function listenFirst(stream, handler) {
    if (typeof stream.prependListener === "function") stream.prependListener("error",handler);
    else stream.on("error",handler);
  }
  function hasErrorListener(stream) {
    return typeof stream.listenerCount === "function"
      ? stream.listenerCount("error") > 0 : stream.listeners("error").length > 0;
  }
  Stream.prototype.pipe = function(dest,options) {
    const drain = () => { if (this.readable) this.resume?.(); };
    const data = chunk => {
      if (dest.writable && dest.write(chunk) === false) this.pause?.();
    };
    let done = false;
    const cleanup = () => {
      this.off("data",data).off("end",end).off("close",close).off("error",error);
      this.off("end",cleanup).off("close",cleanup);
      dest.removeListener("drain",drain);
      dest.removeListener("close",cleanup);
      dest.removeListener("error",error);
    };
    function error(err) {
      cleanup();
      if (!hasErrorListener(this)) throw err;
    }
    const end = () => {
      if (!done) { done = true; dest.end(); }
    };
    const close = () => {
      if (!done) { done = true; dest.destroy?.(); }
    };
    if (options?.end !== false && !dest._isStdio)
      this.on("end",end).on("close",close);
    listenFirst(this,error);
    listenFirst(dest,error);
    this.on("data",data).on("end",cleanup).on("close",cleanup);
    dest.on("drain",drain).on("close",cleanup);
    dest.emit("pipe",this);
    return dest;
  };
  class ReadableMethods {
    get _readableState() {
      const s = this;
      return this._readView ??= {
        get objectMode() { return s.readableObjectMode; },
        get constructed() { return !s._constructing; },
        get flowing() { return s.readableFlowing; },
        get encoding() { return s._encoding; },
        get defaultEncoding() { return s._readEncoding; },
        get reading() { return !!s._reading; },
        get sync() { return s._syncRead; },
        get readingMore() { return !!s._readingMore; },
        get readableListening() { return !!s._readableListening; },
        get needReadable() { return !!s._needReadable; },
        get emittedReadable() { return !!s._emittedReadable; },
        get resumeScheduled() { return !!s._resumeScheduled; },
        get pipes() { return s._pipes ??= []; },
        get pipesCount() { return s._pipes?.length ?? 0; },
        get awaitDrainWriters() {
          if (s._pipes?.length > 1) return s._waitingWriters;
          return s._waitingWriters?.size ? s._pipes[0] : null;
        },
        // @ref LLP 0019.003#47-node-and-web-streams — clients may begin
        // collecting a body after some chunks have already arrived.
        get buffer() { return s[readBuffer]; },
        get bufferIndex() { return 0; },
        get destroyed() { return s.destroyed; },
        get errored() { return s.errored ?? null; },
        get closeEmitted() { return !!s._closeEmitted; },
        get endEmitted() { return s.readableEnded; },
        get ended() { return !!s._eof; },
        get errorEmitted() { return !!s._writeErrorEmitted; },
        get length() { return s.readableLength; },
        get highWaterMark() { return s.readableHighWaterMark; },
      };
    }
    // @ref LLP 0019.003#51-duplex-tcp — connections can repeat, but a
    // destination drains once for all of its outstanding writes.
    pipe(dest, options) {
      const pipes = this._pipes ??= [];
      const waiting = this._waitingWriters ??= new Set();
      pipes.push(dest);
      let active = true, listening = false;
      const drain = () => {
        if (waiting.delete(dest) && !waiting.size && pipes.length && this.listenerCount("data")) this.resume();
      };
      const block = () => {
        if (!active) return;
        if (!listening) {
          listening = true;
          dest.on("drain", drain);
        }
        waiting.add(dest);
        this.pause();
      };
      const data = chunk => {
        let accepted;
        try { accepted = dest.write(chunk); }
        catch (err) {
          if (typeof dest.destroy !== "function") throw err;
          dest.destroy(err);
          return;
        }
        if (accepted === false) block();
      };
      const detach = () => { if (active) this.unpipe(dest); };
      const closeSource = () => { if (!this._eof || this.destroyed) detach(); };
      const end = () => {
        if (!active) return;
        this.off("close",closeSource);
        if (options?.end === false || dest === proc.stdout || dest === proc.stderr ||
            dest._isStdio || typeof dest.end !== "function") detach();
        else dest.end();
      };
      const error = err => {
        detach();
        if (hasErrorListener(dest)) return;
        if (!dest.destroyed && (dest._autoDestroy || dest._readAutoDestroy)) dest.destroy(err);
        else throw err;
      };
      const cleanup = (src, info) => {
        if (src !== this || !info || info.hasUnpiped || !active) return;
        info.hasUnpiped = true;
        active = false;
        this.off("data", data).off("end", end).off("close", closeSource);
        dest.removeListener("unpipe", cleanup);
        dest.removeListener("close", detach);
        dest.removeListener("finish", detach);
        dest.removeListener("error", error);
        if (listening) dest.removeListener("drain", drain);
        if (!this._pipes.includes(dest)) drain();
      };
      dest.on("unpipe", cleanup);
      listenFirst(dest,error);
      dest.once("close", detach).once("finish", detach);
      // A source that has ended can still have its close event to come. That
      // must not detach the destination before it ends.
      if (this.readableEnded) proc.nextTick(end);
      else this.once("end", end).once("close", closeSource);
      this.on("data", data);
      dest.emit("pipe", this);
      if (active && dest.writableNeedDrain) block();
      else if (active && !waiting.size && !this.readableFlowing) this.resume();
      return dest;
    }
    unpipe(dest) {
      const pipes = this._pipes;
      if (!pipes?.length) return this;
      const index = dest ? pipes.indexOf(dest) : 0;
      if (index < 0) return this;
      const removed = pipes.splice(index, dest ? 1 : pipes.length);
      const blocked = !pipes.length && this._waitingWriters?.size;
      if (!pipes.length) this.pause();
      for (const target of removed) target.emit("unpipe", this, {hasUnpiped:false});
      // Other data consumers can keep reading after the last blocked
      // pipe detaches. Count them only after removing all pipe listeners.
      if (blocked && !this._waitingWriters.size && this.listenerCount("data")) this.resume();
      return this;
    }
  }
  for (const name of ["pipe","unpipe","_readableState"])
    Object.defineProperty(Readable.prototype,name,Object.getOwnPropertyDescriptor(ReadableMethods.prototype,name));

  function streamError(Type,code,message) {
    const e = new Type(message);
    e.code = code;
    Object.defineProperty(e,"toString",{value() { return this.name + " [" + this.code + "]: " + this.message; }});
    return e;
  }
  handle._ctx.streamError = streamError;
  Readable.from = function (iterable, opts) {
    if (typeof iterable === "string" || Buffer.isBuffer(iterable))
      return new Readable({objectMode:true,...opts,read() { this.push(iterable); this.push(null); }});
    const asyncMethod = iterable?.[Symbol.asyncIterator];
    const method = asyncMethod ?? iterable?.[Symbol.iterator];
    if (typeof method !== "function") throw handle._ctx.argumentTypeError("iterable","Iterable",iterable);
    const it = method.call(iterable);
    let exhausted = false, pulling = false;
    async function release(err) {
      if (err && typeof it.throw === "function") {
        const result = await it.throw(err);
        await result.value;
        if (result.done) return;
      }
      if (typeof it.return === "function") await (await it.return()).value;
    }
    // Whether the stream wants another item after this one.
    function deliver(stream,step,value) {
      if (step.done) { exhausted = true; stream.push(null); return false; }
      if (value === null) throw streamError(TypeError,"ERR_STREAM_NULL_VALUES","May not write null values to stream");
      return !stream.destroyed && stream.push(value);
    }
    async function pull(stream,step) {
      try {
        do {
          step ??= asyncMethod ? await it.next() : it.next();
          let value = step.value;
          if (!asyncMethod && !step.done && typeof value?.then === "function") value = await value;
          if (!deliver(stream,step,value)) break;
          step = undefined;
        } while (!stream.destroyed);
      } catch (err) { stream.destroy(err); }
      finally { pulling = false; }
    }
    return new Readable({
      objectMode:true,highWaterMark:1,...opts,
      read() {
        if (pulling) return;
        pulling = true;
        if (asyncMethod) { pull(this); return; }
        // @ref LLP 0019.003#47-node-and-web-streams — synchronous
        // iterators can fill the current read before it returns.
        try {
          while (!this.destroyed) {
            const step = it.next(), value = step.value;
            if (!step.done && typeof value?.then === "function") { pull(this,step); return; }
            if (!deliver(this,step,value)) break;
          }
        } catch (err) { this.destroy(err); }
        pulling = false;
      },
      destroy(err,done) {
        if (exhausted) done(err);
        else release(err).then(() => done(err),done);
      }
    });
  };
}
