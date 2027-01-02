// `for…in` remembers that nothing above an object shows up, until something does.
const names = (o) => { const l = []; for (const k in o) l.push(k); return l.join(); };
class A { constructor() { this.x = 1; } m() { } } const a = new A, o = { y: 1 }; for (let i = 0; i < 50; i++) names(a) + names(o);
Object.defineProperty(A.prototype, "m", { enumerable: true }); console.log(names(a), names(o));
Object.defineProperty(Object.prototype, "toString", { enumerable: true }); console.log(names(a), names(o));
Object.defineProperty(Object.prototype, "toString", { enumerable: false }); console.log(names(a), names(o));
Object.defineProperty(A.prototype, "m", { enumerable: false }); console.log(names(a), names(o));
