// bind() gives up the new function before it asks a proxy for its prototype, which collects
const f = new Proxy(function (a) { return a; }, { getPrototypeOf(t) { const l = []; for (let i = 0; i < 9999; i++) l.push([i], "junk" + i); return Function.prototype; } });
const b = f.bind(null, "bound");
console.log(typeof b, b.name, b());
