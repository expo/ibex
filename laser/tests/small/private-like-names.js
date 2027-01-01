// Names that begin with the characters that private names of classes begin with inside of the engine
const o = { "\x01abc": 1, "\x02def": 2, z: 3 };
console.log(Object.keys(o).length, JSON.stringify(o), o["\x01abc"], o["\x02def"], "\x02def" in o);
for (const k in o) console.log(k.length);
o["\x02def"] = 5; o["\x02new"] = 6; console.log(o["\x02def"], o["\x02new"], Object.entries(o).length, Object.keys({ ...o }).length);
class Q { constructor() { this["\x01a"] = 1; this["\x02b"] = 2; } ["\x02m"]() { return 'm'; } "\x01n"() { return 'n'; } }
const q = new Q(); console.log(Object.keys(q).length, q["\x01a"], q["\x02b"], q["\x02m"](), q["\x01n"]());
