// JavaScript sets no limit, but a plain call gives up at half the depth that a call with a function (and `was`) still manages.
let d = {}; for (let i = 0; i < 14000; i++) d = { a: d };
const t = (f) => { try { return f().length; } catch (e) { return e.name; } };
console.log(t(() => JSON.stringify(d)) === t(() => JSON.stringify(d, (k, v) => v)));
