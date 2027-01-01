"use strict";
// Every rule that a trap can break, every kind of wrong trap, and what is said about it.
const sym = Symbol("s"), none = Symbol(), out = [];
const show = (x) => typeof x === "string" ? JSON.stringify(x) : typeof x === "symbol" ? x.toString() : typeof x === "function" ? "fn" : Array.isArray(x) ? "[" + x.map(show).join() + "]" : x && typeof x === "object" ? "{" + Reflect.ownKeys(x).map((k) => String(k) + ":" + show(x[k])).join() + "}" : Object.is(x, -0) ? "-0" : String(x);
const tell = (what, f) => { let r; try { r = show(f()); } catch (e) { r = e instanceof Error ? e.name + ": " + e.message : "threw " + show(e); } console.log(what + " -> " + r); };
const fixed = (x) => Object.defineProperty({}, "a", { value: x }), setless = Object.defineProperty({}, "a", { get() { return 1; } }), getless = Object.defineProperty({}, "a", { set(x) {} });
const closed = Object.preventExtensions({ a: 1 }), P = (t, h) => new Proxy(t, h);
//# part
const gone = Proxy.revocable([], {}); gone.revoke();
{ const o = { isArray: () => Array.isArray(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { typeof: () => typeof gone.proxy }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { isView: () => ArrayBuffer.isView(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { concat: () => [].concat(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { json: () => JSON.stringify(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { stringof: () => Object.prototype.toString.call(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { text: () => `${gone.proxy}` }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { spread: () => [...gone.proxy] }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { over: () => ({ ...gone.proxy }) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { freeze: () => Object.freeze(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { isFrozen: () => Object.isFrozen(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { instanceof: () => gone.proxy instanceof Object }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { forin: () => { for (const k in gone.proxy); } }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { again: () => typeof new Proxy(gone.proxy, {}) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { handler: () => typeof new Proxy({}, gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { handler2: () => new Proxy({}, gone.proxy).a }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { valueOf: () => gone.proxy + 1 }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { assign: () => Object.assign({}, gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
//# part
{ const o = { entries: () => Object.entries(gone.proxy) }; for (const [name, f] of Object.entries(o)) tell("revoked " + name, f); }
