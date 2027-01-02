// What the functions of Promise say when they are called on what they aren't for, or get what they can't use. How a message prints a function isn't their business.
const say = (name, f) => { try { const x = f(); console.log(name, "gave", typeof x); } catch (e) { console.log(name, e.constructor.name, e.message.split(" Received")[0].replace("() => {}", "function")); } };
for (const name of ["all", "allSettled", "any", "race", "resolve", "reject", "try", "withResolvers"]) {
  say(name + " on 1", () => Promise[name].call(1, []));
  say(name + " on undefined", () => Promise[name].call(undefined, []));
  say(name + " on an arrow", () => Promise[name].call(() => {}, []));
}
say("then on {}", () => Promise.prototype.then.call({}));
say("catch on {}", () => Promise.prototype.catch.call({}));
say("finally on 1", () => Promise.prototype.finally.call(1));
say("Promise()", () => Promise());
say("new Promise()", () => new Promise());
say("new Promise(1)", () => new Promise(1));
say("an executor is called twice", () => Promise.resolve.call(function (f) { f(() => {}, () => {}); f(() => {}, () => {}); }, 1));
say("an executor is called twice with nothing first", () => Promise.resolve.call(function (f) { f(); f(() => {}, () => {}); return {}; }, 1));
say("an executor is never called", () => Promise.resolve.call(function () {}, 1));
for (const name of ["setTimeout", "setInterval", "setImmediate", "queueMicrotask"]) say(name + " without a function", () => globalThis[name](1));
Promise.all(5).catch((e) => console.log("all(5)", e.constructor.name));
Promise.race().catch((e) => console.log("race()", e.constructor.name));
const p = new Promise((yes) => queueMicrotask(() => yes(p)));
p.catch((e) => console.log("itself", e.constructor.name, e.message));
