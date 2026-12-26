// @ref LLP 0019.003#43-async-context — a captured frame has a fixed view of
// the stores. Writes fork the map so sibling continuations cannot share changes.
export function init(host, handle) {
  const ctx = handle._ctx;
  // @ref LLP 0019.003#4-scheduling — inspect existing request and handle
  // registries so observing a resource never prolongs its lifetime.
  ctx.visitResources = visit => {
    for (const {child} of ctx.activeChildren.values()) {
      if (child && child.exitCode === null && child.signalCode === null)
        visit("ProcessWrap",child._refed,child);
    }
    ctx.netResources?.(visit);
    ctx.httpResources?.(visit);
    ctx.udpResources?.(visit);
    ctx.portResources?.(visit);
    for (const {timer,type} of ctx.timerCallbacks.values()) visit(type,timer._refed,timer);
  };
  ctx.proc.getActiveResourcesInfo = function getActiveResourcesInfo() {
    const active = [];
    for (let i = 0; i < ctx.fsRequests?.size; i++) active.push("FSReqCallback");
    ctx.visitResources((type,refed) => { if (refed) active.push(type); });
    return active;
  };
  installRejections(handle);
  Object.defineProperty(ctx.proc,"allowedNodeEnvironmentFlags",{
    enumerable:true, configurable:true,
    get() {
      const flags = environmentFlags();
      this.allowedNodeEnvironmentFlags = flags;
      return flags;
    },
    set(value) {
      Object.defineProperty(this,"allowedNodeEnvironmentFlags",{
        value, writable:true, enumerable:true, configurable:true,
      });
    },
  });
  // The domain module fills these in when it loads. Most programs never load
  // it, and looking up a missing name on `ctx` would be slow in every callback.
  const domains = ctx.domains = {resume:undefined, link:undefined, callback:undefined, listening:undefined};
  const hooks = new Set();
  const promiseFrames = new WeakMap();
  const promiseStack = [];
  const readFrame = Symbol();
  const Ref = globalThis.WeakRef;
  const trackedPromises = new Set();
  let initFns = [], beforeFns = [], afterFns = [], destroyFns = [], resolveFns = [];
  let hookMask = -1;
  let hookFailed = false;
  let nextId = 1;
  const root = {id:1, trigger:0, resource:{}, stores:new Map(), dispatch:undefined};
  let current = root;
  let enabled = false;

  let setContext = dispatch => { host.asyncContext(dispatch); };
  if (host.leaf) setContext = host.leaf(setContext,"asyncContext","");
  function activate(frame) {
    // A Promise reaction holds this closure from registration until delivery.
    // Recreate the VM's private reference on snapshot restore as well.
    // Read-only `arguments.length` avoids allocating a rest array on every job.
    frame.dispatch ||= function(fn, a0, a1) {
      const n = arguments.length;
      if (n <= 3) return runJob(frame, fn, n, a0, a1);
      const extra = [];
      for (let i = 1; i < n; i++) extra.push(arguments[i]);
      return runJob(frame, fn, n, a0, a1, extra);
    };
    setContext(frame.dispatch);
    current = frame;
  }
  function enable() {
    if (!enabled) {
      activate(current);
      enabled = true;
      ctx.trackTicks({capture:captureTick,run:runTick,begin:beginTicks,end:endTicks});
    }
  }
  function invoke(frame, fn, receiver, args, hostEvent = false) {
    const saved = current;
    if (saved !== frame) activate(frame);
    try {
      domains.resume?.(saved);
      if (receiver === undefined && !args.length) return fn();
      return Reflect.apply(fn, receiver, args);
    } catch (err) {
      // Network callbacks may have entered a new request domain. Deliver
      // before restoring the listener's frame or falling back to HTTP 500.
      if (!hostEvent || !domains.listening?.()) throw err;
      ctx.uncaught(err);
    } finally { if (current !== saved) activate(saved); }
  }
  function callN(fn, n, a0, a1, extra) {
    return n === 2 ? fn(a0) : n === 1 ? fn() : n === 3 ? fn(a0, a1) : fn(...extra);
  }
  // The VM and the host call this for promise jobs, reads of `then`, rejection
  // reports and native callbacks. As in `run`, avoid Reflect.apply.
  function runJobDirect(frame, fn, n, a0, a1, extra) {
    const saved = current;
    if (saved !== frame) activate(frame);
    try {
      domains.resume?.(saved);
      return callN(fn, n, a0, a1, extra);
    } finally {
      // After an enterWith, the promise of the job settles in the new frame.
      if (current !== frame) host.asyncContext(current.dispatch,true);
      if (current !== saved) activate(saved);
    }
  }
  function runJobHooked(frame, fn, n, a0, a1, extra) {
    if (fn === readFrame) return frame;
    const top = promiseStack[promiseStack.length - 1];
    if (top && top.frame === frame && !top.enteredCb) {
      top.enteredCb = true;
      try {
        domains.resume?.(top.saved);
        return callN(fn, n, a0, a1, extra);
      } finally {
        if (current !== top) host.asyncContext(current.dispatch,true);
      }
    }
    return runJobDirect(frame, fn, n, a0, a1, extra);
  }
  let runJob = runJobDirect;
  function validate(fn, name = "fn") {
    if (typeof fn !== "function")
      throw Object.assign(new TypeError('The "' + name + '" argument must be of type function'), {code:"ERR_INVALID_ARG_TYPE"});
  }
  function update(store, value) {
    const {id,trigger,resource,stores:outer} = current;
    const stores = outer.size ? new Map(outer) : new Map();
    stores.set(store._key,value);
    return {id,trigger,resource,stores,dispatch:undefined};
  }
  function restore(key, previous, entered) {
    if (current === entered) return activate(previous);
    // An enterWith on a different storage instance survives this one's run.
    const {id,trigger,resource} = current;
    const stores = new Map(current.stores);
    if (previous.stores.has(key)) stores.set(key,previous.stores.get(key));
    else stores.delete(key);
    activate({id,trigger,resource,stores});
  }

  class AsyncLocalStorage {
    constructor(options = {}) {
      this._key = Symbol();
      this._name = options?.name ?? "";
      this._default = options?.defaultValue;
      enable();
    }
    get name() { return this._name; }
    getStore() {
      const {stores} = current, value = stores.get(this._key);
      return value !== undefined || stores.has(this._key) ? value : this._default;
    }
    run(value, fn, ...args) {
      validate(fn);
      const saved = current, key = this._key;
      const entered = update(this, value);
      activate(entered);
      try {
        // Keep nested runs on the JS frame stack rather than reentering
        // the interpreter through a native Reflect.apply for each scope.
        if (!args.length) return fn();
        if (args.length === 1) return fn(args[0]);
        return fn(...args);
      } finally { restore(key,saved,entered); }
    }
    exit(fn, ...args) { return this.run(undefined,fn,...args); }
    enterWith(value) { activate(update(this,value)); }
    withScope(value) {
      const saved = current, key = this._key;
      const entered = update(this,value);
      let disposed = false;
      activate(entered);
      function dispose() {
        if (disposed) return;
        disposed = true;
        restore(key,saved,entered);
      }
      return { dispose, [Symbol.dispose]:dispose };
    }
    disable() {
      const stores = new Map(current.stores);
      stores.delete(this._key);
      this._key = Symbol();
      const {id,trigger,resource} = current;
      activate({id,trigger,resource,stores});
    }
    static bind(fn) { return AsyncResource.bind(fn); }
    static snapshot() {
      return AsyncResource.bind((fn, ...args) => Reflect.apply(fn, undefined, args));
    }
  }

  function emitInit(id, type, trigger, resource) {
    for (let i = 0, list = initFns; i < list.length; i += 2) {
      list[i].call(list[i + 1], id, type, trigger, resource);
    }
  }
  function emit1(list, id) {
    for (let i = 0; i < list.length; i += 2) {
      list[i].call(list[i + 1], id);
    }
  }
  function syncHooks() {
    initFns = []; beforeFns = []; afterFns = []; destroyFns = []; resolveFns = [];
    for (const h of hooks) {
      if (h.init) initFns.push(h.init, h.hook);
      if (h.before) beforeFns.push(h.before, h.hook);
      if (h.after) afterFns.push(h.after, h.hook);
      if (h.destroy) destroyFns.push(h.destroy, h.hook);
      if (h.promiseResolve) resolveFns.push(h.promiseResolve, h.hook);
    }
    if (!hooks.size) {
      if (!promiseStack.length) runJob = runJobDirect;
      if (hookMask !== -1) {
        hookMask = -1;
        host.asyncContext(undefined, false, 0);
      }
      return;
    }
    runJob = runJobHooked;
    const mask = (initFns.length ? 1 : 0) | (beforeFns.length ? 2 : 0) |
      (afterFns.length ? 4 : 0) | (resolveFns.length ? 8 : 0);
    if (mask !== hookMask) {
      hookMask = mask;
      host.asyncContext(promiseHook, false, mask);
    }
  }
  function fatalHook(err) {
    // Match Node: an error thrown from an async_hooks promise callback is fatal.
    if (hookFailed) return;
    hookFailed = true;
    hooks.clear();
    syncHooks();
    try {
      console.error(err?.stack ?? err);
      ctx.proc.exit(1);
    } finally { host.exit(1); }
  }
  function sweepPromises() {
    for (const entry of trackedPromises) {
      if (entry.ref.deref() !== undefined) continue;
      trackedPromises.delete(entry);
      if (destroyFns.length) deferDestroy(entry.id);
    }
    if (!trackedPromises.size) ctx.setPromiseSweep?.(undefined);
  }
  function trackPromiseDestroy(promise, id) {
    if (!destroyFns.length || !Ref || !ctx.setPromiseSweep) return;
    const first = !trackedPromises.size;
    trackedPromises.add({ref:new Ref(promise), id});
    if (first) ctx.setPromiseSweep(sweepPromises);
  }
  function promiseInfo(promise) {
    let info = promiseFrames.get(promise);
    if (!info) {
      info = {id:++nextId, trigger:current.id};
      promiseFrames.set(promise, info);
      if (destroyFns.length) trackPromiseDestroy(promise, info.id);
    }
    return info;
  }
  function promiseHook(event, promise, arg) {
    if (event === 0) {
      const trigger = arg !== undefined ? promiseInfo(arg).id : current.id;
      const id = ++nextId;
      promiseFrames.set(promise, {id, trigger});
      if (destroyFns.length) trackPromiseDestroy(promise, id);
      if (initFns.length) {
        try { emitInit(id, "PROMISE", trigger, promise); }
        catch (err) { fatalHook(err); }
      }
      return;
    }
    if (event === 1) {
      const info = promiseInfo(promise);
      const saved = current;
      const savedOwner = saved.dispatchFrame ?? saved;
      const captured = arg === undefined ? undefined :
        arg === saved.dispatch ? savedOwner :
        typeof arg === "function" && runJob === runJobHooked ? arg(readFrame) : undefined;
      const owner = captured ?? savedOwner;
      const dispatch = owner.dispatch;
      const entered = {
        id:info.id,
        trigger:info.trigger,
        resource:promise,
        stores:captured ? captured.stores : saved.stores,
        dispatch,
        dispatchFrame:dispatch ? owner : undefined,
        saved,
        frame:captured,
        enteredCb:false,
      };
      promiseStack.push(entered);
      if (!dispatch) activate(entered);
      else {
        if (dispatch !== saved.dispatch) setContext(dispatch);
        current = entered;
      }
      if (beforeFns.length) {
        try { emit1(beforeFns, info.id); }
        catch (err) { fatalHook(err); }
      }
      if (captured !== undefined && !domains.resume && current.dispatch === dispatch) {
        entered.enteredCb = true;
        return true;
      }
      return false;
    }
    if (event === 2) {
      const entry = promiseStack.pop();
      if (!entry) return;
      try {
        if (afterFns.length) {
          try { emit1(afterFns, entry.id); }
          catch (err) { fatalHook(err); }
        }
      } finally {
        const saved = entry.saved;
        if (current !== saved) {
          if (!saved.dispatch || current.dispatch !== saved.dispatch) activate(saved);
          else current = saved;
        }
        if (!hooks.size && !promiseStack.length) runJob = runJobDirect;
      }
      return;
    }
    if (event === 3) {
      if (resolveFns.length) {
        const top = promiseStack[promiseStack.length - 1];
        const id = top && top.resource === promise ? top.id : promiseInfo(promise).id;
        try { emit1(resolveFns, id); }
        catch (err) { fatalHook(err); }
      }
    }
  }
  function createHook(options) {
    const callbacks = {};
    for (const name of ["init","before","after","destroy","promiseResolve"]) {
      if (options[name] === undefined) continue;
      validate(options[name],name);
      callbacks[name] = options[name];
    }
    const hook = {
      enable() {
        enable();
        if (!hooks.has(callbacks)) {
          hooks.add(callbacks);
          syncHooks();
        }
        return this;
      },
      disable() {
        if (hooks.delete(callbacks)) syncHooks();
        return this;
      },
    };
    callbacks.hook = hook;
    return hook;
  }
  const wrap = Symbol();
  function runInScope(frame, fn, receiver, args) {
    if (!beforeFns.length && !afterFns.length) return invoke(frame, fn, receiver, args);
    return invoke(frame, () => {
      if (beforeFns.length) emit1(beforeFns, frame.id);
      try { return Reflect.apply(fn,receiver,args); }
      finally { if (afterFns.length) emit1(afterFns, frame.id); }
    }, undefined, []);
  }
  class AsyncResource {
    constructor(type, options, token = undefined, owner) {
      if (typeof type !== "string")
        throw Object.assign(new TypeError('The "type" argument must be of type string'), {code:"ERR_INVALID_ARG_TYPE"});
      const trigger = typeof options === "number" ? options : options?.triggerAsyncId ?? current.id;
      if (!Number.isSafeInteger(trigger) || trigger < -1)
        throw Object.assign(new RangeError("Invalid triggerAsyncId"), {code:"ERR_INVALID_ASYNC_ID"});
      enable();
      const id = ++nextId;
      const resource = token === wrap ? owner : this;
      this._frame = {id, trigger, resource, stores:current.stores};
      domains.link?.(resource);
      if (initFns.length) emitInit(id, type, trigger, resource);
    }
    asyncId() { return this._frame.id; }
    triggerAsyncId() { return this._frame.trigger; }
    runInAsyncScope(fn, receiver, ...args) {
      validate(fn);
      return runInScope(this._frame, fn, receiver, args);
    }
    emitDestroy() {
      if (!this._destroyed) {
        this._destroyed = true;
        if (destroyFns.length) emit1(destroyFns,this.asyncId());
      }
      return this;
    }
    bind(fn, receiver) {
      validate(fn);
      const resource = this;
      const fixed = arguments.length > 1;
      function bound(...args) {
        return resource.runInAsyncScope(fn, fixed ? receiver : this, ...args);
      }
      Object.defineProperty(bound,"length",{value:fn.length,configurable:true});
      return bound;
    }
    static bind(fn, type, receiver) {
      validate(fn);
      const resource = new AsyncResource(type || fn.name || "bound-anonymous-fn");
      return arguments.length > 2 ? resource.bind(fn,receiver) : resource.bind(fn);
    }
  }

  // @ref LLP 0019.003#61-native-addons — a native context retains its resource
  // and creation-time stores. An unscoped callback starts with empty stores.
  const destroyed = handle.destroyQueue = [];
  const unscoped = resource => ({id:0, trigger:0, resource, stores:new Map()});
  ctx.nativeAsync = {
    init(name,resource) {
      const type = String(name);
      enable();
      const frame = {id:++nextId, trigger:current.id, resource:Object(resource), stores:current.stores};
      if (initFns.length) emitInit(frame.id,type,frame.trigger,frame.resource);
      return frame;
    },
    call(frame,receiver,fn,...args) {
      enable();
      receiver = Object(receiver);
      let owner;
      try {
        return invoke(frame || unscoped(receiver), () => {
          if (frame && beforeFns.length) emit1(beforeFns,frame.id);
          owner = domains.callback?.(receiver);
          owner?.enter();
          const result = Reflect.apply(fn,receiver,args);
          owner?.exit();
          owner = undefined;
          if (frame && afterFns.length) emit1(afterFns,frame.id);
          return result;
        },undefined,[]);
      } catch (err) {
        // invoke restored the caller. Keep the throwing domain visible to
        // the outer exception boundary, as for a synchronous domain.run.
        owner?.enter();
        throw err;
      }
    },
    open(frame) {
      // Opening a scope uses the resource and IDs alone. Only
      // napi_make_callback also installs the captured storage map.
      const previous = current;
      const {id,trigger,resource} = frame;
      activate({id,trigger,resource,stores:new Map()});
      try {
        if (beforeFns.length) emit1(beforeFns,id);
        return {previous,id};
      } catch (err) {
        activate(previous);
        throw err;
      }
    },
    close({previous,id},failed) {
      try {
        if (!failed && afterFns.length) emit1(afterFns,id);
      } finally { activate(previous); }
    },
    destroy(frame) { deferDestroy(frame.id); },
  };

  // @ref LLP 0019.003#4-scheduling — deliver destroy hooks after both
  // queues drain. Retain IDs only, never the callback or its arguments.
  function deferDestroy(id) {
    if (destroyFns.length) destroyed.push(id);
  }
  ctx.flushAsyncDestroy = () => {
    if (!destroyed.length) return false;
    const ids = destroyed.splice(0);
    invoke(unscoped({}), () => {
      for (const id of ids) if (destroyFns.length) emit1(destroyFns,id);
    },undefined,[]);
    return true;
  };
  // @ref LLP 0019.003#43-async-context — ticks already own a validated
  // callback and its argument vector. Enter the frame without spreading
  // the vector through the public variadic AsyncResource API.
  function captureTask(callback,frame,args) {
    return () => {
      try { return runInScope(frame,callback,undefined,args); }
      finally { deferDestroy(frame.id); }
    };
  }
  function captureTick(fn,args) {
    if (ctx.standalone && !hooks.size && !domains.link) {
      const resource = {callback:fn,args:args.length ? args : undefined};
      return {fn,args,frame:{id:++nextId,trigger:current.id,resource,stores:current.stores,dispatch:undefined}};
    }
    const owner = {callback:fn,args:args.length ? args : undefined};
    const resource = new AsyncResource("TickObject",undefined,wrap,owner);
    return {fn:captureTask(ctx.turn(fn,!args.length),resource._frame,args),args:null};
  }
  // Consecutive ticks change straight from one frame to the next. The end of
  // the drain returns to the frame from before the first. A tick can start
  // another drain, which must return to the frame of that tick.
  let outer;
  function beginTicks() {
    const saved = outer;
    outer = undefined;
    return saved;
  }
  function endTicks(saved) {
    if (outer && current !== outer) activate(outer);
    outer = saved;
  }
  function runTick(tick) {
    if (hooks.size || domains.resume) {
      endTicks();
      captureTask(ctx.turn(tick.fn,!tick.args.length),tick.frame,tick.args)();
      return;
    }
    const {fn,args,frame} = tick;
    outer ??= current;
    activate(frame);
    try {
      if (args.length) Reflect.apply(fn,undefined,args);
      else fn();
    } catch (err) { ctx.uncaught(err); }
    deferDestroy(frame.id);
  }
  let enqueueMicrotask;
  // The VM calls the active dispatcher with each queued callback. Queue under
  // one that enters the task's own frame, so that nothing else wraps it.
  // @ref LLP 0019.003#43-async-context — one closure per tracked microtask
  function queueTracked(callback) {
    const frame = new AsyncResource("Microtask")._frame;
    setContext(fn => {
      if (hooks.size || domains.resume) return ctx.turn(captureTask(fn,frame,[]),true)();
      const saved = current;
      activate(frame);
      let failed = false, error;
      try { fn(); } catch (err) { failed = true; error = err; }
      if (current !== saved) activate(saved);
      deferDestroy(frame.id);
      if (failed) ctx.uncaught(error);
    });
    try { enqueueMicrotask(callback); }
    finally { setContext(current.dispatch); }
  }
  // Route uncaught errors from childless microtask jobs (queue_host_callback,
  // custom promise capabilities, FinalizationRegistry) through ctx.uncaught,
  // even when installed into an already locked VM whose queueMicrotask is frozen.
  if (ctx.standalone) host.asyncContext(undefined,err => { ctx.uncaught(err); });
  // A host installed into an already locked VM keeps its frozen binding.
  if (Object.getOwnPropertyDescriptor(globalThis,"queueMicrotask")?.writable) {
    const enqueue = enqueueMicrotask = globalThis.queueMicrotask;
    const {queueMicrotask} = {
      queueMicrotask(callback) {
        validate(callback,"callback");
        if (enabled && ctx.standalone && !hooks.size && !domains.link) return queueTracked(callback);
        const run = enabled ? captureTask(callback,new AsyncResource("Microtask")._frame,[]) : callback;
        // Drop the VM reaction value. A microtask leaves its async scope
        // before reporting an uncaught exception, unlike a next tick.
        return enqueue(ctx.standalone ? () => {
          try { run(); } catch (err) { ctx.uncaught(err); }
        } : () => { run(); });
      },
    };
    globalThis.queueMicrotask = Object.freeze(host.leaf && ctx.standalone ?
      host.leaf(queueMicrotask,"queueMicrotask","queueMicrotask") : queueMicrotask);
  }

  // @ref LLP 0019.003#43-async-context — synchronous crypto jobs have
  // an identity for hooks, but never enter a callback scope. A hook may
  // keep the job alive, so hold only the ID for later destruction.
  let syncJobs;
  ctx.initSyncJob = (type, Job) => {
    if (!hooks.size) return;
    const owner = new Job();
    const resource = new AsyncResource(type,undefined,wrap,owner);
    syncJobs ??= new FinalizationRegistry(id => { if (destroyFns.length) emit1(destroyFns,id); });
    syncJobs.register(owner,resource.asyncId());
  };
  ctx.asyncTracking = () => enabled;
  ctx.captureCallback = (fn, type, repeat = false, owner) => {
    if (!enabled) return fn;
    const resource = owner ? new AsyncResource(type,undefined,wrap,owner) : new AsyncResource(type);
    function dispatch(...args) {
      try { return resource.runInAsyncScope(fn, this, ...args); }
      finally { if (!repeat) resource.emitDestroy(); }
    }
    dispatch.destroy = () => resource.emitDestroy();
    return dispatch;
  };
  installCapture(ctx,AsyncLocalStorage);
  ctx.restoreContext = () => {
    if (enabled) activate(current);
    if (hooks.size) {
      runJob = runJobHooked;
      host.asyncContext(promiseHook, false, hookMask);
    }
  };
  // @ref LLP 0019.003#43-async-context — pool events run in the context of the pool's creation.
  class EventEmitterAsyncResource extends ctx.EventEmitter {
    constructor(options = {}) {
      super(options);
      if (typeof options === "string") options = {name:options};
      const name = options.name ?? (new.target === EventEmitterAsyncResource ? undefined : new.target.name);
      if (typeof name !== "string")
        throw Object.assign(new TypeError('The "options.name" property must be of type string'), {code:"ERR_INVALID_ARG_TYPE"});
      this._resource = new AsyncResource(name, options);
      this._resource.eventEmitter = this;
    }
    get asyncResource() { return this._resource; }
    get asyncId() { return this._resource.asyncId(); }
    get triggerAsyncId() { return this._resource.triggerAsyncId(); }
    emitDestroy() { this._resource.emitDestroy(); }
    emit(name, ...args) {
      return this._resource.runInAsyncScope(ctx.EventEmitter.prototype.emit,this,name,...args);
    }
  }
  ctx.EventEmitter.EventEmitterAsyncResource = EventEmitterAsyncResource;
  ctx.bindContext = fn => {
    const frame = current;
    return function (...args) { return invoke(frame, fn, this, args, true); };
  };
  ctx.modules["node:async_hooks"] = {
    AsyncLocalStorage, AsyncResource, createHook,
    executionAsyncId: () => current.id,
    triggerAsyncId: () => current.trigger,
    executionAsyncResource: () => current.resource,
  };

  // @ref LLP 0019.003#4-scheduling — async iteration owns its listeners and
  // releases them on return, abort, stream closure or error.
  const events = ctx.EventEmitter;
  const limits = new WeakMap();
  const invalid = name => Object.assign(new TypeError("Invalid " + name), {code:"ERR_INVALID_ARG_TYPE"});
  const abortError = signal => Object.assign(new Error("The operation was aborted"),
    {name:"AbortError", code:"ABORT_ERR", cause:signal.reason});
  function checkOptions(options, timer = false) {
    if (!options || typeof options !== "object" || Array.isArray(options))
      throw ctx.argumentTypeError("options", "object", options);
    const {signal} = options;
    if (signal !== undefined && (!(signal instanceof EventTarget) || typeof signal.aborted !== "boolean"))
      throw ctx.argumentTypeError("options.signal", "an instance of AbortSignal", signal);
    if (timer && options.ref !== undefined && typeof options.ref !== "boolean")
      throw ctx.argumentTypeError("options.ref", "boolean", options.ref);
    if (signal?.aborted) throw abortError(signal);
    return signal;
  }
  events.getMaxListeners = emitter => {
    if (typeof emitter?.getMaxListeners === "function") return emitter.getMaxListeners();
    if (emitter instanceof EventTarget)
      return limits.get(emitter) ?? (emitter instanceof AbortSignal ? 0 : events.defaultMaxListeners);
    throw invalid("emitter");
  };
  events.setMaxListeners = (n = events.defaultMaxListeners, ...targets) => {
    if (typeof n !== "number") throw invalid("n");
    if (!(n >= 0))
      throw Object.assign(new RangeError("Invalid listener count"), {code:"ERR_OUT_OF_RANGE"});
    if (!targets.length) events.defaultMaxListeners = n;
    for (const target of targets) {
      if (typeof target?.setMaxListeners === "function") target.setMaxListeners(n);
      else if (target instanceof EventTarget) limits.set(target,n);
      else throw invalid("event target");
    }
  };
  events.on = (emitter, name, options = {}) => {
    const signal = checkOptions(options);
    const high = options.highWaterMark ?? options.highWatermark ?? Number.MAX_SAFE_INTEGER;
    const low = options.lowWaterMark ?? options.lowWatermark ?? 1;
    const web = typeof emitter?.on !== "function";
    if (web && typeof emitter?.addEventListener !== "function") throw invalid("emitter");
    if (!Number.isSafeInteger(high) || !Number.isSafeInteger(low) || low < 1 || high < 1)
      throw Object.assign(new RangeError("Invalid event queue water mark"), {code:"ERR_OUT_OF_RANGE"});
    if (options.close !== undefined && !Array.isArray(options.close)) throw invalid("options.close");
    return ctx.iterateEvents(emitter, name, {
      high, low, close:options.close,
      onAbort:signal && (fail => events.addAbortListener(signal, () => fail(abortError(signal)))),
    });
  };

  const timers = ctx.modules["node:timers"];
  // The native promises and scheduler retain their clock. A mock can target
  // each public timer separately without changing a previously imported method.
  function timerPromises(timers) {
    // @ref LLP 0019.003#4-scheduling — promise timers reject a nonnumeric
    // delay before allocating a handle or subscribing to an abort signal.
    function validateDelay(delay) {
      if (typeof delay !== "number") throw ctx.argumentTypeError("delay", "number", delay);
    }
    function promiseTimer(delay, value, options, immediate) {
      return new Promise((resolve, reject) => {
        validateDelay(delay);
        const signal = checkOptions(options, true);
        let abort;
        function complete() { abort?.[Symbol.dispose](); resolve(value); }
        const timer = immediate ? timers.setImmediate(complete) : timers.setTimeout(complete, delay);
        if (options.ref === false) timer.unref();
        if (signal) abort = events.addAbortListener(signal, () => {
          if (immediate) timers.clearImmediate(timer);
          else timers.clearTimeout(timer);
          reject(abortError(signal));
        });
      });
    }
    return {
      setTimeout(delay, value, options = {}) {
        return promiseTimer(delay === undefined ? 1 : delay, value, options, false);
      },
      setImmediate(value, options = {}) { return promiseTimer(0, value, options, true); },
      async *setInterval(delay = 1, value, options = {}) {
        validateDelay(delay);
        const signal = checkOptions(options, true);
        let count = 0, wake;
        const interval = timers.setInterval(() => { count++; wake?.(); }, delay);
        if (options.ref === false) interval.unref();
        const abort = signal && events.addAbortListener(signal, () => {
          timers.clearInterval(interval);
          wake?.();
        });
        try {
          while (!signal?.aborted) {
            if (!count) await new Promise(resolve => { wake = resolve; });
            wake = undefined;
            while (count) { count--; yield value; }
          }
          throw abortError(signal);
        } finally {
          timers.clearInterval(interval);
          abort?.[Symbol.dispose]();
        }
      },
    };
  }
  ctx.timerPromises = timerPromises;
  const native = timerPromises({...timers});
  class Scheduler {
    constructor() { throw Object.assign(new TypeError("Illegal constructor"), {code:"ERR_ILLEGAL_CONSTRUCTOR"}); }
    yield() {
      checkScheduler(this);
      return native.setImmediate();
    }
    wait(delay, options = {}) {
      checkScheduler(this);
      return native.setTimeout(delay, undefined, options);
    }
  }
  const scheduler = Object.create(Scheduler.prototype);
  function checkScheduler(receiver) {
    if (receiver !== scheduler)
      throw Object.assign(new TypeError("Value of this must be a Scheduler"), {code:"ERR_INVALID_THIS"});
  }
  Object.assign(timers.promises, native, {scheduler});
  const custom = Symbol.for("nodejs.util.promisify.custom");
  timers.setTimeout[custom] = timers.promises.setTimeout;
  timers.setImmediate[custom] = timers.promises.setImmediate;
}

