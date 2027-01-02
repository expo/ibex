// A question about an own property that is the same for all kinds of object that compiled code knows here, but not for the others.
const own = Object.prototype.hasOwnProperty;
function direct(o, k) { return own.call(o, k); }
function plain(o, k) { return o.hasOwnProperty(k); }
function newer(o, k) { return Object.hasOwn(o, k); }
const all = [{ a: 1 }, { b: 2 }, [1, 2], "abc", new Map(), function (x) {}, /x/, new Uint8Array(2)];
for (const f of [direct, plain, newer]) for (const x of all) console.log(f(x, "a"), f(x, "length"), f(x, "lastIndex"), f(x, 1));
const N = globalThis["Num" + "ber"], A = globalThis["Arr" + "ay"];
function safe(x) { return N.isSafeInteger(x); }
function list(x) { return A.isArray(x); }
for (const x of [1, 1.5, NaN, 2 ** 53, -(2 ** 53) + 1, Infinity, "3", null, undefined, {}, [], new Proxy([], {})]) console.log(safe(x), list(x));
N.isSafeInteger = () => "mine"; A.isArray = () => 7;
const real = Function.prototype.call; Function.prototype.call = function () { return "called"; };
const last = [safe(1), list(1), direct({}, "a")];
Function.prototype.call = real; console.log(last.join(" "));
