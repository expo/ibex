// Some objects of a kind become dictionaries. The others must not take more room for it than before.
const kb = () => process.memoryUsage().heapUsed;
const each = (what, make, spoil) => { const r = []; for (let i = 0; i < 12; i++) { const b = kb(), l = []; for (let j = 0; j < 20000; j++) l.push(make()); r.push(Math.round((kb() - b) / 20000)); spoil(make()); } console.log(what, Math.max(...r) < 900 ? "small" : "LARGE " + r.join(" ")); };
class C { } class D { constructor() { this.a = 1; this.b = 2; } } function E() { this.x = 1; }
each("class", () => new C, o => Object.assign(o, { a: 1 }));
each("class with fields", () => new D, o => Object.assign(o, { c: 1 }));
each("function", () => new E, o => { delete o.x; });
each("literal", () => ({}), o => Object.assign(o, { a: 1 }));
each("literal with fields", () => ({ a: 1, b: 2 }), o => { delete o.a; });
each("json", () => JSON.parse('{"a":1,"b":2}'), o => { delete o.a; });
each("create", () => Object.create({}), o => { o[1] = 2; });
each("method", () => ({ f() { } }), o => { o[1] = 2; });