// @ref LLP 0019.003#4-scheduling — only promises still unobserved at
// the end of a turn reach this hook. Do not retain a reported promise.
function installRejections(handle) {
  const ctx = handle._ctx, {proc,uncaught,turn} = ctx;
  const ids = new WeakMap();
  let nextId = 0, mode = "throw";
  const origin = "unhandledRejection";
  const explanation = "This error originated either by throwing inside of an async function " +
    "without a catch block, or by rejecting a promise which was not handled with .catch().";
  function describe(reason) {
    try { return String(reason); }
    catch { return "<unprintable>"; }
  }
  function fail(reason) {
    let error = reason;
    if (!(reason instanceof Error)) {
      error = new Error(explanation + ' The promise rejected with the reason "' + describe(reason) + '".');
      error.name = "UnhandledPromiseRejection";
      error.code = "ERR_UNHANDLED_REJECTION";
    }
    uncaught(error,origin);
  }
  function warn(reason,id) {
    const kind = "UnhandledPromiseRejectionWarning";
    let detail;
    try { detail = reason?.stack; } catch {}
    proc.emitWarning(typeof detail === "string" ? detail : describe(reason),kind);
    proc.emitWarning("Unhandled promise rejection. " + explanation +
      " To terminate the node process on unhandled promise rejection, use the CLI flag " +
      "`--unhandled-rejections=strict` (see https://nodejs.org/api/cli.html#cli_unhandled_rejections_mode)." +
      " (rejection id: " + id + ")",kind);
  }
  const emit = turn((...args) => proc.emit(...args));
  function report(promise,reason) {
    const id = ++nextId;
    ids.set(promise,id);
    if (mode === "strict") fail(reason);
    const observed = ctx.rejectInDomain?.(reason) ?? emit(origin,reason,promise);
    if (observed === undefined) return; // The listener itself threw.
    if (mode === "warn") warn(reason,id);
    else if (!observed && mode === "throw") fail(reason);
    else if (!observed && (mode === "strict" || mode === "warn-with-error-code")) {
      warn(reason,id);
      if (mode === "warn-with-error-code") proc.exitCode = 1;
    }
  }
  handle.onRejection = (promise,handled,reason,context) => {
    if (!handled) return context ? context(report,promise,reason) : report(promise,reason);
    const id = ids.get(promise);
    ids.delete(promise);
    if (emit("rejectionHandled",promise) === false) {
      const warning = new Error("Promise rejection was handled asynchronously (rejection id: " + id + ")");
      proc.emitWarning(Object.assign(warning,{name:"PromiseRejectionHandledWarning",id}));
    }
  };
  // @ref LLP 0019.003#6-source-loader — the stable and experimental
  // spellings set the same switch. The final occurrence wins.
  ctx.requireModuleFlag = flag => {
    if (flag === "--require-module" || flag === "--experimental-require-module") return true;
    if (flag === "--no-require-module" || flag === "--no-experimental-require-module") return false;
  };
  handle.runtimeFlags = (flags, explicit = flags) => {
    proc.execArgv = explicit.slice();
    ctx.resetWarnings();
    for (let i = 0; i < flags.length; i++) {
      const flag = flags[i];
      const warning = ctx.warningOption(flags,i,true);
      if (warning >= i) i = warning;
      else if (flag.startsWith("--report-") || flag.startsWith("--no-report-")) {
        const end = ctx.reportOption?.(flags,i,true);
        if (end >= i) i = end;
      } else if (flag === "--env-file" || flag === "--env-file-if-exists" ||
          flag === "--require" || flag === "-r" || flag === "--import" || flag === "--loader" ||
          flag === "--experimental-loader" || flag === "--conditions" || flag === "-C") i++;
      else if (flag === "--unhandled-rejections") mode = flags[++i];
      else if (flag.startsWith("--unhandled-rejections=")) mode = flag.slice(flag.indexOf("=")+1);
    }
    ctx.configureWarnings();
  };
}

