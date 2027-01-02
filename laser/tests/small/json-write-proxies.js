// What the message about a circle calls each object: proxies are always 'Object', whatever is behind them.
const t = (f) => { try { return f(); } catch (e) { return e.message; } };
class A { constructor() { this.a = 1; } } class T { get [Symbol.toStringTag]() { return "Tag"; } }
for (const o of [new A(), [], new T(), new Map(), Object.create(null)]) {
  const p = new Proxy(o, {}); if (Array.isArray(o)) o.push(p); else o.to = p; console.log(t(() => JSON.stringify(p))); console.log(t(() => JSON.stringify([{ o }])));
  if (Array.isArray(o)) o[0] = o; else o.to = o; console.log(t(() => JSON.stringify({ o })));
}
