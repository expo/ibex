// Symbols among other values, and what `typeof` says about them.
const l = [Symbol("a"), 1, "s", { a: 1 }, () => 1, 10n, null, undefined, true, [1], /x/, new Map(), class {}, Symbol.iterator, Symbol.for("z")];
const f = (x) => typeof x; let s = ""; for (let r = 0; r < 3; r++) for (let i = 0; i < l.length; i++) s += f(l[i]) + " "; console.log(s);
console.log(typeof (l.length > 2 ? Symbol("q") : { b: 1 }), typeof (l.length < 2 ? Symbol("q") : { b: 1 }), typeof (l.length > 2 ? Symbol("q") : "t"));
const is = (x) => typeof x === "symbol" ? x.description : typeof x === "object" ? "o" : typeof x === "function" ? "f" : "-"; let t = ""; for (const x of l) t += is(x) + " "; console.log(t);
const pick = (i) => i % 2 ? Symbol("p" + i) : { v: i }; let n = 0; for (let i = 0; i < 20; i++) { const x = pick(i); if (typeof x === "symbol") n += x.description.length; else if (typeof x === "object") n += x.v } console.log(n);
