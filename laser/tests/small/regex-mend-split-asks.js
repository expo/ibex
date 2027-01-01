// The standard's `split` makes a new expression from this one, and that constructor asks for Symbol.match. So the quick way isn't allowed if that was changed.
const p = RegExp.prototype, old = Object.getOwnPropertyDescriptor(p, Symbol.match); let asked = 0;
Object.defineProperty(p, Symbol.match, { configurable: true, get() { asked++; return old.value; } });
console.log(String("axx".split(/x/)), asked, String(p[Symbol.split].call(/x/, "axx")), asked);
Object.defineProperty(p, Symbol.match, old);
console.log(String("axx".split(/x/)), asked);
