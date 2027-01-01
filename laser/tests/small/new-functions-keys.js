// The same as keys of a WeakMap, with properties, and for Object.is() and includes().
const mk = () => () => 1; const a = mk(), b = mk(); const m = new WeakMap(); m.set(a, 1); console.log(m.has(b), a === b); a.x = 1; console.log(b.x, a.x);
const f = () => { const g = () => 1; return Object.is(g, g) && !Object.is(g, mk()) }; console.log(f(), [mk()].includes(mk()), [a].includes(a));
