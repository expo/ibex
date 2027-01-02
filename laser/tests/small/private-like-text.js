// Texts that look like private names of classes, in a program whose classes have none, or have them under other numbers
class Plain { constructor() { this.x = 1; } }
const o = { "\x010:#x": 1, "\x010:": 2, "\x020:#m": 3, y: 4 };
console.log(Object.keys(o).length, o["\x010:#x"], o["\x010:"], o["\x020:#m"], JSON.stringify(o), Object.entries(o).map(e => e[0].slice(1) + e[1]).join());
const p = new Plain(); p["\x010:#x"] = 5; console.log("\x010:#x" in p, Object.keys(p).length, JSON.stringify({ ...p }), Reflect.ownKeys(p).length);
class Has { #x = 6; get() { return this.#x; } }
const h = new Has(); h["\x017:#x"] = 7; console.log(h.get(), h["\x017:#x"], Object.keys(h).length, "\x017:#x".toUpperCase().length, JSON.stringify(h));
