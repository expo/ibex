let traps = 0;
const p = new Proxy({}, {
  getPrototypeOf() { traps++; return Object.prototype; }
});
p.self = p;
try { JSON.stringify(p); } catch (e) { console.log(e.name, traps); }
