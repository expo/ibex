// An object with spread parts as an argument of apply().
const o = {...{ a: 2, e: undefined }, h: -0, f: null }; (function (x) { console.log(Object.is(x.h, -0), x.hasOwnProperty("e"), x) }).apply(null, [o]);
