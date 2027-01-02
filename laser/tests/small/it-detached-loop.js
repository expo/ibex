// detached in the middle of a loop
const b = new ArrayBuffer(8), t = new Uint8Array(b); let s = "";
try { for (const x of t) { s += x; if (s.length == 2) structuredClone(b, { transfer: [b] }); } s += " done"; } catch (e) { s += " " + e.constructor.name; }
console.log(s); console.log("end");
