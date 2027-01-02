const junk = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "x".repeat(30) + i }, [i, i], () => i); return l.length; };
// The trap makes the next proxy, and nobody has it but who asked. It is asked twice: first for the property, then for its prototype.
const end = { far: 1 }, target = {}, traps = { getOwnPropertyDescriptor() { junk(); return undefined; }, getPrototypeOf() { return end; }, ownKeys() { junk(); return []; } };
const first = new Proxy({}, { getOwnPropertyDescriptor() { return undefined; }, ownKeys() { return []; }, getPrototypeOf() { const a = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }], p = new Proxy(target, traps), b = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }]; return p; } });
Object.defineProperty(end, "way", { get() { return 1; }, configurable: true });
const l = []; for (const k in first) l.push(k); console.log(l);
console.log(typeof first.__lookupGetter__("way"));
