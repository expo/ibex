class Mine { } class Own { static [Symbol.hasInstance](x) { return x === 5; } } function Old() { }
const kinds = [Date, RegExp, Map, Set, Mine, Old, Error, TypeError, Array, Uint8Array, ArrayBuffer, Promise, WeakMap, Function, Object, Number, String, Symbol];
const things = [1, "a", null, undefined, true, 5n, Symbol.iterator, new Date(0), /a/, new Map(), new Set(), new Mine(), new Old(), new TypeError("x"), [], new Uint8Array(1), () => 1, {}, Object.create(null), Object.create(Old.prototype)];
const row = () => kinds.map((k) => things.map((t) => (t instanceof k ? 1 : 0)).join("")).join(" ");
let first = row(), same = true; for (let i = 0; i < 2000; i++) if (row() !== first) same = false; console.log(first, same);
console.log(5 instanceof Own, {} instanceof Own); const o = things[12], before = Old.prototype;
for (let i = 0; i < 3; i++) { console.log(o instanceof Old, "a" instanceof Old); Old.prototype = i ? before : { x: 1 }; }
Object.setPrototypeOf(things[11], null); console.log(things[11] instanceof Mine); Old.prototype = 3; try { o instanceof Old; } catch (e) { console.log(e.name); } console.log("a" instanceof Old); try { row(); } catch (e) { console.log(e.message); } Old.prototype = before;
Object.defineProperty(Mine, Symbol.hasInstance, { value: () => true }); console.log("a" instanceof Mine, row() === first);