// @ref LLP 0019.003#6-source-loader — launchers query the options accepted
// by the source runner. Keep membership separate from mutable Set slots.
function environmentFlags() {
  const names = new Set([
    "-r","--require","--import","--loader","--experimental-loader","-C","--conditions",
    "--experimental-import-meta-resolve","--experimental-strip-types","--max-old-space-size","--expose-gc",
    "--unhandled-rejections","--disable-warning","--redirect-warnings","--trace-require-module",
    "--report-dir","--report-directory","--report-filename",
  ]);
  for (const name of [
    "enable-source-maps","strip-types","require-module","experimental-require-module",
    "warnings","trace-warnings","deprecation","trace-deprecation","throw-deprecation",
    "pending-deprecation","report-compact","report-exclude-env","report-exclude-network",
    "report-uncaught-exception","preserve-symlinks","preserve-symlinks-main",
  ]) {
    names.add("--" + name);
    names.add("--no-" + name);
  }
  class NodeEnvironmentFlagsSet extends Set {
    get size() { return names.size; }
    has(flag) {
      if (typeof flag !== "string") return false;
      flag = flag.replaceAll("_","-");
      if (!flag.startsWith("-")) return names.has((flag.length === 1 ? "-" : "--") + flag);
      const eq = flag.indexOf("=");
      return names.has(eq < 0 ? flag : flag.slice(0,eq));
    }
    add() { return this; }
    delete() { return false; }
    clear() {}
    values() { return names.values(); }
    entries() { return names.entries(); }
    forEach(callback, receiver) {
      for (const key of names) Reflect.apply(callback,receiver,[key,key,this]);
    }
  }
  const proto = NodeEnvironmentFlagsSet.prototype;
  for (const key of ["keys",Symbol.iterator])
    Object.defineProperty(proto,key,{value:proto.values});
  Object.freeze(proto);
  Object.freeze(NodeEnvironmentFlagsSet);
  return Object.freeze(new NodeEnvironmentFlagsSet());
}

