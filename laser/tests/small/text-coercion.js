// Observe coercion and dispatch order, including abrupt completion.
let events = "";
function record(k, v) {
  return { [Symbol.toPrimitive](hint) { events += k + hint[0]; return v; } };
}
function attempt(f) {
  events = "";
  try { console.log(JSON.stringify(f()), events); }
  catch (e) { console.log(typeof e === "string" ? e : e.name, events); }
}
let P = String.prototype;
let self = record("s", "Ab¢Ωa");
let needle = record("t", "b");
let pos = record("p", 1);
let insert = record("i", "<$&>");
for (let op of ["includes","startsWith","endsWith","indexOf","lastIndexOf","split"]) {
  attempt(() => P[op].call(self, needle, pos));
}
for (let op of ["slice","substring","substr"]) {
  attempt(() => P[op].call(self, record("a", -0.8), record("b", 3.5)));
}
for (let op of ["replace","replaceAll"]) {
  attempt(() => P[op].call(self, needle, insert));
  attempt(() => P[op].call(self, record("n", "missing"), insert));
}
for (let sym of ["replace","split","match","matchAll","search"]) {
  let v = {[Symbol[sym]](s, x) {
    events += "method" + (s === self) + (this === v) + arguments.length; return 9;
  }};
  attempt(() => P[sym].call(self, v, pos));
  attempt(() => P[sym].call(null, v, pos));
  attempt(() => P[sym].call(self, {[Symbol[sym]]:true}));
  attempt(() => P[sym].call(self, {get [Symbol[sym]]() {throw "get";}}));
}
let r = {get [Symbol.match]() { events += "match"; return true; },
  get flags() { events += "flags"; return record("f", "g"); },
  get [Symbol.replace]() { events += "replace"; return () => "yes"; }};
attempt(() => P.replaceAll.call(self, r, insert));
attempt(() => P.includes.call(self, r, pos));
let nonglobal = {[Symbol.match]:true, get flags() { return undefined; }};
attempt(() => P.matchAll.call(self, nonglobal));
attempt(() => P.replaceAll.call(self, /./, insert));
attempt(() => P.matchAll.call(self, /./));
attempt(() => P.includes.call(self, Object.assign(/a/, {[Symbol.match]:false})));
attempt(() => P.split.call(self, record("t",""), record("l",0)));
attempt(() => P.split.call(self, {toString(){throw "separator";}}, 0));
attempt(() => P.padEnd.call(self, 3, {toString(){throw "pad";}}));
attempt(() => P.padStart.call(self, Infinity, ""));
attempt(() => P.padStart.call(self, Infinity, "x"));
attempt(() => P.repeat.call(self, Infinity));
attempt(() => P.repeat.call("", 1e200));
attempt(() => P.repeat.call(self, -0.8));
attempt(() => P.substr.call(self, 2, -Infinity));
attempt(() => P.normalize.call(self, "NFC\0"));
attempt(() => P.normalize.call(self, record("f","NFX")));
attempt(() => String.fromCodePoint(1.5, record("x",2)));
attempt(() => String.fromCodePoint(0x110000));
attempt(() => String.fromCharCode(0x10000, NaN, -1, 0x1f600, 1e30, -3.9));
attempt(() => new String(Symbol("x")));
attempt(() => String.raw({raw:{get length(){events+="l";return 0;},get 0(){throw "no";}}}));
attempt(() => String.raw({raw:{0:"a", 1:"b", 2:"c", length:3}}, record("a","x")));
let symbol = Symbol("ok");
const old = Symbol.prototype.toString;
Symbol.prototype.toString = function () { throw "unexpected"; };
attempt(() => String(symbol));
Symbol.prototype.toString = old;
