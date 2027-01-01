"use strict";
// A failed assignment asks no trap a second time, also if a proxy is among the prototypes.
const tell = (name, f) => { try { f(); console.log(name, "passed"); } catch (e) { console.log(name, e.message ?? e); } };
const log = [], noisy = target => new Proxy(target, new Proxy({}, { get: (_, trap) => (...a) => { log.push(trap + " " + String(a[1])); return Reflect[trap](...a); } }));
const getter = { get x() { return 1; } }, fixed = Object.freeze({ x: 1 });
tell("getter behind a proxy", () => { Object.create(noisy(Object.create(getter))).x = 2; });
tell("own getter of the target", () => { Object.create(noisy(getter)).x = 2; });
tell("read only", () => { Object.create(noisy(fixed)).x = 2; });
tell("cannot be extended", () => { Object.preventExtensions(Object.create(noisy({}))).x = 2; });
tell("trap says no", () => { Object.create(new Proxy({}, { set: () => false })).x = 2; });
tell("trap throws", () => { Object.create(new Proxy({ __proto__: getter }, { getOwnPropertyDescriptor() { throw 1; } })).x = 2; });
tell("proxy itself", () => { noisy(fixed).x = 2; });
tell("Reflect", () => { console.log(Reflect.set(Object.create(noisy(fixed)), "x", 2)); });
console.log(log.join("\n"));
