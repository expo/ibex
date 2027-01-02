// A getter defined twice, each time as a bound function, and read in compiled code: a crash, without any collection
const w = {}; const f = () => w.x;
Object.defineProperty(w, "x", { configurable: true, get: function (a) { return a; }.bind(null, 5) });
console.log(f());
Object.defineProperty(w, "x", { configurable: true, get: function (a) { return a; }.bind(null, 6) });
console.log(f());
