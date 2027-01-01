// Typed arrays made of a list, of something that only has a length, or of an object with elements, all in one place; and a proxy as the parent of a method's object.
const f = x => Uint8Array.from(x).join(), g = x => Array.from(x).join(), h = x => new Int8Array(x).join(), m = x => Float32Array.from(x, (v, i) => (v ?? 1) + i).join();
for (const u of [f, g, h, m]) for (const x of [{ length: 2 }, [1, 2, 300], { length: 1, 0: 8 }, new Set([4, 5]), new Uint16Array([7, 300]), {}, "12"]) console.log(u(x));
let calls = 0; const handler = { set() { calls++; return false; } }, home = { put(x) { super.x = x; } }, put = home.put;
Object.setPrototypeOf(home, new Proxy({}, handler));
for (let n = 0; n < 3; n++) { try { put.call(home, 1); console.log("fine"); } catch (e) { console.log(e.name, e.message); } }
console.log(calls);
