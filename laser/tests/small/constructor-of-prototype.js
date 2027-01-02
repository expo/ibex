// The prototype of a function leads back to that same function.
function D() { }
const f = (C, g) => { try { g() } catch (e) { console.log(e.constructor === C, e.constructor === D, C === D, D.prototype.constructor === D, C.prototype.constructor === C) } };
f(D, () => { throw new D() });
