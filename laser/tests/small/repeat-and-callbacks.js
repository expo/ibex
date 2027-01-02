// repeat() with odd counts, and forEach() of Map and Set without a function.
const t = (f) => { try { console.log(f()) } catch (x) { console.log(x.name) } };
t(() => "".repeat(Infinity)); t(() => "".repeat(1e9)); t(() => "ab".repeat(3)); t(() => "".repeat(-1)); t(() => "a".repeat(0.9)); t(() => "a".repeat(2 ** 31)); t(() => new Map().forEach({})); t(() => new Set().forEach(undefined)); t(() => new Map([[1, 2]]).forEach((v, k) => console.log(k, v)));
