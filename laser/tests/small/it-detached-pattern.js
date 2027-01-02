// The buffer is taken away between two steps of a pattern: a TypeError.
const b = new ArrayBuffer(2), t = new Uint8Array(b); let y; const o = { set a(v) { structuredClone(b, { transfer: [b] }); } };
try { [o.a, y] = t; console.log("no error", y); } catch (e) { console.log(e.name); }
console.log("end");
