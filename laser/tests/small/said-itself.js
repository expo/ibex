// Something compared with itself: Laser S refuses a question whose answer stands there.
function whole(n) { let t = 0; for (let i = 0; i < n; i++) { const a = i & 1023, b = a; t += Math.max(a, b) + Math.min(b, a) + Math.max(a, a, 3) + (a < b) + (a <= b) * 2 + (a > a) + (a >= a) * 4 + (a === b) + (a !== a) * 8 + (a == a); } return t; }
function real(n) { let t = 0; for (let i = 0; i < n; i++) { const a = i % 7 === 3 ? NaN : i / 3, b = a; t += (Math.max(a, b) || 0) + (a < b) + (a <= b) * 2 + (a > a) + (a >= a) * 4 + (a === b) + (a !== a) * 8 + (a == a); } return t; }
function truth(n) { let t = 0; for (let i = 0; i < n; i++) { const a = i % 3 === 1, b = a; t += (a === b) + (a !== a) * 8 + (a == a) * 2 + (a != b) * 16; } return t; }
function text(l) { let t = 0; for (const a of l) { const b = a; t += (a === b) + (a !== a) * 8 + (a < b) * 2 + (a <= b) * 16 + (a >= a) * 32; } return t; }
function object(l) { let t = 0; for (const a of l) { const b = a; t += (a === b) + (a !== a) * 8 + (a == a) * 2 + Object.is(a, b) * 4; } return t; }
function any(l) { let t = 0; for (const a of l) { const b = a; t += (a === b) + (a !== a) * 8 + (a == a) * 2 + Object.is(a, b) * 4 + (typeof a === typeof b) * 16; } return t; }
function size(l) { let t = 0; for (let i = 0; i < l.length; i++) t += (l.length > l.length) + (l.length === l.length) * 2 + Math.max(l.length, l.length) + Math.min(l.length, l.length); return t; }
console.log(whole(5000), real(5000), truth(5000), text(["a", "bc", "", "ünd"]), object([{}, [], whole]), any([1, "a", null, undefined, NaN, true, {}, 0.5]), size([1, 2, 3]));