// @ref LLP 0019.003#4-scheduling — monitors see every exception first.
// A primary callback consumes it regardless of its return value. Additional
// callbacks get a chance, newest first, only in the absence of a primary.
function installCapture(ctx, AsyncLocalStorage) {
  const {proc,modules} = ctx;
  let primary = null, report, domains;
  const callbacks = [];
  proc.domain = null;
  proc.hasUncaughtExceptionCaptureCallback = function hasUncaughtExceptionCaptureCallback() {
    return primary !== null || !!domains?.listening();
  };
  proc.setUncaughtExceptionCaptureCallback = function setUncaughtExceptionCaptureCallback(fn) {
    if (fn !== null && typeof fn !== "function")
      throw ctx.argumentTypeError("fn","function or null",fn);
    if (fn !== null && proc.hasUncaughtExceptionCaptureCallback())
      throw Object.assign(new Error("`process.setupUncaughtExceptionCapture()` was called while a capture callback was already active"),
        {code:"ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET"});
    if (primary === fn) return;
    primary = fn;
    if (!callbacks.length && proc.report) {
      if (fn) report = proc.report.reportOnUncaughtException;
      proc.report.reportOnUncaughtException = fn ? false : report;
    }
  };
  proc.addUncaughtExceptionCaptureCallback = function addUncaughtExceptionCaptureCallback(fn) {
    if (typeof fn !== "function") throw ctx.argumentTypeError("fn","function",fn);
    if (!callbacks.length && !primary && proc.report) proc.report.reportOnUncaughtException = false;
    callbacks.push(fn);
  };
  ctx.captureException = err => {
    if (primary) { primary(err); return true; }
    if (domains?.capture(err)) return true;
    for (let i = callbacks.length - 1; i >= 0; --i) {
      const handle = callbacks[i];
      if (handle(err)) return true;
    }
    return false;
  };
  Object.defineProperty(modules,"node:domain",{
    enumerable:true,
    get() {
      domains ??= installDomains(ctx,new AsyncLocalStorage({defaultValue:{stack:[],active:null}}),() => {
        if (primary) proc.setUncaughtExceptionCaptureCallback(null);
      });
      return domains.api;
    },
  });
}

