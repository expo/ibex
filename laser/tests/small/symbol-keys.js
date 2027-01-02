// Symbols as names of properties, and very long arrays.
var sym = Symbol("desc"); var obj = {}; obj[sym] = 1; console.log(JSON.stringify(obj), obj[sym], Object.keys(obj).length, obj); const k = [sym, "a"]; for (const x of k) { const o = { a: 1 }; o[x] = 2; console.log(o[x], o) }
var x = new Array(4294967295); console.log(x.length);
