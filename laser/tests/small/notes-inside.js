// What lists, Maps and Sets have in them at the end of a training run: `elem`, `key` and `odd` in the notes
class Early { z = 0; }
const clone = structuredClone({ list: [new Uint8Array(2), new DataView(new ArrayBuffer(4)), new Map([[{ k: 1 }, [1]]]), new Set(["a"]), { deep: [{ x: 1 }] }, new Date(5)] }); console.log(clone.list.length);   // nobody has had these
const listed = structuredClone([[1, "a"], [{ a: 1 }], [[[]]], [new Uint8Array(1)], [new DataView(new ArrayBuffer(1))], [/x/]]); console.log(listed.length);
const json = JSON.parse('{"a":[1,{"b":null},[true,"x"]],"c":{"d":{"e":[[]]}}}'), revived = JSON.parse('[1,{"m":2},[3]]', (k, v) => k === "m" ? new Map([[1, 2]]) : Array.isArray(v) && k === "2" ? new Uint8Array(1) : v); console.log(json.a[1], revived);
const deep = JSON.parse("[".repeat(3000) + "]".repeat(3000)); let d = 0; for (let x = deep; x; x = x[0]) d++; console.log(d);
const sparse = []; sparse[5] = 1; const filled = []; filled[1] = 1; filled[0] = 0; const far = []; far[1e7] = "far"; far[2] = 3; console.log(sparse.length, filled, far.length, far[1e7]);
const beside = [1, 2]; beside.more = 1; const before = [1, 2]; before.more = 1; delete before.more; const match = /a(b)?/.exec("ab"); console.log(beside.more, before.more, match.index);
const mixed = [null, 1, 2.5, "x", undefined, , {}, [], new Early(), Early, () => 1, 5n, true]; const first = ["x", 1, 2]; console.log(mixed.length, first[0]);
const map = new Map([[1, "a"], ["k", 2], [{ o: 1 }, null], [null, undefined]]), set = new Set([1, "x", map]); map.delete("k"); set.delete(1); console.log(map.size, set.size);
const frozen = Object.freeze({ a: 1, b: "x" }), half = Object.freeze({ a: 1, get b() { return 2; } }), sealed = Object.seal({ s: 1 }), hidden = Object.defineProperty({ v: 1 }, "h", { value: 2 }), got = { get g() { return 1; } }, indexed = Object.freeze({ 0: 1, a: 2 }); console.log(frozen, half.b, sealed, hidden.h, got.g, indexed);
const ro = Object.defineProperty({}, "only", { value: 1, enumerable: true }); Object.preventExtensions(ro); console.log(ro); class Priv { #p = 1; get p() { return this.#p; } } const fp = Object.freeze(new Priv()); console.log(fp.p);
const many = Array.from({ length: 300 }, (_, i) => i % 3 ? { i } : [i]); console.log(many.length); const empty = [], emptyMap = new Map(); console.log(empty, emptyMap);