// @ref LLP 0019.003#43-async-context — only the active domain travels
// with a continuation. Its synchronous parents stay on the calling stack.
function installDomains(ctx, storage, releasePrimary) {
  const {proc,EventEmitter,domains} = ctx;
  const state = () => storage.getStore();
  const set = (stack,active = stack[stack.length - 1]) => storage.enterWith({stack,active});
  domains.resume = saved => {
    const {stack,active} = state();
    if (stack.length > 1) set([active]);
    // With no domain to enter, retain the idle loop's empty state.
    if (!active) {
      const idle = saved.stores.get(storage._key);
      if (idle && !idle.stack.length && idle.active !== active) storage.enterWith(idle);
    }
  };
  const link = (target,value) => Object.defineProperty(target,"domain",{
    value, configurable:true, writable:true, enumerable:false,
  });
  function annotate(err,owner,thrown) {
    if (!err || typeof err !== "object" || !Object.isExtensible(err)) return;
    link(err,owner);
    err.domainThrown = thrown;
    return true;
  }
  // A synchronous exception must retain its domain until the host decides
  // whether it escaped user code. Only normal returns unwind here.
  function call(owner,fn,receiver,args) {
    owner.enter();
    const result = Reflect.apply(fn,receiver,args);
    owner.exit();
    return result;
  }
  class Domain extends EventEmitter {
    constructor() { super(); this.members = []; }
    enter() {
      releasePrimary();
      set([...state().stack,this]);
    }
    exit() {
      const stack = state().stack, index = stack.lastIndexOf(this);
      if (index >= 0) set(stack.slice(0,index));
    }
    add(member) {
      if (member.domain === this) return;
      if (member instanceof Domain) {
        for (let parent = this; parent; parent = parent.domain) if (parent === member) return;
      }
      member.domain?.remove(member);
      link(member,this);
      this.members.push(member);
    }
    remove(member) {
      if (member.domain !== this) return;
      link(member,null);
      const index = this.members.indexOf(member);
      if (index >= 0) this.members.splice(index,1);
    }
    run(fn,...args) { return call(this,fn,this,args); }
    bind(fn) {
      const owner = this;
      return link(function bound(...args) { return call(owner,fn,this,args); },owner);
    }
    intercept(fn) {
      const owner = this;
      return function intercepted(err,...args) {
        if (!(err instanceof Error)) return call(owner,fn,this,args);
        if (annotate(err,owner,false)) err.domainBound = fn;
        owner.emit("error",err);
      };
    }
  }
  function createDomain() { return new Domain(); }
  const api = {
    get _stack() { return state().stack; },
    Domain,createDomain,create:createDomain,
    get active() { return state().active; },
    set active(value) { set(state().stack,value); },
  };
  Object.defineProperty(proc,"domain",{
    configurable:true, enumerable:true,
    get() { return state().active; },
    set(value) { set(state().stack,value); },
  });

  // Install event ownership only on first import. Explicit membership
  // also works for emitters that predate that import.
  domains.link = resource => {
    const owner = state().active;
    if (owner && Object.isExtensible(resource)) link(resource,owner);
  };
  EventEmitter.usingDomains = true;
  const init = EventEmitter.init, emit = EventEmitter.prototype.emit;
  EventEmitter.init = function(options) {
    link(this,this instanceof Domain ? null : state().active || null);
    init.call(this,options);
  };
  EventEmitter.prototype.emit = function(type,...args) {
    const owner = this.domain;
    if (!owner || this === proc) return emit.call(this,type,...args);
    if (type !== "error" || this._events?.error) return call(owner,emit,this,[type,...args]);
    const err = args[0] || Object.assign(new Error("Unhandled error."),{code:"ERR_UNHANDLED_ERROR"});
    if (annotate(err,owner,false)) err.domainEmitter = this;
    const saved = state();
    let end = saved.stack.lastIndexOf(owner);
    while (end > 0 && saved.stack[end-1] === owner) end--;
    const parents = saved.stack.slice(0,Math.max(end,0));
    set(parents,parents[parents.length-1] || null);
    owner.emit("error",err);
    storage.enterWith(saved);
    return false;
  };

  function listening() { return state().stack.some(d => d.listenerCount("error")); }
  function capture(err) {
    const stack = state().stack;
    if (!stack.length) return false;
    let rethrow = false;
    for (let i = stack.length - 1; i >= 0; --i) {
      const owner = stack[i];
      if (!owner.listenerCount("error")) continue;
      set(stack.slice(0,i));
      annotate(err,owner,true);
      try {
        owner.emit("error",err);
        set([],null);
        return true;
      } catch (next) { err = next; rethrow = true; }
    }
    set([],null);
    if (rethrow) throw err;
    return false;
  }
  const reject = ctx.turn((owner,reason) => owner.emit("error",reason));
  ctx.rejectInDomain = reason => {
    const owner = state().active;
    if (!owner) return;
    owner.exit();
    reject(owner,reason);
    return true;
  };
  domains.callback = receiver => {
    const owner = receiver.domain;
    return owner instanceof Domain ? owner : undefined;
  };
  domains.listening = listening;
  return {api,listening,capture};
}
