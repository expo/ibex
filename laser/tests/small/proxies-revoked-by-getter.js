// The function of a trap comes from a getter that revokes the proxy and makes much garbage. After that nobody else knows the handler, nor the target, nor what is on its way.
let junk = 0;
const waste = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "waste " + i }); junk += l.length; };
const show = (x) => { try { return typeof x === "function" ? "function " + x.tag : typeof x === "symbol" ? String(x) : JSON.stringify(x); } catch (e) { return e.message; } };
let n = 0;
const fresh = (what) => ({ what: what + " " + n++, list: [n, "t" + n] });
const made = (trap, f, target = fresh("target")) => {
  const its = { r: null };
  const handler = { name: "handler " + n++, get [trap]() { its.r.revoke(); its.r = null; waste(); return function (...a) { waste(); return f.call(this, ...a); }; } };
  its.r = Proxy.revocable(target, handler);
  return its.r.proxy;
};
const say = (what, f) => { let r; try { r = show(f()); } catch (e) { r = e.name + ": " + e.message; } console.log(what, r); };
const seen = function (what) { return (t, ...a) => { console.log(" ", what, typeof t === "function" ? "function" : show(t), ...a.map(show)); }; };
const all = function (give) { return function (...a) { console.log(" ", this.name, ...a.map((x) => typeof x === "function" ? "function" : show(x))); return give(...a); }; };
for (let i = 0; i < 3; i++) {
  say("get", () => made("get", all((t, k) => t.list.concat(k)))["key " + i]);
  say("get for another", () => Reflect.get(made("get", all((t, k, o) => [k, o.what])), "k" + i, fresh("receiver")));
  say("set", () => { made("set", all(() => true))["key " + i] = fresh("value"); });
  say("set no", () => { made("set", all(() => false))["key " + i] = fresh("value"); });
  say("set for another", () => Reflect.set(made("set", all((t, k, x, o) => o.what === "")), "k" + i, fresh("value"), fresh("receiver")));
  say("has", () => "key " + i in made("has", all((t, k) => k.length > 3)));
  say("has a number", () => i in made("has", all((t, k) => k === "" + i)));
  say("delete", () => delete made("deleteProperty", all(() => true))["key " + i]);
  say("delete no", () => delete made("deleteProperty", all(() => false))["key " + i]);
  say("own", () => Object.getOwnPropertyDescriptor(made("getOwnPropertyDescriptor", all((t, k) => ({ value: t, configurable: true, enumerable: true }))), "key " + i));
  say("define", () => Reflect.defineProperty(made("defineProperty", all((t, k, d) => d.value.what.length)), "key " + i, { value: fresh("value"), configurable: true }));
  say("define a pair", () => Reflect.defineProperty(made("defineProperty", all((t, k, d) => d.get() === d.set())), "key " + i, { get: () => i, set: () => i, configurable: true }));
  say("keys", () => Reflect.ownKeys(made("ownKeys", all((t) => ["a" + i, "b" + t.what, Symbol("s" + i)]))).map(String));
  say("above", () => Reflect.getPrototypeOf(made("getPrototypeOf", all((t) => t))));
  say("give", () => Reflect.setPrototypeOf(made("setPrototypeOf", all((t, p) => p.what)), fresh("prototype")));
  say("extensible", () => Reflect.isExtensible(made("isExtensible", all(() => true))));
  say("prevent", () => Reflect.preventExtensions(made("preventExtensions", all((t) => Object.freeze(t)))));
  say("call", () => made("apply", all((f, self, a) => [f(...a), self, a]), (...a) => a.length + i).call(fresh("this"), fresh("argument"), "text " + i));
  say("new", () => new (made("construct", all((f, a, g) => ({ a, same: typeof g })), function () {}))(fresh("argument"), "text " + i));
  say("new for another", () => Reflect.construct(made("construct", all((f, a, g) => ({ a, name: g.name })), function () {}), [fresh("argument")], class Other {}));
}
// The same where the getter gives nothing, so that the target is asked, which nobody knows any more
const none = (trap, target) => { const its = { r: null }; its.r = Proxy.revocable(target, { get [trap]() { its.r.revoke(); its.r = null; waste(); return undefined; } }); return its.r.proxy; };
for (let i = 0; i < 3; i++) {
  say("get", () => none("get", { get ["k" + i]() { waste(); return [show(this === undefined), i]; } })["k" + i]);
  say("set", () => { let got; Reflect.set(none("set", { set ["k" + i](x) { waste(); got = x; } }), "k" + i, fresh("value"), fresh("receiver")); return got; });
  say("has", () => "key " + i in none("has", { ["key " + i]: 1 }));
  say("own", () => Object.getOwnPropertyDescriptor(none("getOwnPropertyDescriptor", { ["key " + i]: fresh("value") }), "key " + i));
  say("delete", () => delete none("deleteProperty", Object.freeze({ ["key " + i]: 1 }))["key " + i]);
  say("set what is fixed", () => { none("set", Object.freeze({ ["key " + i]: 1 }))["key " + i] = 2; });
  say("set what isn't there", () => { none("set", Object.freeze({}))["key " + i] = 2; });
  say("set without a setter", () => { none("set", { get ["key " + i]() { return 1; } })["key " + i] = 2; });
  say("define what is fixed", () => Object.defineProperty(none("defineProperty", Object.freeze({ ["key " + i]: 1 })), "key " + i, { value: 2 }));
  say("define what isn't there", () => Object.defineProperty(none("defineProperty", Object.freeze({})), "key " + i, { value: 2 }));
  say("give what stays", () => Object.setPrototypeOf(none("setPrototypeOf", Object.freeze({})), fresh("prototype")));
  say("define", () => { const t = fresh("target"); Reflect.defineProperty(none("defineProperty", t), "key " + i, { value: fresh("value"), enumerable: true }); return t; });
  say("keys", () => Object.keys(none("ownKeys", { ["key " + i]: 1, b: 2 })));
  say("above", () => Reflect.getPrototypeOf(none("getPrototypeOf", Object.create(fresh("prototype")))));
  say("give", () => { const t = {}; Reflect.setPrototypeOf(none("setPrototypeOf", t), fresh("prototype")); return Object.getPrototypeOf(t); });
  say("prevent", () => { const t = {}; return [Reflect.preventExtensions(none("preventExtensions", t)), Object.isExtensible(t)]; });
  say("call", () => none("apply", function (...a) { waste(); return [this, a]; }).call(fresh("this"), fresh("argument"), "text " + i));
  say("new", () => new (none("construct", function (...a) { waste(); this.a = a; }))(fresh("argument"), "text " + i));
}
console.log(junk);
