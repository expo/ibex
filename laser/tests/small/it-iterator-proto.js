const m = new Map([[1, 2], [3, 4]]).keys();
Object.setPrototypeOf(m, null); let s = "";
try { for (const x of m) s += x; } catch (e) { s = e.constructor.name; }
console.log(s); console.log("end");
