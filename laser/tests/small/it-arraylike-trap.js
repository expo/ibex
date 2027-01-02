// entries() of something like a list, a proxy: the getter for its trap uses up the iterator, and drops the only reference to the proxy.
const junk = []; let it;
const make = () => Array.prototype.entries.call(new Proxy({ length: 2, 0: "a", 1: "b" }, { get get() { if (it) { const i = it; it = null; while (!i.next().done); for (let k = 0; k < 99; k++) junk[k] = [k, { k }]; } return (t, k) => t[k]; } }));
it = make(); const i = it; const r = i.next();
console.log(r.value[0], r.value[1]); console.log("end");
