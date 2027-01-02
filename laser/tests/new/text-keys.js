function named(o, n) { return o[n]; }
var t = 0; for (var i = 0; i < 50; i++) { t += named([1, 2, i], i % 3) + named({ last: 1, a: 2 }, i & 1 ? "last" : "a"); }
console.log(t);
var ODD = 1;
if (ODD) console.log(named([1, 2], "length"), named([1], "push") === [].push, named("abc", "length"), named([1, 2], "1"), named([1], "last"), named("abc", "1"), named([1], "toString") === [].toString);
