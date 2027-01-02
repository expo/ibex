// Fresh, unshared results and a collection between production and use.
let serial = 0;
function churn() {
  let all = [];
  for (let i = 0; i < 24; ++i) all.push([i, "garbage" + ++serial]);
  return all.length;
}
function fresh(s) { churn(); return (s + serial).slice(0, s.length); }
function str(s) { return {toString() { return fresh(s); }}; }
function num(n) { return {valueOf() { churn(); return n; }}; }
let proto = { marker: 77 };
function make() {
  return new Proxy(function () {}, {
    get(t, k) { churn(); return k === "prototype" ? proto : t[k]; }
  });
}
let box = Reflect.construct(String, [str("fresh string")], make());
console.log(box.marker, String.prototype.valueOf.call(box));
let p = String.prototype;
console.log(p.slice.call(str("0123456"), num(-6), num(-2)), p.charAt.call(str("abcdefgh"), num(4)));
console.log(p.indexOf.call(str("canary"), str("ary"), num(2)));
console.log(p.padStart.call(str("blue"), num(12), str("éΩ")));
console.log(p.concat.call(str("one"), str("two"), str("three"), str("four")));
console.log(p.normalize.call(str("o\u0308x"), str("NFC")));
console.log(p.split.call(str("by xy by"), str("by"), num(3)).join(":"));
console.log(p.localeCompare.call(str("before"), str("later")));
console.log(p.replaceAll.call(str("abcdeabcde"), str("bcd"), (t, i, s) => str(s + i + t)));
console.log(p.replace.call(str("abcdefgh"), str("bcd"), str("$$$&")));
console.log(p.search.call(str("abcd"), str("b.")));
console.log(String.raw({ get raw() {
  return {get length() { return num(3); },
    get 0() { return str("zero"); }, get 1() { return str("one"); }, get 2() { return str("two"); }};
}}, str(" a "), str(" b ")));
let pieces = ["aa", "bb", "cc"];
console.log(String.raw({raw: pieces}, {toString() { pieces.length = 1; churn(); return "hi"; }}, "!"));
let re = /x/;
re.exec = function () {
  let a = [str("pretend"), str("first"), undefined, str("last")];
  a.index = 2;
  a.groups = {get x() { churn(); a.length = 0; return str("name"); }, get y() { return fresh("end"); }};
  return a;
};
console.log(p.replace.call(str("abcdefghijklmnopqrstuvwxyz"), re, str("$<x> $1 $<y> $3 $& $2 $` $' $<x>")));
let saved = Object.getOwnPropertyDescriptor(RegExp.prototype, Symbol.match);
Object.defineProperty(RegExp.prototype, Symbol.match, {configurable:true, get() {
  churn(); return function (s) { churn(); return this.source + "-" + s; };
}});
console.log(p.match.call(str("fresh receiver"), str("pattern")));
Object.defineProperty(RegExp.prototype, Symbol.match, saved);
for (let i = 0; i < 32; i++) {
  try { "az".replace(/(?<z>z)/, {toString(){churn();throw 2;}}); } catch (e) { if (e !== 2) throw e; }
  try { p.replaceAll.call(str("abab"), str("ab"), () => { churn(); throw 3; }); } catch (e) { if (e !== 3) throw e; }
}
console.log("done");
