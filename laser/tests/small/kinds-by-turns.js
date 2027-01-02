// The same place sees an object with its own prototype, then other kinds that lack the property, and then the first again.
class Own { constructor(i) { this.type = "own" + i % 2 } }
const vals = [new Own(0), { type: "a", z: 1 }, { type: undefined }, {}, Object.create(null), Object.create({ type: "up" }), new Uint8Array(2), 5, "x", [1], Object.create({ type: "up2" }), { z: 3 }, new Map()];
const type = (o) => o.type;
for (let i = 0; i < 4; i++) console.log(vals.map((v) => type(v) + "").join());
for (let i = 0; i < 40; i++) { const a = vals[i * 7 % vals.length], b = vals[i * 5 % vals.length]; console.log(type(a) + "", type(b) + "", type(a) + "") }
