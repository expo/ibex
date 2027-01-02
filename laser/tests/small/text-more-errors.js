// What each method says and gives for what is no text, and in which order it asks its arguments.
const P = String.prototype, show = (x) => typeof x === "string" ? JSON.stringify(x) : Array.isArray(x) ? "[" + x.map(show).join() + "]" : typeof x === "object" && x ? "object" : String(x);
const tell = (what, f) => { let y; try { y = show(f()); } catch (e) { y = e instanceof Error ? e.name + ": " + (/ says |^(matchAll|replaceAll) (said so|no flags)$/.test(what) ? "said in other words" : e.message.replace("trimRight", "trimEnd").replace("trimLeft", "trimStart")) : "threw " + show(e); } console.log(what, y); };
const names = Object.getOwnPropertyNames(P).filter((n) => typeof P[n] === "function" && n !== "constructor" && P[n].name === n && !["anchor", "big", "blink", "bold", "fixed", "fontcolor", "fontsize", "italics", "link", "small", "strike", "sub", "sup"].includes(n)).sort();
const locales = (n) => n.includes("ocale") ? n === "localeCompare" ? 1 : 0 : 9; // what comes behind that is for ECMA-402, which this engine doesn't have
for (const n of names) {
  const call = (x, ...l) => P[n].call(x, ...l.slice(0, locales(n)));
  if (n !== "toString" && n !== "valueOf") { tell(n + " null", () => call(null, "a")); tell(n + " undefined", () => call(undefined)); }
  tell(n + " 12345", () => call(12345, "3", 2)); tell(n + " true", () => call(true, "r")); tell(n + " list", () => call([1, "b", 3], "b", "$&$&")); tell(n + " symbol", () => call(Symbol("x"), 1));
  tell(n + " sign", () => call("abc", Symbol("y"))); tell(n + " second", () => call("abc", "2", Symbol("z"))); tell(n + " big", () => call(10n, 1n)); tell(n + " nothing", () => call("aXb"));
  console.log(n, P[n].length, P[n].name);
}
tell("iterator null", () => P[Symbol.iterator].call(null)); tell("iterator 12", () => [...P[Symbol.iterator].call(12)]);
for (const n of names) {
  let log = ""; const it = (name, y) => ({ toString() { log += name + "s "; return String(y); }, valueOf() { log += name + "v "; return y; }, get [Symbol.match]() { log += name + "m "; }, get [Symbol.replace]() { log += name + "r "; }, get [Symbol.split]() { log += name + "p "; }, get [Symbol.search]() { log += name + "h "; }, get [Symbol.matchAll]() { log += name + "a "; } });
  tell(n + " asks", () => P[n].call(it("self", "a2b2c"), ...[it("x", 2), it("y", 1)].slice(0, locales(n)))); console.log(log);
}
for (const x of [-1, -0.5, -0.99, 0, NaN, Infinity, -Infinity, 1e300, 2 ** 29, 2 ** 30, 2 ** 53, "2", {}, undefined, null, -1n]) { tell("repeat " + String(x), () => "ab".repeat(x).length); tell("empty " + String(x), () => "".repeat(x)); tell("pad " + String(x), () => "ab".padStart(x).length); tell("pad empty " + String(x), () => "ab".padEnd(x, "").length); }
tell("points", () => String.fromCodePoint(65, 0x1f600, 0x10ffff, 0, 255, 256, "66", -0)); for (const x of [-1, 0x110000, 1.5, NaN, Infinity, "x", undefined, {}, "1.5", null]) tell("point " + String(x), () => String.fromCodePoint(65, x));
let after = 0; tell("point first", () => String.fromCodePoint(-1, { valueOf() { after++; return 65; } })); console.log(after);
tell("codes", () => String.fromCharCode(65, 0x1f600, -1, 65536 + 66, "67", 1e10, NaN, Infinity, 2 ** 32 + 68, true)); tell("no codes", () => String.fromCharCode() + String.fromCodePoint());
for (const x of [null, undefined, 1, "abc", {}, { raw: null }, { raw: "abc" }, { raw: { length: 2 } }, { raw: { length: "2", 0: "x", 1: "y", 2: "z" } }, { raw: { length: -1 } }, { raw: { length: NaN } }, { raw: [1, , 3] }]) tell("raw", () => String.raw(x, "-", 7, 8));
tell("raw", () => String.raw`a\n${1}b\u00e9${"é"}Ω${Symbol.name}`); tell("raw sign", () => String.raw({ raw: ["a", "b"] }, Symbol("q")));
for (const x of ["NFC", "nfc", "", "NFC\0", "NFKDx", "ＮＦＣ", null, "NFKD", { toString: () => "NFD" }]) tell("normalize", () => "\u00c5\u0041\u030a\ufb01".normalize(x));
tell("String", () => String()); tell("String", () => String(undefined)); tell("String", () => String(Symbol("a b"))); tell("new", () => new String(Symbol("a"))); tell("new", () => new String("xyz").length + new String().length + typeof new String("a")); tell("new", () => new String({ toString: () => "ok" }).valueOf());
class Sub extends String { get twice() { return this + this; } } tell("sub", () => new Sub("ab").twice + (new Sub("q") instanceof Sub)); tell("other", () => Object.getPrototypeOf(Reflect.construct(String, ["a"], Array)) === Array.prototype);
const was = Symbol.prototype.toString; Symbol.prototype.toString = () => "changed"; tell("String of a symbol", () => String(Symbol("still"))); Symbol.prototype.toString = was;
for (const n of ["includes", "startsWith", "endsWith", "matchAll", "replaceAll"]) { tell(n + " pattern", () => "a/b/".concat("c")[n](/b/, "x")); const e = /b/; e[Symbol.match] = false; tell(n + " no pattern", () => "a/b/"[n](e, "x")); tell(n + " said so", () => "a"[n]({ [Symbol.match]: 1, toString: () => "a" }, "x")); tell(n + " no flags", () => "a"[n]({ [Symbol.match]: 1, flags: undefined }, "x")); }
for (const f of ["match", "matchAll", "replace", "replaceAll", "search", "split"]) for (const v of [5, null, "f", {}]) tell(f + " says " + show(v), () => "abc"[f]({ [Symbol[f === "replaceAll" ? "replace" : f]]: v, toString: () => "b" }, "x") === undefined);
for (const f of ["match", "replace", "search", "split", "matchAll"]) tell(f + " own", () => "abc"[f]({ [Symbol[f]](...l) { return l.length + show(l[0]) + show(l[1]) + (this === l[0]); } }, "second"));
tell("match", () => "a1b2".match("[a-z]\\d")); tell("match", () => "a1".match()); tell("match", () => "anull".match(null).index); tell("match", () => "a".match("(")); tell("search", () => "a1b2".search("b.")); tell("search", () => "undefined".search()); tell("matchAll", () => [..."a1b2".matchAll("[a-z]")].join()); tell("matchAll", () => [..."ab".matchAll()].length);
const m = RegExp.prototype[Symbol.search]; delete RegExp.prototype[Symbol.search]; tell("no search", () => { try { "a".search("a"); } catch (e) { return e.name; } }); RegExp.prototype[Symbol.search] = m; tell("search", () => "ba".search("a"));
tell("limits", () => ["a,b,c,d".split(",", 2), "a,b,c,d".split(",", -1), "a,b,c,d".split(",", 2 ** 32), "a,b,c,d".split(",", 2 ** 32 + 1), "abc".split("", 2), "abc".split(undefined, 0), "".split(""), "".split(), "".split("a"), "abc".split("abc"), ",a,".split(",")]);
tell("names", () => Object.getOwnPropertyNames(String).join() + String.raw.length + String.fromCharCode.length + String.length + String.name);
tell("long", () => "a".repeat(2 ** 20).replaceAll("a", "b".repeat(1000)).length); tell("long", () => "aa".repeat(2 ** 20).replaceAll("a", "$&".repeat(500)).length);
