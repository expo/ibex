// What the interpreter always takes over makes rubbish as well, and that has to go.
function parts(n) { const l = []; for (let i = 0; i < n; i++) l.push({ i, s: "part " + i, a: [i, i + 1] }); return l; }
function odd() { const a = arguments; let t = 0; const o = { get x() { return a.length; } }; for (const p of parts(a[0])) { t += p.a[1] + p.s.length + o.x; Object.defineProperty(p, "z", { get() { return t; } }); t += p.z % 3; } return t; }
function level(n) { let t = 0; for (let k = 0; k < 5; k++) t += odd(n, k); return t; }
let t = 0; for (let i = 0; i < 300; i++) t = (t + level(400)) % 1e9;
console.log(t);
