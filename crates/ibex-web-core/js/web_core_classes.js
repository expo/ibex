// WHATWG DOM §2 (Event, CustomEvent, EventTarget), AbortController/AbortSignal,
// and W3C High Resolution Time Level 3 (Performance / performance).
//
// Compiled ahead of time into `.ibc` by `build.rs` (zero runtime compilation).
// @ref LLP 0010#layer-2-spec-closed-modular-opt-in-web-core-cratesibex-web-core — Tier 1 core WebIDL classes

export function init(bridge) {
  const INTERNAL_TOKEN = Object.create(null);
  const objectIsFrozen = Object.isFrozen;
  const TypeErrorCtor = TypeError;
  let nextSignalId = 1;

  // Private friend helpers bridged cleanly across Event / EventTarget / AbortSignal
  // via lexical closures (unforgeable — never exposed on globalThis!).
  let eventStartDispatch;
  let eventEndDispatch;
  let eventSetPassive;
  let eventIsImmediateStopped;
  let eventMakeTrusted;
  let installNodeEvents, nodeEvents = false;

  // One private field holds an event's booleans. An event under dispatch is
  // always at its target, so its phase and current target follow from that.
  const BUBBLES = 1, CANCELABLE = 2, COMPOSED = 4, PREVENTED = 8, TRUSTED = 16;
  const STOPPED = 32, STOPPED_NOW = 64, DISPATCHING = 128, PASSIVE = 256;

  class Event {
    static NONE = 0;
    static CAPTURING_PHASE = 1;
    static AT_TARGET = 2;
    static BUBBLING_PHASE = 3;

    #type;
    #flags = 0;
    #target = null;
    #timeStamp;

    static {
      // @ref LLP 0019.003#4-scheduling — Node shares the accessor on
      // the prototype. Keep the own Web IDL property in embedded realms.
      installNodeEvents = () => {
        const getter = { get isTrusted() { return (this.#flags & TRUSTED) !== 0; } };
        Object.defineProperty(Event.prototype, "isTrusted", {
          get: Object.getOwnPropertyDescriptor(getter, "isTrusted").get, enumerable: true,
        });
        nodeEvents = true;
      };
      eventStartDispatch = (ev, target, trusted) => {
        if (!(#type in ev)) {
          throw new TypeError("Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.");
        }
        const flags = ev.#flags;
        if (flags & DISPATCHING) {
          throw new DOMException("The event is already being dispatched.", "InvalidStateError");
        }
        // Public dispatchEvent always clears isTrusted; private host dispatch sets true.
        ev.#flags = flags & ~(STOPPED | STOPPED_NOW | TRUSTED) | DISPATCHING | (trusted === true ? TRUSTED : 0);
        ev.#target = target;
        return ev.#type;
      };
      // Returns false when a listener prevented the default action.
      eventEndDispatch = (ev) => {
        const flags = ev.#flags;
        ev.#flags = flags & ~(DISPATCHING | PASSIVE);
        return !(flags & PREVENTED);
      };
      eventSetPassive = (ev, flag) => {
        ev.#flags = flag ? ev.#flags | PASSIVE : ev.#flags & ~PASSIVE;
      };
      eventIsImmediateStopped = (ev) => (ev.#flags & STOPPED_NOW) !== 0;
      eventMakeTrusted = (type) => {
        const ev = new Event(type);
        ev.#flags |= TRUSTED;
        return ev;
      };
    }

    constructor(type, eventInitDict = undefined) {
      if (__ibex_argc() < 1) {
        throw new TypeError("Failed to construct 'Event': 1 argument required, but only 0 present.");
      }
      if (eventInitDict !== undefined && eventInitDict !== null && typeof eventInitDict !== "object" && typeof eventInitDict !== "function") {
        throw new TypeError("Failed to construct 'Event': parameter 2 is not of type 'EventInit'.");
      }
      this.#type = String(type);
      if (eventInitDict) {
        const bubbles = eventInitDict.bubbles ? BUBBLES : 0;
        const cancelable = eventInitDict.cancelable ? CANCELABLE : 0;
        this.#flags = bubbles | cancelable | (eventInitDict.composed ? COMPOSED : 0);
      }
      this.#timeStamp = bridge.perfNow();
      // WHATWG DOM §2.2 [LegacyUnforgeable] own non-configurable getter for `isTrusted`.
      if (!nodeEvents) Object.defineProperty(this, "isTrusted", {
        get: () => (this.#flags & TRUSTED) !== 0,
        enumerable: true,
        configurable: false,
      });
    }

    get type() { return this.#type; }
    get bubbles() { return (this.#flags & BUBBLES) !== 0; }
    get cancelable() { return (this.#flags & CANCELABLE) !== 0; }
    get composed() { return (this.#flags & COMPOSED) !== 0; }
    get defaultPrevented() { return (this.#flags & PREVENTED) !== 0; }
    get eventPhase() { return this.#flags & DISPATCHING ? 2 : 0; }
    get target() { return this.#target; }
    get srcElement() { return this.#target; }
    get currentTarget() { return this.#flags & DISPATCHING ? this.#target : null; }
    get timeStamp() { return this.#timeStamp; }

    get cancelBubble() { return (this.#flags & STOPPED) !== 0; }
    set cancelBubble(v) {
      if (v) this.#flags |= STOPPED;
    }

    get returnValue() { return !(this.#flags & PREVENTED); }
    set returnValue(v) {
      if (!v) this.preventDefault();
    }

    preventDefault() {
      const flags = this.#flags;
      if (flags & CANCELABLE && !(flags & PASSIVE)) this.#flags = flags | PREVENTED;
    }

    stopPropagation() {
      this.#flags |= STOPPED;
    }

    stopImmediatePropagation() {
      this.#flags |= STOPPED | STOPPED_NOW;
    }

    composedPath() {
      return this.#flags & DISPATCHING ? [this.#target] : [];
    }

    get [Symbol.toStringTag]() { return "Event"; }
  }
  Event.prototype.NONE = 0;
  Event.prototype.CAPTURING_PHASE = 1;
  Event.prototype.AT_TARGET = 2;
  Event.prototype.BUBBLING_PHASE = 3;

  class CustomEvent extends Event {
    #detail;

    constructor(type, eventInitDict = undefined) {
      if (__ibex_argc() < 1) {
        throw new TypeError("Failed to construct 'CustomEvent': 1 argument required, but only 0 present.");
      }
      if (eventInitDict !== undefined && eventInitDict !== null && typeof eventInitDict !== "object" && typeof eventInitDict !== "function") {
        throw new TypeError("Failed to construct 'CustomEvent': parameter 2 is not of type 'CustomEventInit'.");
      }
      super(type, eventInitDict);
      this.#detail = (eventInitDict !== undefined && eventInitDict !== null && "detail" in eventInitDict)
        ? eventInitDict.detail
        : null;
    }

    get detail() { return this.#detail; }
    get [Symbol.toStringTag]() { return "CustomEvent"; }
  }

  let updateSignalWatch, hasAbortListeners;
  let signalCheckBrand;
  let signalIsAborted;
  let signalReason;
  let signalAddInternalHook;
  let signalRemoveInternalHook;
  let targetDispatchTrusted;
  let listenerAccess;
  let reportListenerError;
  // @ref LLP 0019.003#45-worker-threads — sockets and message channels
  // must agree on the constructor, even in a host without network I/O.
  // Core alone neither creates the constructor nor exposes a global.
  let messageCtor, messagePorts;
  function messageEventClass(validate) {
    if (validate) messagePorts = validate;
    if (messageCtor) return messageCtor;
    const arrayFrom = Array.from;
    class MessageEvent extends Event {
      #data;
      #origin;
      #lastEventId;
      #source;
      #ports;

      constructor(type, init = undefined) {
        if (__ibex_argc() < 1) throw new TypeErrorCtor("MessageEvent constructor: 1 argument required, but 0 found.");
        if (init != null && typeof init !== "object" && typeof init !== "function")
          throw new TypeErrorCtor("Failed to construct 'MessageEvent': parameter 2 is not of type 'MessageEventInit'.");
        super(type, init);
        this.#data = init?.data ?? null;
        const origin = init?.origin;
        this.#origin = origin === undefined ? "" : `${origin}`;
        const last = init?.lastEventId;
        this.#lastEventId = last === undefined ? "" : `${last}`;
        this.#source = init?.source ?? null;
        const ports = init?.ports;
        this.#ports = messagePorts ? messagePorts(this.#source,ports) :
          (ports === undefined ? [] : arrayFrom(ports));
      }

      get data() { return this.#data; }
      get origin() { return this.#origin; }
      get lastEventId() { return this.#lastEventId; }
      get source() { return this.#source; }
      get ports() { return this.#ports; }
      get [Symbol.toStringTag]() { return "MessageEvent"; }
    }
    return messageCtor = MessageEvent;
  }
  const protectedOnce = Object.freeze({once:true});

  function parseListenerOptions(options) {
    if (options === undefined || options === null) {
      return { capture: false, once: false, passive: false, signal: undefined };
    }
    if (typeof options === "object" || typeof options === "function") {
      return {
        capture: Boolean(options.capture),
        once: Boolean(options.once),
        passive: Boolean(options.passive),
        signal: options.signal,
      };
    }
    return { capture: Boolean(options), once: false, passive: false, signal: undefined };
  }

  function parseCaptureOption(options) {
    if (options === undefined || options === null) return false;
    if (typeof options === "object" || typeof options === "function") return Boolean(options.capture);
    return Boolean(options);
  }

  class EventTarget {
    #listeners = new Map();

    static {
      // @ref LLP 0010#layer-2-spec-closed-modular-opt-in-web-core-cratesibex-web-core — the standalone
      // host needs copies of callbacks, never the private listener records or trusted dispatch.
      const add = EventTarget.prototype.addEventListener;
      hasAbortListeners = target => target.#listeners.get("abort")?.length > 0;
      listenerAccess = {
        installNodeEvents,
        messageEventClass,
        // @ref LLP 0019.003#4-scheduling — the standalone installer
        // supplies this policy. Embedded dispatch ignores return values.
        reportErrorsWith(report) { reportListenerError = report; },
        list(target, type) {
          const entries = target.#listeners.get(String(type));
          return entries ? entries.map(entry => entry.callback) : [];
        },
        watchAbort(target, fn) { add.call(target, "abort", fn, protectedOnce); },
        // The host follows a proxy to the object behind it.
        enableSignalProxies(proxyTarget) { signalTarget = proxyTarget; },
      };
      targetDispatchTrusted = (target, ev) => {
        return target.#dispatchInner(ev, true);
      };
    }

    constructor() {}

    addEventListener(type, callback, options = undefined) {
      if (__ibex_argc() < 2) {
        throw new TypeErrorCtor("Failed to execute 'addEventListener' on 'EventTarget': 2 arguments required.");
      }
      // Brand check via private field read.
      const map = this.#listeners;
      if (objectIsFrozen(this)) {
        throw new TypeErrorCtor("Cannot addEventListener on a frozen EventTarget");
      }
      const opts = parseListenerOptions(options);
      if (callback === null || callback === undefined) return;
      if (typeof callback !== "function" && typeof callback !== "object") {
        throw new TypeError("Failed to execute 'addEventListener' on 'EventTarget': callback must be a function or object.");
      }
      const typeStr = String(type);
      if (opts.signal !== undefined) {
        signalCheckBrand(opts.signal);
        if (signalIsAborted(opts.signal)) return;
      }
      let list = map.get(typeStr);
      if (list === undefined) {
        list = [];
        map.set(typeStr, list);
      }
      for (let i = 0; i < list.length; i++) {
        const e = list[i];
        if (!e.removed && e.callback === callback && e.capture === opts.capture) {
          return;
        }
      }
      const entry = {
        callback,
        capture: opts.capture,
        once: opts.once,
        resistStop: options === protectedOnce,
        passive: opts.passive,
        removed: false,
        signal: opts.signal,
        abortRemover: null,
      };
      if (opts.signal !== undefined) {
        const remover = () => {
          if (entry.removed) return;
          entry.removed = true;
          entry.abortRemover = null;
          const idx = list.indexOf(entry);
          if (idx >= 0) list.splice(idx, 1);
          if (typeStr === "abort") updateSignalWatch(this);
        };
        entry.abortRemover = remover;
        signalAddInternalHook(opts.signal, remover);
      }
      list.push(entry);
      if (typeStr === "abort") updateSignalWatch(this);
    }

    removeEventListener(type, callback, options = undefined) {
      if (__ibex_argc() < 2) {
        throw new TypeErrorCtor("Failed to execute 'removeEventListener' on 'EventTarget': 2 arguments required.");
      }
      const map = this.#listeners;
      if (objectIsFrozen(this)) {
        throw new TypeErrorCtor("Cannot removeEventListener on a frozen EventTarget");
      }
      if (callback === null || callback === undefined) return;
      const typeStr = String(type);
      const capture = parseCaptureOption(options);
      const list = map.get(typeStr);
      if (list === undefined) return;
      for (let i = 0; i < list.length; i++) {
        const e = list[i];
        if (!e.removed && e.callback === callback && e.capture === capture) {
          e.removed = true;
          if (e.signal !== undefined && e.abortRemover !== null) {
            signalRemoveInternalHook(e.signal, e.abortRemover);
            e.abortRemover = null;
          }
          list.splice(i, 1);
          if (typeStr === "abort") updateSignalWatch(this);
          break;
        }
      }
    }

    #dispatchInner(event, trusted) {
      const map = this.#listeners;
      if (event === null || event === undefined || typeof event !== "object") {
        throw new TypeError("Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.");
      }
      const typeStr = eventStartDispatch(event, this, trusted);
      let allowed;
      try {
        const list = map.get(typeStr);
        if (list !== undefined && list.length > 0) {
          // Snapshot current listeners so add/remove during dispatch follows DOM §2.9.
          const single = list.length === 1 && list[0];
          const snapshot = single || list.slice();
          const count = single ? 1 : snapshot.length;
          for (let i = 0; i < count; i++) {
            const entry = single || snapshot[i];
            // Nothing has run yet to remove or stop the first listener.
            if (i && (entry.removed || (eventIsImmediateStopped(event) && !entry.resistStop))) continue;
            if (entry.once) {
              entry.removed = true;
              if (entry.signal !== undefined && entry.abortRemover !== null) {
                signalRemoveInternalHook(entry.signal, entry.abortRemover);
                entry.abortRemover = null;
              }
              const idx = list.indexOf(entry);
              if (idx >= 0) list.splice(idx, 1);
              if (typeStr === "abort") updateSignalWatch(this);
            }
            if (entry.passive) eventSetPassive(event, true);
            const cb = entry.callback;
            try {
              let result;
              if (typeof cb === "function") {
                result = cb.call(this, event);
              } else if (cb !== null && typeof cb === "object") {
                const fn = cb.handleEvent;
                if (typeof fn === "function") {
                  result = fn.call(cb, event);
                }
              }
              if (reportListenerError && result != null) {
                const then = result.then;
                if (typeof then === "function") then.call(result, undefined, reportListenerError);
              }
            } catch (err) {
              if (reportListenerError) reportListenerError(err);
            } finally {
              if (entry.passive) eventSetPassive(event, false);
            }
          }
        }
      } finally {
        allowed = eventEndDispatch(event);
      }
      return allowed;
    }

    dispatchEvent(event) {
      if (__ibex_argc() < 1) {
        throw new TypeErrorCtor("Failed to execute 'dispatchEvent' on 'EventTarget': 1 argument required.");
      }
      if (objectIsFrozen(this)) {
        throw new TypeErrorCtor("Cannot dispatchEvent on a frozen EventTarget");
      }
      return this.#dispatchInner(event, false);
    }

    get [Symbol.toStringTag]() { return "EventTarget"; }
  }

  let abortSignalRun;
  let createAbortSignal;
  let signalTarget;

  class AbortSignal extends EventTarget {
    #id;
    #aborted = false;
    #reason = undefined;
    #onabort = null; // {fn, wrapper} from the first handler on
    #observed = false;
    #hooks;
    // What only composite and followed signals need. Most have neither.
    #links;

    static #source(ref) { return #id in ref ? ref : ref.deref(); }
    static #link(sig) {
      return sig.#links ??= {dependents: undefined, nextPrune: 16, sources: undefined, key: undefined, producer: undefined};
    }

    static {
      // @ref LLP 0019.003#4-scheduling — a timer or message channel
      // holds only the state. Keep its signal alive for direct observers
      // and observed composites, until the last observer goes away.
      function delivery(state) {
        return reason => {
          const sig = state.weak.deref();
          if (sig) abortSignalRun(sig, reason);
        };
      }
      listenerAccess.follow = () => {
        const signal = createAbortSignal(false, undefined);
        const state = AbortSignal.#link(signal).producer = {weak: new WeakRef(signal), active: null, count: 0};
        return {signal, deliver: delivery(state)};
      };
      function watchProducer(source, observed) {
        const state = source.#links?.producer;
        if (!state) return;
        state.count += observed ? 1 : -1;
        state.active = state.count ? source : null;
      }
      updateSignalWatch = sig => {
        if (!(#id in sig) || sig.#aborted) return;
        const observed = hasAbortListeners(sig) || sig.#hooks?.length > 0;
        if (sig.#observed === observed) return;
        sig.#observed = observed;
        const links = sig.#links;
        if (!links) return;
        watchProducer(sig, observed);
        if (!links.sources) return;
        for (const ref of links.sources) {
          const root = AbortSignal.#source(ref);
          if (!root) continue;
          root.#links.dependents.set(links.key, observed ? sig : undefined);
          watchProducer(root, observed);
        }
      };
      signalCheckBrand = (sig) => {
        if (sig === null || sig === undefined || typeof sig !== "object" || !(#id in sig)) {
          throw new TypeError("Expected an AbortSignal");
        }
      };
      signalIsAborted = (sig) => sig.#aborted;
      signalReason = (sig) => sig.#reason;
      signalAddInternalHook = (sig, fn) => {
        (sig.#hooks ??= []).push(fn);
        updateSignalWatch(sig);
      };
      signalRemoveInternalHook = (sig, fn) => {
        const hooks = sig.#hooks, idx = hooks ? hooks.indexOf(fn) : -1;
        if (idx >= 0) hooks.splice(idx, 1);
        updateSignalWatch(sig);
      };
      createAbortSignal = (aborted, reason) => {
        return new AbortSignal(INTERNAL_TOKEN, aborted, reason);
      };
      // WHATWG DOM §3.1.2 mark-before-fire: mark root and ALL non-aborted transitive
      // dependents with `resolvedReason` BEFORE firing any Rust host hooks or JS listeners.
      abortSignalRun = (rootSig, reason) => {
        if (rootSig.#aborted) return;
        const resolved = reason === undefined ? bridge.makeAbortError() : reason;
        const affected = [rootSig];
        for (let i = 0; i < affected.length; i++) {
          const cur = affected[i];
          cur.#aborted = true;
          cur.#reason = resolved;
          bridge.stampSignal(cur, cur.#id, true);
          const links = cur.#links;
          if (!links) continue;
          if (links.producer) links.producer.active = null;
          links.producer = undefined;
          if (links.dependents) {
            for (const key of links.dependents.keys()) {
              const dep = key.deref();
              if (dep && !dep.#aborted) affected.push(dep);
            }
            links.dependents = undefined;
          }
          if (links.sources) {
            for (const ref of links.sources) {
              const source = AbortSignal.#source(ref);
              if (!source || source.#aborted) continue;
              source.#links.dependents.delete(links.key);
              if (cur.#observed) watchProducer(source, false);
            }
            links.sources = undefined;
          }
        }
        // 1. Fire per-VM Rust host cancellation hooks & EventTarget signal removals.
        for (let i = 0; i < affected.length; i++) {
          const s = affected[i];
          bridge.fireAbortHooks(s.#id);
          const hooks = s.#hooks;
          if (!hooks) continue;
          s.#hooks = undefined;
          for (let j = 0; j < hooks.length; j++) {
            try { hooks[j](); } catch (_err) {}
          }
        }
        // 2. Dispatch trusted `Event("abort")` to JS listeners on each affected signal.
        for (let i = 0; i < affected.length; i++) {
          if (hasAbortListeners(affected[i])) targetDispatchTrusted(affected[i], eventMakeTrusted("abort"));
        }
      };
    }

    constructor(token, aborted, reason) {
      if (token !== INTERNAL_TOKEN) {
        throw Object.assign(new TypeErrorCtor("Illegal constructor"), {code: "ERR_ILLEGAL_CONSTRUCTOR"});
      }
      super();
      this.#id = nextSignalId++;
      this.#aborted = Boolean(aborted);
      this.#reason = this.#aborted ? reason : undefined;
      bridge.stampSignal(this, this.#id, this.#aborted);
    }

    // @ref LLP 0019.003#41-file-io — Node's read-only options wrappers
    // forward property access with a proxy receiver. Give them only the
    // two public reads, leaving the private brand and host hooks intact.
    get aborted() { return (#id in this ? this : signalTarget?.(this) ?? this).#aborted; }
    get reason() { return (#id in this ? this : signalTarget?.(this) ?? this).#reason; }

    get onabort() { return this.#onabort && this.#onabort.fn; }
    set onabort(fn) {
      const next = typeof fn === "function" ? fn : null;
      const handler = this.#onabort;
      if (handler !== null && next === null) {
        this.removeEventListener("abort", handler.wrapper);
        this.#onabort = null;
      } else if (handler !== null) handler.fn = next;
      else if (next !== null) {
        const added = {fn: next, wrapper: ev => { added.fn.call(this, ev); }};
        this.addEventListener("abort", added.wrapper);
        this.#onabort = added;
      }
    }

    throwIfAborted() {
      if (this.#aborted) {
        throw this.#reason;
      }
    }

    static abort(reason = undefined) {
      const r = reason === undefined ? bridge.makeAbortError() : reason;
      return createAbortSignal(true, r);
    }

    static timeout(milliseconds) {
      if (__ibex_argc() < 1) {
        throw new TypeError("Failed to execute 'timeout' on 'AbortSignal': 1 argument required.");
      }
      const n = Number(milliseconds);
      if (!Number.isFinite(n) || n < 0 || n > 9007199254740991) {
        throw new TypeError("Failed to execute 'timeout' on 'AbortSignal': Value is outside the 'unsigned long long' value range.");
      }
      const delay = Math.trunc(n);
      if (typeof setTimeout !== "function") {
        throw new TypeError("AbortSignal.timeout requires a host timer (setTimeout)");
      }
      const sig = createAbortSignal(false, undefined);
      setTimeout(() => {
        abortSignalRun(sig, new DOMException("The operation timed out.", "TimeoutError"));
      }, delay);
      return sig;
    }

    static any(signals) {
      function invalid(message) {
        return Object.assign(new TypeErrorCtor(message), {code: "ERR_INVALID_ARG_TYPE"});
      }
      const iterator = signals != null && (typeof signals === "object" || typeof signals === "function")
        && signals[Symbol.iterator];
      if (typeof iterator !== "function") throw invalid("signals cannot be converted to sequence.");
      const list = [];
      for (const sig of { [Symbol.iterator]() { return iterator.call(signals); } }) {
        if (sig === null || typeof sig !== "object" || !(#id in sig))
          throw invalid("signals[" + list.length + "] is not of type AbortSignal.");
        list.push(sig);
      }
      // Validate the entire sequence before choosing the first settled reason.
      for (const sig of list) {
        if (sig.#aborted) return createAbortSignal(true, sig.#reason);
      }
      // Flatten to unique roots in creation order. Intermediate composites
      // may be collected without interrupting propagation to descendants.
      const roots = new Set();
      for (const sig of list) {
        const sources = sig.#links?.sources;
        if (!sources) roots.add(sig);
        else for (const ref of sources) {
          const source = AbortSignal.#source(ref);
          if (source) roots.add(source);
        }
      }
      const out = createAbortSignal(false, undefined);
      const own = AbortSignal.#link(out);
      own.sources = [];
      own.key = new WeakRef(out);
      for (const root of roots) {
        const links = AbortSignal.#link(root);
        const deps = links.dependents ??= new Map();
        if (deps.size >= links.nextPrune) {
          for (const key of deps.keys()) {
            if (key.deref() === undefined) deps.delete(key);
          }
          links.nextPrune = 16 + deps.size * 2;
        }
        deps.set(own.key, undefined);
        // A live composite must keep inline producers reachable, even
        // when callers poll aborted instead of registering an observer.
        own.sources.push(links.producer ? root : new WeakRef(root));
      }
      return out;
    }

    get [Symbol.toStringTag]() { return "AbortSignal"; }
  }

  class AbortController {
    #signal;

    constructor() {
      this.#signal = createAbortSignal(false, undefined);
    }

    get signal() { return this.#signal; }

    abort(reason = undefined) {
      abortSignalRun(this.#signal, reason);
    }

    get [Symbol.toStringTag]() { return "AbortController"; }
  }

  class Performance extends EventTarget {
    #brand = true;

    constructor(token) {
      if (token !== INTERNAL_TOKEN) {
        throw new TypeError("Illegal constructor: Performance cannot be constructed directly");
      }
      super();
    }

    now() {
      void this.#brand;
      return bridge.perfNow();
    }

    get timeOrigin() {
      void this.#brand;
      return bridge.timeOrigin();
    }

    toJSON() {
      void this.#brand;
      return { timeOrigin: bridge.timeOrigin() };
    }

    get [Symbol.toStringTag]() { return "Performance"; }
  }

  // @ref LLP 0019.003#31-paths — let JS perform observable reads and
  // conversions in order, including IteratorClose on an invalid pair.
  // The native form encoder gets a dense list of alternating strings.
  const ownKeys = Reflect.ownKeys, apply = Reflect.apply;
  const create = Object.create, push = Array.prototype.push;
  const descriptor = Object.getOwnPropertyDescriptor, iterator = Symbol.iterator;
  const wellFormed = String.prototype.toWellFormed;
  function queryPairs(init) {
    const pairs = [];
    const method = init[iterator];
    if (method == null) {
      const indices = create(null);
      for (const key of ownKeys(init)) {
        if (!descriptor(init,key)?.enumerable) continue;
        const name = apply(wellFormed,key,[]);
        let index = indices[name];
        if (index === undefined) {
          index = indices[name] = pairs.length + 1;
          apply(push,pairs,[name]);
        }
        pairs[index] = `${init[key]}`;
      }
    } else {
      if (typeof method !== "function") {
        const err = new TypeErrorCtor("Query pairs must be iterable");
        err.code = "ERR_ARG_NOT_ITERABLE";
        throw err;
      }
      const invalid = () => {
        const err = new TypeErrorCtor("Each query pair must be an iterable [name, value] tuple");
        err.code = "ERR_INVALID_TUPLE";
        throw err;
      };
      // Node checks iterability before for-of obtains the actual method.
      for (const pair of init) {
        if (pair === null || (typeof pair !== "object" && typeof pair !== "function")) invalid();
        const inner = pair[iterator];
        if (typeof inner !== "function") invalid();
        let count = 0;
        for (const value of pair) {
          if (++count > 2) invalid();
          apply(push,pairs,[`${value}`]);
        }
        if (count !== 2) invalid();
      }
    }
    return pairs;
  }

  // Native dispatch does not infer required arguments from Web IDL.
  const params = URLSearchParams.prototype;
  for (const fn of [URL, URL.parse, URL.canParse, params.delete, params.get,
                    params.getAll, params.has, params.forEach]) {
    Object.defineProperty(fn,"length",{value:1});
  }
  for (const fn of [params.append, params.set]) {
    Object.defineProperty(fn,"length",{value:2});
  }

  const performanceInstance = new Performance(INTERNAL_TOKEN);

  globalThis.Event = Event;
  globalThis.CustomEvent = CustomEvent;
  globalThis.EventTarget = EventTarget;
  globalThis.AbortSignal = AbortSignal;
  globalThis.AbortController = AbortController;
  globalThis.Performance = Performance;
  globalThis.performance = performanceInstance;

  return {
    // @ref LLP 0019.003#63-script-contexts — keep native instances
    // independent of a DOM adapter's replacement global bindings.
    URL: URL.prototype,
    URLSearchParams: URLSearchParams.prototype,
    queryPairs,
    DOMException: DOMException.prototype,
    createAbortSignal,
    abortSignalRun,
    signalCheckBrand,
    signalIsAborted,
    signalReason,
    signalAddInternalHook,
    signalRemoveInternalHook,
    targetDispatchTrusted,
    listenerAccess,
    eventMakeTrusted,
  };
}
